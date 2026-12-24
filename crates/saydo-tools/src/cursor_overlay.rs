//! Floating desktop Cursor Companion overlay and transient screen highlights.
//!
//! Renders a click-through, non-activating, capture-excluded (`WDA_EXCLUDEFROMCAPTURE`)
//! cursor orb on Windows via a single warm hidden `System.Windows.Forms` helper process
//! controlled over stdin, keeping Rust 100% `#![forbid(unsafe_code)]` with zero external installs.

use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Windows creation flag hiding any console window for the overlay host.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Visual state displayed by the floating Cursor Companion emblem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorOverlayMode {
    /// Hidden / inactive.
    #[default]
    Idle,
    /// Wake-word standby (calm breathing emblem).
    Armed,
    /// Continuous microphone listening state.
    Listening,
    /// Agent is thinking or preparing an action.
    Working,
    /// Agent is actively moving, clicking, scrolling, or typing.
    Acting,
    /// Agent is speaking a reply aloud.
    Speaking,
}

impl CursorOverlayMode {
    const fn wire_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Armed => "armed",
            Self::Listening => "listening",
            Self::Working => "working",
            Self::Acting => "acting",
            Self::Speaking => "speaking",
        }
    }
}

/// Commands dispatched to the floating desktop Cursor Companion process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CursorOverlayEvent {
    /// Updates the orb mode, continuous listening indicator, action label, and live transcript.
    State {
        mode: CursorOverlayMode,
        listening: bool,
        label: Option<String>,
        transcript: Option<String>,
    },
    /// Triggers an expanding luminous ripple at physical screen coordinates `(x, y)`.
    Ripple { x: i32, y: i32, kind: String },
    /// Draws a transient click-through bounding callout at `(x, y, width, height)`.
    Highlight {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        label: Option<String>,
        duration_ms: u64,
    },
    /// Sets the orb size preset: `1` (small), `2` (medium, default), or `3` (large).
    Size(u8),
    /// Hides the cursor orb immediately without terminating the warm helper process.
    Hide,
}

fn sanitize_wire_field(raw: Option<&str>, max_chars: usize) -> String {
    let Some(text) = raw else {
        return String::new();
    };
    let mut out = String::new();
    let mut prev_space = false;
    for ch in text.trim().chars() {
        let mapped = match ch {
            '\t' | '\r' | '\n' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(mapped);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.trim().to_owned()
}

/// Serializes a `CursorOverlayEvent` into a single sanitized tab-delimited line.
#[must_use]
pub fn format_overlay_command(event: &CursorOverlayEvent) -> String {
    match event {
        CursorOverlayEvent::State {
            mode,
            listening,
            label,
            transcript,
        } => {
            let lbl = sanitize_wire_field(label.as_deref(), 64);
            let txt = sanitize_wire_field(transcript.as_deref(), 96);
            let flag = if *listening { '1' } else { '0' };
            format!("STATE\t{}\t{flag}\t{lbl}\t{txt}\n", mode.wire_str())
        }
        CursorOverlayEvent::Ripple { x, y, kind } => {
            let k = sanitize_wire_field(Some(kind.as_str()), 24);
            let k = if k.is_empty() { "click" } else { k.as_str() };
            format!("RIPPLE\t{x}\t{y}\t{k}\n")
        }
        CursorOverlayEvent::Highlight {
            x,
            y,
            width,
            height,
            label,
            duration_ms,
        } => {
            let w = (*width).max(16);
            let h = (*height).max(16);
            let ms = (*duration_ms).clamp(300, 15_000);
            let lbl = sanitize_wire_field(label.as_deref(), 64);
            format!("HIGHLIGHT\t{x}\t{y}\t{w}\t{h}\t{ms}\t{lbl}\n")
        }
        CursorOverlayEvent::Size(size) => format!("SIZE\t{}\n", (*size).clamp(1, 3)),
        CursorOverlayEvent::Hide => "HIDE\n".to_owned(),
    }
}

enum OverlayWorkerMsg {
    Event {
        event: CursorOverlayEvent,
        spawn_if_needed: bool,
    },
    Shutdown,
}

#[derive(Default)]
struct ListeningSnapshot {
    listening: bool,
    transcript: Option<String>,
}

static LISTENING_STATE: OnceLock<Mutex<ListeningSnapshot>> = OnceLock::new();
static OVERLAY_TX: OnceLock<SyncSender<OverlayWorkerMsg>> = OnceLock::new();
static ORB_SIZE: AtomicU8 = AtomicU8::new(2);

fn listening_cell() -> &'static Mutex<ListeningSnapshot> {
    LISTENING_STATE.get_or_init(|| Mutex::new(ListeningSnapshot::default()))
}

fn overlay_disabled() -> bool {
    cfg!(test) || !cfg!(windows) || std::env::var("SAYDO_DISABLE_OVERLAY").as_deref() == Ok("1")
}

fn overlay_sender() -> &'static SyncSender<OverlayWorkerMsg> {
    OVERLAY_TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<OverlayWorkerMsg>(32);
        let _ = std::thread::Builder::new()
            .name("saydo-overlay-io".to_owned())
            .spawn(move || {
                let mut handle = OverlayHandle::default();
                while let Ok(first) = rx.recv() {
                    let mut pending = Some(first);
                    while let Some(msg) = pending.take() {
                        match msg {
                            OverlayWorkerMsg::Shutdown => {
                                handle.shutdown();
                                return;
                            }
                            OverlayWorkerMsg::Event {
                                mut event,
                                mut spawn_if_needed,
                            } => {
                                // Coalesce consecutive state bursts so lagging frames never queue up.
                                if matches!(event, CursorOverlayEvent::State { .. }) {
                                    while let Ok(next) = rx.try_recv() {
                                        match next {
                                            OverlayWorkerMsg::Event {
                                                event: next_ev @ CursorOverlayEvent::State { .. },
                                                spawn_if_needed: next_spawn,
                                            } => {
                                                event = next_ev;
                                                spawn_if_needed = spawn_if_needed || next_spawn;
                                            }
                                            other => {
                                                pending = Some(other);
                                                break;
                                            }
                                        }
                                    }
                                }
                                handle.send_event(&event, spawn_if_needed);
                            }
                        }
                    }
                }
                handle.shutdown();
            });
        tx
    })
}

#[cfg(windows)]
fn spawn_overlay_process() -> Option<(Child, ChildStdin)> {
    let script_path = std::env::temp_dir().join("saydo-cursor-overlay.ps1");
    std::fs::write(&script_path, WINDOWS_OVERLAY_PS1).ok()?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-STA",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&script_path)
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().ok()?;
    let stdin = child.stdin.take()?;
    Some((child, stdin))
}

#[cfg(not(windows))]
fn spawn_overlay_process() -> Option<(Child, ChildStdin)> {
    None
}

#[derive(Default)]
struct OverlayHandle {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
}

impl OverlayHandle {
    fn is_alive(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => self.stdin.is_some(),
            _ => {
                self.child = None;
                self.stdin = None;
                false
            }
        }
    }

    fn ensure_started(&mut self) -> bool {
        if self.is_alive() {
            return true;
        }
        if let Some((child, stdin)) = spawn_overlay_process() {
            self.child = Some(child);
            self.stdin = Some(stdin);
            let size = ORB_SIZE.load(Ordering::Relaxed).clamp(1, 3);
            let _ = self.write_line(&format!("SIZE\t{size}\n"));
            true
        } else {
            false
        }
    }

    fn write_line(&mut self, line: &str) -> bool {
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        if stdin.write_all(line.as_bytes()).is_ok() && stdin.flush().is_ok() {
            return true;
        }
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        false
    }

    fn send_event(&mut self, event: &CursorOverlayEvent, spawn_if_needed: bool) {
        if !self.is_alive() && (!spawn_if_needed || !self.ensure_started()) {
            return;
        }
        let line = format_overlay_command(event);
        if !self.write_line(&line) && spawn_if_needed && self.ensure_started() {
            let _ = self.write_line(&line);
        }
    }

    fn shutdown(&mut self) {
        if self.is_alive() {
            let _ = self.write_line("QUIT\n");
        }
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Updates the floating Cursor Companion overlay state or triggers a visual effect without blocking callers.
pub fn update_cursor_overlay(event: CursorOverlayEvent) {
    if let CursorOverlayEvent::Size(size) = &event {
        ORB_SIZE.store((*size).clamp(1, 3), Ordering::Relaxed);
    }
    if overlay_disabled() {
        return;
    }
    let spawn_if_needed = !matches!(
        event,
        CursorOverlayEvent::Hide
            | CursorOverlayEvent::Size(_)
            | CursorOverlayEvent::State {
                mode: CursorOverlayMode::Idle,
                listening: false,
                ..
            }
    );
    if let Ok(mut snap) = listening_cell().lock() {
        match &event {
            CursorOverlayEvent::State {
                listening,
                transcript,
                ..
            } => {
                snap.listening = *listening;
                snap.transcript = transcript.clone();
            }
            CursorOverlayEvent::Hide => {
                snap.listening = false;
                snap.transcript = None;
            }
            CursorOverlayEvent::Size(_)
            | CursorOverlayEvent::Ripple { .. }
            | CursorOverlayEvent::Highlight { .. } => {}
        }
    }
    let _ = overlay_sender().try_send(OverlayWorkerMsg::Event {
        event,
        spawn_if_needed,
    });
}

/// Updates the Cursor Companion with an active desktop action while preserving
/// the continuous voice listening indicator (`listening`).
pub fn notify_desktop_action(label: &str) {
    if overlay_disabled() {
        return;
    }
    let (listening, transcript) = listening_cell()
        .lock()
        .map(|s| (s.listening, s.transcript.clone()))
        .unwrap_or((false, None));
    let event = CursorOverlayEvent::State {
        mode: CursorOverlayMode::Acting,
        listening,
        label: Some(label.to_owned()),
        transcript,
    };
    let _ = overlay_sender().try_send(OverlayWorkerMsg::Event {
        event,
        spawn_if_needed: true,
    });
}

/// Triggers an expanding click/drag ripple on the desktop Cursor Companion overlay.
pub fn notify_desktop_ripple(x: i32, y: i32, kind: &str) {
    update_cursor_overlay(CursorOverlayEvent::Ripple {
        x,
        y,
        kind: kind.to_owned(),
    });
}

/// Highlights a screen rectangle with a transient click-through callout frame.
pub fn notify_desktop_highlight(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    label: Option<String>,
    duration_ms: u64,
) {
    update_cursor_overlay(CursorOverlayEvent::Highlight {
        x,
        y,
        width,
        height,
        label,
        duration_ms,
    });
}

/// Shuts down the warm Cursor Companion helper process cleanly.
pub fn shutdown_cursor_overlay() {
    if overlay_disabled() {
        return;
    }
    if let Ok(mut snap) = listening_cell().lock() {
        snap.listening = false;
        snap.transcript = None;
    }
    if let Some(tx) = OVERLAY_TX.get() {
        let _ = tx.try_send(OverlayWorkerMsg::Shutdown);
    }
}

/// Embedded PowerShell + C# 5 layered cursor companion host.
/// Uses strict C# 5 syntax so Windows PowerShell 5.1 (.NET 4.x) compiles cleanly.
#[cfg(windows)]
const WINDOWS_OVERLAY_PS1: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

namespace SaydoOverlay {
    public static class Native {
        [StructLayout(LayoutKind.Sequential)]
        public struct POINT {
            public int x;
            public int y;
            public POINT(int px, int py) { x = px; y = py; }
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct SIZE {
            public int cx;
            public int cy;
            public SIZE(int w, int h) { cx = w; cy = h; }
        }

        [StructLayout(LayoutKind.Sequential, Pack = 1)]
        public struct BLENDFUNCTION {
            public byte BlendOp;
            public byte BlendFlags;
            public byte SourceConstantAlpha;
            public byte AlphaFormat;
        }

        [DllImport("user32.dll")]
        public static extern bool GetCursorPos(out POINT lpPoint);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool UpdateLayeredWindow(
            IntPtr hwnd, IntPtr hdcDst, ref POINT pptDst, ref SIZE psize,
            IntPtr hdcSrc, ref POINT pprSrc, int crKey, ref BLENDFUNCTION pblend, int dwFlags);

        [DllImport("user32.dll")]
        public static extern IntPtr GetDC(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

        [DllImport("user32.dll")]
        public static extern bool SetWindowDisplayAffinity(IntPtr hwnd, uint dwAffinity);

        [DllImport("user32.dll")]
        public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr value);

        [DllImport("user32.dll")]
        public static extern bool SetProcessDPIAware();

        [DllImport("gdi32.dll")]
        public static extern IntPtr CreateCompatibleDC(IntPtr hDC);

        [DllImport("gdi32.dll")]
        public static extern bool DeleteDC(IntPtr hdc);

        [DllImport("gdi32.dll")]
        public static extern IntPtr SelectObject(IntPtr hDC, IntPtr hObject);

        [DllImport("gdi32.dll")]
        public static extern bool DeleteObject(IntPtr hObject);

        public const int WS_EX_TRANSPARENT = 0x00000020;
        public const int WS_EX_TOOLWINDOW = 0x00000080;
        public const int WS_EX_TOPMOST = 0x00000008;
        public const int WS_EX_LAYERED = 0x00080000;
        public const int WS_EX_NOACTIVATE = 0x08000000;
        public const int ULW_ALPHA = 0x00000002;
        public const byte AC_SRC_OVER = 0x00;
        public const byte AC_SRC_ALPHA = 0x01;
        public const uint WDA_EXCLUDEFROMCAPTURE = 0x00000011;

        public static void ApplyBitmap(Form form, Bitmap bmp, int screenX, int screenY) {
            if (!form.IsHandleCreated || form.IsDisposed) return;
            IntPtr screenDc = GetDC(IntPtr.Zero);
            if (screenDc == IntPtr.Zero) return;
            IntPtr memDc = CreateCompatibleDC(screenDc);
            IntPtr hBitmap = IntPtr.Zero;
            IntPtr oldBitmap = IntPtr.Zero;
            try {
                hBitmap = bmp.GetHbitmap(Color.FromArgb(0));
                oldBitmap = SelectObject(memDc, hBitmap);
                SIZE size = new SIZE(bmp.Width, bmp.Height);
                POINT pointSource = new POINT(0, 0);
                POINT topPos = new POINT(screenX, screenY);
                BLENDFUNCTION blend = new BLENDFUNCTION();
                blend.BlendOp = AC_SRC_OVER;
                blend.BlendFlags = 0;
                blend.SourceConstantAlpha = 255;
                blend.AlphaFormat = AC_SRC_ALPHA;
                UpdateLayeredWindow(form.Handle, screenDc, ref topPos, ref size, memDc, ref pointSource, 0, ref blend, ULW_ALPHA);
            } finally {
                if (oldBitmap != IntPtr.Zero) SelectObject(memDc, oldBitmap);
                if (hBitmap != IntPtr.Zero) DeleteObject(hBitmap);
                if (memDc != IntPtr.Zero) DeleteDC(memDc);
                ReleaseDC(IntPtr.Zero, screenDc);
            }
        }

        public static GraphicsPath RoundedRect(RectangleF bounds, float radius) {
            GraphicsPath path = new GraphicsPath();
            float d = radius * 2f;
            if (d > bounds.Width) d = bounds.Width;
            if (d > bounds.Height) d = bounds.Height;
            path.AddArc(bounds.X, bounds.Y, d, d, 180, 90);
            path.AddArc(bounds.Right - d, bounds.Y, d, d, 270, 90);
            path.AddArc(bounds.Right - d, bounds.Bottom - d, d, d, 0, 90);
            path.AddArc(bounds.X, bounds.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }
    }

    public sealed class HighlightOverlayForm : Form {
        private readonly object syncLock = new object();
        private bool active = false;
        private int boxX = 0;
        private int boxY = 0;
        private int boxW = 100;
        private int boxH = 40;
        private string labelText = "";
        private long endTick = 0;
        private readonly System.Windows.Forms.Timer frameTimer;

        public HighlightOverlayForm() {
            this.FormBorderStyle = FormBorderStyle.None;
            this.ShowInTaskbar = false;
            this.TopMost = true;
            this.StartPosition = FormStartPosition.Manual;
            this.Bounds = new Rectangle(-32000, -32000, 1, 1);
            this.frameTimer = new System.Windows.Forms.Timer();
            this.frameTimer.Interval = 40;
            this.frameTimer.Tick += new EventHandler(OnTick);
            this.frameTimer.Start();
        }

        protected override bool ShowWithoutActivation { get { return true; } }

        protected override CreateParams CreateParams {
            get {
                CreateParams cp = base.CreateParams;
                cp.ExStyle |= Native.WS_EX_LAYERED | Native.WS_EX_TRANSPARENT | Native.WS_EX_TOPMOST | Native.WS_EX_TOOLWINDOW | Native.WS_EX_NOACTIVATE;
                return cp;
            }
        }

        protected override void OnHandleCreated(EventArgs e) {
            base.OnHandleCreated(e);
            try { Native.SetWindowDisplayAffinity(this.Handle, Native.WDA_EXCLUDEFROMCAPTURE); } catch { }
        }

        public void ShowBox(int x, int y, int w, int h, string label, long durationMs) {
            long freq = Stopwatch.Frequency;
            long now = Stopwatch.GetTimestamp();
            lock (syncLock) {
                active = true;
                boxX = x;
                boxY = y;
                boxW = Math.Max(16, w);
                boxH = Math.Max(16, h);
                labelText = label ?? "";
                endTick = now + (long)((durationMs / 1000.0) * freq);
            }
        }

        public void HideBox() {
            lock (syncLock) {
                active = false;
            }
        }

        private void OnTick(object sender, EventArgs e) {
            bool isActive;
            int x, y, w, h;
            string lbl;
            long end;
            lock (syncLock) {
                isActive = active;
                x = boxX;
                y = boxY;
                w = boxW;
                h = boxH;
                lbl = labelText;
                end = endTick;
            }
            long now = Stopwatch.GetTimestamp();
            if (!isActive || now >= end) {
                if (isActive) {
                    lock (syncLock) { active = false; }
                }
                if (this.Visible) this.Hide();
                return;
            }
            if (!this.Visible) this.Show();

            int padX = 18;
            int padTop = string.IsNullOrEmpty(lbl) ? 18 : 38;
            int padBot = 18;
            int bmpW = Math.Min(2000, w + padX * 2);
            int bmpH = Math.Min(1200, h + padTop + padBot);
            double sec = (double)now / Stopwatch.Frequency;
            float pulse = (float)(0.65 + 0.35 * Math.Sin(sec * 7.0));

            using (Bitmap bmp = new Bitmap(bmpW, bmpH, PixelFormat.Format32bppPArgb)) {
                using (Graphics g = Graphics.FromImage(bmp)) {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
                    g.Clear(Color.Transparent);

                    RectangleF rect = new RectangleF(padX, padTop, bmpW - padX * 2, bmpH - padTop - padBot);
                    using (GraphicsPath glowPath = Native.RoundedRect(RectangleF.Inflate(rect, 3, 3), 11f))
                    using (Pen glowPen = new Pen(Color.FromArgb((int)(95 * pulse), 255, 45, 56), 5f)) {
                        g.DrawPath(glowPen, glowPath);
                    }
                    using (GraphicsPath boxPath = Native.RoundedRect(rect, 8f))
                    using (SolidBrush fill = new SolidBrush(Color.FromArgb(24, 255, 45, 56)))
                    using (Pen pen = new Pen(Color.FromArgb((int)(235 * pulse), 255, 45, 56), 2.5f)) {
                        g.FillPath(fill, boxPath);
                        g.DrawPath(pen, boxPath);
                    }

                    if (!string.IsNullOrEmpty(lbl)) {
                        using (Font f = new Font("Segoe UI", 9f, FontStyle.Bold)) {
                            SizeF textSize = g.MeasureString(lbl, f);
                            float pillW = Math.Min(bmpW - 12, textSize.Width + 18f);
                            RectangleF pillRect = new RectangleF(padX, 6f, pillW, 24f);
                            using (GraphicsPath pillPath = Native.RoundedRect(pillRect, 12f))
                            using (SolidBrush pillBg = new SolidBrush(Color.FromArgb(230, 9, 9, 11)))
                            using (Pen pillBorder = new Pen(Color.FromArgb(210, 255, 45, 56), 1.2f))
                            using (SolidBrush textBrush = new SolidBrush(Color.FromArgb(245, 244, 247, 255)))
                            using (StringFormat sf = new StringFormat()) {
                                g.FillPath(pillBg, pillPath);
                                g.DrawPath(pillBorder, pillPath);
                                sf.LineAlignment = StringAlignment.Center;
                                sf.Trimming = StringTrimming.EllipsisCharacter;
                                RectangleF textRect = new RectangleF(pillRect.X + 9f, pillRect.Y, pillRect.Width - 18f, pillRect.Height);
                                g.DrawString(lbl, f, textBrush, textRect, sf);
                            }
                        }
                    }
                }
                Native.ApplyBitmap(this, bmp, x - padX, y - padTop);
            }
        }
    }

    public sealed class CursorCompanionForm : Form {
        private readonly object syncLock = new object();
        private readonly HighlightOverlayForm highlightForm;
        private string mode = "idle";
        private bool visibleFlag = false;
        private bool listeningFlag = false;
        private int orbSizePreset = 2;
        private long rippleStartTick = 0;
        private string rippleKind = "click";
        private readonly System.Windows.Forms.Timer frameTimer;
        private readonly Bitmap frameBmp;

        private const int CanvasW = 136;
        private const int CanvasH = 136;

        public CursorCompanionForm(HighlightOverlayForm highlight) {
            this.highlightForm = highlight;
            this.FormBorderStyle = FormBorderStyle.None;
            this.ShowInTaskbar = false;
            this.TopMost = true;
            this.StartPosition = FormStartPosition.Manual;
            this.Bounds = new Rectangle(-32000, -32000, 1, 1);
            this.frameBmp = new Bitmap(CanvasW, CanvasH, PixelFormat.Format32bppPArgb);
            this.frameTimer = new System.Windows.Forms.Timer();
            this.frameTimer.Interval = 120;
            this.frameTimer.Tick += new EventHandler(OnTick);
            this.frameTimer.Start();
        }

        protected override void OnFormClosed(FormClosedEventArgs e) {
            this.frameTimer.Stop();
            this.frameTimer.Dispose();
            this.frameBmp.Dispose();
            base.OnFormClosed(e);
        }

        protected override bool ShowWithoutActivation { get { return true; } }

        protected override CreateParams CreateParams {
            get {
                CreateParams cp = base.CreateParams;
                cp.ExStyle |= Native.WS_EX_LAYERED | Native.WS_EX_TRANSPARENT | Native.WS_EX_TOPMOST | Native.WS_EX_TOOLWINDOW | Native.WS_EX_NOACTIVATE;
                return cp;
            }
        }

        protected override void OnHandleCreated(EventArgs e) {
            base.OnHandleCreated(e);
            try { Native.SetWindowDisplayAffinity(this.Handle, Native.WDA_EXCLUDEFROMCAPTURE); } catch { }
        }

        public void SetState(string newMode, bool listening, string label, string transcript) {
            lock (syncLock) {
                mode = string.IsNullOrEmpty(newMode) ? "idle" : newMode;
                listeningFlag = listening;
                visibleFlag = (mode != "idle") || listening;
            }
        }

        public void TriggerRipple(string kind) {
            lock (syncLock) {
                rippleKind = string.IsNullOrEmpty(kind) ? "click" : kind;
                rippleStartTick = Stopwatch.GetTimestamp();
            }
        }

        public void SetSize(int preset) {
            lock (syncLock) {
                orbSizePreset = Math.Max(1, Math.Min(3, preset));
            }
        }

        public void HideOrb() {
            lock (syncLock) {
                mode = "idle";
                listeningFlag = false;
                visibleFlag = false;
            }
        }

        // The Saydo mark: four voice bars over a curve that ends in a check. Traced from the
        // 64-unit logo grid (crates/saydo-ui/assets/saydo-mark.svg, centre 33,31.5) and
        // scaled to the orb.
        private static void DrawSaydoMark(Graphics g, float cx, float cy, Color color, float scale) {
            float s = 0.4f * scale;
            Func<float, float, PointF> P = (x, y) => new PointF(cx + (x - 33f) * s, cy + (y - 31.5f) * s);
            float[,] bars = { { 22f, 15f, 27f }, { 30f, 9f, 28f }, { 38f, 12f, 27f }, { 46f, 16f, 24f } };
            using (Pen bar = new Pen(color, 4f * s))
            using (Pen pen = new Pen(color, 5.2f * s)) {
                bar.StartCap = LineCap.Round;
                bar.EndCap = LineCap.Round;
                for (int i = 0; i < 4; i++) {
                    g.DrawLine(bar, P(bars[i, 0], bars[i, 1] + 2f), P(bars[i, 0], bars[i, 2] - 2f));
                }
                pen.StartCap = LineCap.Round;
                pen.EndCap = LineCap.Round;
                pen.LineJoin = LineJoin.Round;
                g.DrawBezier(pen, P(13f, 21f), P(13f, 30f), P(20f, 34f), P(35f, 34f));
                g.DrawLines(pen, new PointF[] { P(15f, 43f), P(28f, 54f), P(53f, 29f) });
            }
        }

        private void OnTick(object sender, EventArgs e) {
            string curMode;
            bool curListening;
            bool shouldShow;
            int curSize;
            long ripStart;
            string ripKind;
            lock (syncLock) {
                curMode = mode;
                curListening = listeningFlag;
                shouldShow = visibleFlag;
                curSize = orbSizePreset;
                ripStart = rippleStartTick;
                ripKind = rippleKind;
            }

            long now = Stopwatch.GetTimestamp();
            double freq = (double)Stopwatch.Frequency;
            double rippleElapsedMs = ripStart > 0 ? ((now - ripStart) * 1000.0 / freq) : 9999.0;
            bool hasRipple = rippleElapsedMs >= 0 && rippleElapsedMs <= 420.0;

            if (!shouldShow && !hasRipple) {
                if (this.frameTimer.Interval != 120) this.frameTimer.Interval = 120;
                if (this.Visible) this.Hide();
                return;
            }
            if (this.frameTimer.Interval != 16) this.frameTimer.Interval = 16;
            if (!this.Visible) this.Show();

            Native.POINT pt;
            if (!Native.GetCursorPos(out pt)) return;

            Rectangle screenBounds = Screen.FromPoint(new Point(pt.x, pt.y)).Bounds;
            bool flipLeft = (pt.x + 92) > (screenBounds.Right - 4);
            bool flipUp = (pt.y + 92) > (screenBounds.Bottom - 4);
            int anchorX = flipLeft ? 90 : 46;
            int anchorY = flipUp ? 90 : 46;
            int winX = pt.x - anchorX;
            int winY = pt.y - anchorY;

            double sec = now / freq;

            using (Graphics g = Graphics.FromImage(frameBmp)) {
                g.CompositingMode = CompositingMode.SourceCopy;
                g.Clear(Color.Transparent);
                g.CompositingMode = CompositingMode.SourceOver;
                g.SmoothingMode = SmoothingMode.AntiAlias;

                // 1. Expanding click/drag ripple centered on pointer tip
                if (hasRipple) {
                    float progress = (float)(rippleElapsedMs / 420.0);
                    float easeOut = 1f - (1f - progress) * (1f - progress);
                    float radius = 6f + 24f * easeOut;
                    int alpha = (int)Math.Max(0, Math.Min(255, 225f * (1f - progress)));
                    Color rc = (ripKind == "right-click")
                        ? Color.FromArgb(alpha, 249, 115, 22)
                        : Color.FromArgb(alpha, 255, 45, 56);
                    using (Pen rPen = new Pen(rc, 2.4f)) {
                        g.DrawEllipse(rPen, anchorX - radius, anchorY - radius, radius * 2f, radius * 2f);
                    }
                }

                if (shouldShow) {
                    float sizeScale = curSize == 1 ? 0.78f : (curSize == 3 ? 1.35f : 1.0f);
                    float offset = 28f + 6f * sizeScale;
                    float orbCx = flipLeft ? (anchorX - offset) : (anchorX + offset);
                    float orbCy = flipUp ? (anchorY - offset) : (anchorY + offset);
                    float orbR = 15f * sizeScale;

                    // Signal Red mark on an obsidian medallion; amber ring while working,
                    // zinc ring and a dimmed mark while only armed.
                    Color primaryColor;
                    Color markColor = Color.FromArgb(255, 45, 56);
                    if (curMode == "acting" || curMode == "working") {
                        primaryColor = Color.FromArgb(249, 115, 22);
                    } else if (curMode == "armed") {
                        primaryColor = Color.FromArgb(113, 113, 122);
                        markColor = Color.FromArgb(170, 255, 45, 56);
                    } else {
                        primaryColor = Color.FromArgb(255, 45, 56);
                    }

                    // Staggered sonar rings (listening) or harmonic wave rings (speaking)
                    if (curMode == "listening" || (curListening && curMode != "working" && curMode != "acting")) {
                        for (int k = 0; k < 2; k++) {
                            float p = (float)((sec * 0.85 + k * 0.5) % 1.0);
                            float sr = orbR + 1.5f + 11f * p;
                            int sa = (int)Math.Max(0, 175f * (1f - p));
                            using (Pen sonarPen = new Pen(Color.FromArgb(sa, 255, 45, 56), 1.6f)) {
                                g.DrawEllipse(sonarPen, orbCx - sr, orbCy - sr, sr * 2f, sr * 2f);
                            }
                        }
                    } else if (curMode == "speaking") {
                        float wave = (float)(0.5 + 0.5 * Math.Sin(sec * 8.0));
                        float wr = orbR + 3.5f + 4.5f * wave;
                        using (Pen wavePen = new Pen(Color.FromArgb((int)(155 * (1f - 0.35f * wave)), 255, 45, 56), 2.0f)) {
                            g.DrawEllipse(wavePen, orbCx - wr, orbCy - wr, wr * 2f, wr * 2f);
                        }
                    }

                    // Medallion base
                    int bgAlpha = curMode == "armed" ? 185 : 232;
                    using (SolidBrush orbFill = new SolidBrush(Color.FromArgb(bgAlpha, 9, 9, 11)))
                    using (Pen orbBorder = new Pen(Color.FromArgb(curMode == "armed" ? 140 : 220, primaryColor), 1.7f)) {
                        g.FillEllipse(orbFill, orbCx - orbR, orbCy - orbR, orbR * 2f, orbR * 2f);
                        g.DrawEllipse(orbBorder, orbCx - orbR, orbCy - orbR, orbR * 2f, orbR * 2f);
                    }

                    // Dual counter-rotating orbital arcs during working/acting
                    if (curMode == "working" || curMode == "acting") {
                        float arcR = orbR + 3.2f;
                        float a1 = (float)((sec * 300.0) % 360.0);
                        float a2 = (float)(360.0 - ((sec * 210.0) % 360.0));
                        using (Pen arc1 = new Pen(Color.FromArgb(240, 249, 115, 22), 2.2f))
                        using (Pen arc2 = new Pen(Color.FromArgb(215, 253, 186, 116), 2.0f)) {
                            arc1.StartCap = LineCap.Round;
                            arc1.EndCap = LineCap.Round;
                            arc2.StartCap = LineCap.Round;
                            arc2.EndCap = LineCap.Round;
                            g.DrawArc(arc1, orbCx - arcR, orbCy - arcR, arcR * 2f, arcR * 2f, a1, 105f);
                            g.DrawArc(arc2, orbCx - (orbR - 0.5f), orbCy - (orbR - 0.5f), (orbR - 0.5f) * 2f, (orbR - 0.5f) * 2f, a2, 85f);
                        }
                    } else if (curMode == "listening") {
                        double dotAngle = sec * 2.8;
                        float dr = orbR + 3.2f;
                        float dx = orbCx + (float)(Math.Cos(dotAngle) * dr);
                        float dy = orbCy + (float)(Math.Sin(dotAngle) * dr);
                        using (SolidBrush dotBrush = new SolidBrush(Color.FromArgb(240, 255, 45, 56))) {
                            g.FillEllipse(dotBrush, dx - 2.3f, dy - 2.3f, 4.6f, 4.6f);
                        }
                    }

                    // The Saydo mark, breathing gently
                    float markScale = curMode == "armed"
                        ? (float)(0.96 + 0.03 * Math.Sin(sec * 2.4))
                        : (float)(0.97 + 0.06 * Math.Abs(Math.Sin(sec * 5.0)));
                    DrawSaydoMark(g, orbCx, orbCy, markColor, markScale * sizeScale);
                }
            }
            Native.ApplyBitmap(this, frameBmp, winX, winY);
        }
    }

    public static class AppHost {
        private static CursorCompanionForm companion;
        private static HighlightOverlayForm highlight;

        public static void Run() {
            try { Native.SetProcessDpiAwarenessContext(new IntPtr(-4)); }
            catch { try { Native.SetProcessDPIAware(); } catch { } }

            highlight = new HighlightOverlayForm();
            companion = new CursorCompanionForm(highlight);

            // Force handle creation offscreen so BeginInvoke is immediately safe
            IntPtr dummy1 = highlight.Handle;
            IntPtr dummy2 = companion.Handle;
            GC.KeepAlive(dummy1);
            GC.KeepAlive(dummy2);

            Thread reader = new Thread(new ThreadStart(ReadStdinLoop));
            reader.IsBackground = true;
            reader.Start();

            Application.Run();
        }

        private static void ReadStdinLoop() {
            try {
                using (System.IO.StreamReader sr = new System.IO.StreamReader(Console.OpenStandardInput(), new System.Text.UTF8Encoding(false))) {
                    string line;
                    while ((line = sr.ReadLine()) != null) {
                        if (line.Length == 0) continue;
                        string[] parts = line.Split('\t');
                        string cmd = parts[0];
                        if (cmd == "QUIT") {
                            break;
                        } else if (cmd == "HIDE") {
                            companion.HideOrb();
                            highlight.HideBox();
                        } else if (cmd == "SIZE" && parts.Length >= 2) {
                            int sz;
                            if (int.TryParse(parts[1], out sz)) {
                                companion.SetSize(sz);
                            }
                        } else if (cmd == "STATE" && parts.Length >= 3) {
                            string m = parts[1];
                            bool l = (parts[2] == "1");
                            string lbl = parts.Length > 3 ? parts[3] : "";
                            string tr = parts.Length > 4 ? parts[4] : "";
                            companion.SetState(m, l, lbl, tr);
                        } else if (cmd == "RIPPLE" && parts.Length >= 4) {
                            companion.TriggerRipple(parts[3]);
                        } else if (cmd == "HIGHLIGHT" && parts.Length >= 6) {
                            int x, y, w, h;
                            long ms;
                            if (int.TryParse(parts[1], out x)
                                && int.TryParse(parts[2], out y)
                                && int.TryParse(parts[3], out w)
                                && int.TryParse(parts[4], out h)
                                && long.TryParse(parts[5], out ms)) {
                                string lbl = parts.Length > 6 ? parts[6] : "";
                                highlight.ShowBox(x, y, w, h, lbl, ms);
                            }
                        }
                    }
                }
            } catch { }

            try {
                if (companion != null && companion.IsHandleCreated && !companion.IsDisposed) {
                    companion.BeginInvoke(new MethodInvoker(Application.Exit));
                    return;
                }
            } catch { }
            Application.Exit();
        }
    }
}
'@
[SaydoOverlay.AppHost]::Run()
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_sanitizes_overlay_wire_commands() {
        let state = format_overlay_command(&CursorOverlayEvent::State {
            mode: CursorOverlayMode::Acting,
            listening: true,
            label: Some("Moving\tcursor\nnow".to_owned()),
            transcript: Some("open\r\ngoogle".to_owned()),
        });
        assert_eq!(state, "STATE\tacting\t1\tMoving cursor now\topen google\n");

        let ripple = format_overlay_command(&CursorOverlayEvent::Ripple {
            x: 640,
            y: 360,
            kind: "right-click".to_owned(),
        });
        assert_eq!(ripple, "RIPPLE\t640\t360\tright-click\n");

        let highlight = format_overlay_command(&CursorOverlayEvent::Highlight {
            x: 100,
            y: 200,
            width: 4,
            height: 5,
            label: Some("Click\there".to_owned()),
            duration_ms: 50_000,
        });
        assert_eq!(
            highlight,
            "HIGHLIGHT\t100\t200\t16\t16\t15000\tClick here\n"
        );

        let armed = format_overlay_command(&CursorOverlayEvent::State {
            mode: CursorOverlayMode::Armed,
            listening: false,
            label: None,
            transcript: None,
        });
        assert_eq!(armed, "STATE\tarmed\t0\t\t\n");

        assert_eq!(format_overlay_command(&CursorOverlayEvent::Size(1)), "SIZE\t1\n");
        assert_eq!(format_overlay_command(&CursorOverlayEvent::Size(9)), "SIZE\t3\n");
        assert_eq!(format_overlay_command(&CursorOverlayEvent::Hide), "HIDE\n");
    }
}
