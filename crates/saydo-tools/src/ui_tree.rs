//! Windows UI Automation tree-first control scanner and 2D spatial layout matrix formatter.

use crate::error::ToolError;
#[cfg(windows)]
use std::sync::{Mutex, OnceLock};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub(crate) struct UiElementSummary {
    pub(crate) id: String,
    pub(crate) role: String,
    pub(crate) name: String,
    pub(crate) cx: i32,
    pub(crate) cy: i32,
    pub(crate) focused: bool,
    pub(crate) is_password: bool,
    pub(crate) value: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct UiScanResult {
    pub(crate) win_x: i32,
    pub(crate) win_y: i32,
    pub(crate) win_w: i32,
    pub(crate) win_h: i32,
    pub(crate) elements: Vec<UiElementSummary>,
}

/// Renders a compact 2D spatial layout matrix (`cols x rows`, default `12 x 6`) mapping each
/// control's center into the foreground window's geometry so models understand layout without
/// requiring a screenshot.
fn render_spatial_matrix(scan: &UiScanResult, cols: usize, rows: usize) -> String {
    if scan.elements.is_empty() || scan.win_w <= 0 || scan.win_h <= 0 || cols == 0 || rows == 0 {
        return String::new();
    }
    let mut grid: Vec<Vec<Vec<&str>>> = vec![vec![Vec::new(); cols]; rows];
    for el in &scan.elements {
        let rx = ((el.cx - scan.win_x) as f64 / f64::from(scan.win_w)).clamp(0.0, 0.9999);
        let ry = ((el.cy - scan.win_y) as f64 / f64::from(scan.win_h)).clamp(0.0, 0.9999);
        let c = ((rx * cols as f64) as usize).min(cols - 1);
        let r = ((ry * rows as f64) as usize).min(rows - 1);
        if grid[r][c].len() < 3 {
            grid[r][c].push(el.id.as_str());
        }
    }
    let mut out = Vec::new();
    out.push(format!(
        "Spatial layout matrix ({cols}x{rows}, window {}x{} at {},{}):",
        scan.win_w, scan.win_h, scan.win_x, scan.win_y
    ));
    for (r, row) in grid.iter().enumerate() {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .filter(|(_, cell)| !cell.is_empty())
            .map(|(c, cell)| format!("C{}:{}", c + 1, cell.join(",")))
            .collect();
        if !cells.is_empty() {
            out.push(format!("  R{}: {}", r + 1, cells.join(" | ")));
        }
    }
    out.join("\n")
}

/// Formats a `UiScanResult` as a 2D spatial matrix followed by the numbered element index.
pub(crate) fn format_controls_with_matrix(scan: &UiScanResult) -> String {
    let mut sections = Vec::new();
    let matrix = render_spatial_matrix(scan, 12, 6);
    if !matrix.is_empty() {
        sections.push(matrix);
    }
    let mut lines = vec![format!("Interactive controls ({}):", scan.elements.len())];
    for el in &scan.elements {
        let focus_tag = if el.focused { " [focused]" } else { "" };
        let pw_tag = if el.is_password { " [password]" } else { "" };
        let val_tag = match &el.value {
            Some(v) if !el.is_password && !v.is_empty() => format!(" value=\"{v}\""),
            _ => String::new(),
        };
        lines.push(format!(
            "  [{}] {} \"{}\" ({}, {}){focus_tag}{pw_tag}{val_tag}",
            el.id, el.role, el.name, el.cx, el.cy
        ));
    }
    sections.push(lines.join("\n"));
    sections.join("\n\n")
}

#[cfg(windows)]
const UIA_READY_TIMEOUT: Duration = Duration::from_millis(8_000);
#[cfg(windows)]
const UIA_SCAN_TIMEOUT: Duration = Duration::from_millis(3_000);

#[cfg(windows)]
struct WarmUiaHelper {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    lines_rx: std::sync::mpsc::Receiver<std::io::Result<String>>,
}

#[cfg(windows)]
impl WarmUiaHelper {
    fn spawn() -> Result<Self, ToolError> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -ReferencedAssemblies UIAutomationClient, UIAutomationTypes, WindowsBase -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Automation;

public static class SaydoUiaScanner {
    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [StructLayout(LayoutKind.Sequential)]
    private struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);

    private static string Clean(string s, int maxLen) {
        if (string.IsNullOrEmpty(s)) return "";
        var sb = new StringBuilder(Math.Min(s.Length, maxLen));
        bool prevSpace = false;
        foreach (char c in s.Trim()) {
            char m = (c == '\t' || c == '\r' || c == '\n' || char.IsControl(c)) ? ' ' : c;
            if (m == ' ') {
                if (!prevSpace && sb.Length > 0) sb.Append(' ');
                prevSpace = true;
            } else {
                sb.Append(m);
                prevSpace = false;
            }
            if (sb.Length >= maxLen) break;
        }
        return sb.ToString().Trim();
    }

    public static void RunLoop() {
        var cacheReq = new CacheRequest();
        cacheReq.TreeScope = TreeScope.Element;
        cacheReq.Add(AutomationElement.NameProperty);
        cacheReq.Add(AutomationElement.ControlTypeProperty);
        cacheReq.Add(AutomationElement.BoundingRectangleProperty);
        cacheReq.Add(AutomationElement.IsEnabledProperty);
        cacheReq.Add(AutomationElement.IsOffscreenProperty);
        cacheReq.Add(AutomationElement.HasKeyboardFocusProperty);
        cacheReq.Add(AutomationElement.IsPasswordProperty);
        cacheReq.Add(ValuePattern.Pattern);
        cacheReq.Add(ValuePattern.ValueProperty);

        var walker = TreeWalker.ControlViewWalker;
        Console.WriteLine("READY");
        Console.Out.Flush();

        string line;
        while ((line = Console.ReadLine()) != null) {
            if (line == "QUIT") break;
            if (line != "SCAN") continue;
            try {
                IntPtr hwnd = GetForegroundWindow();
                if (hwnd == IntPtr.Zero) {
                    Console.WriteLine("BEGIN\t0\t0\t0\t0");
                    Console.WriteLine("END");
                    Console.Out.Flush();
                    continue;
                }
                RECT wr;
                GetWindowRect(hwnd, out wr);
                int wx = wr.Left, wy = wr.Top, ww = Math.Max(0, wr.Right - wr.Left), wh = Math.Max(0, wr.Bottom - wr.Top);
                Console.WriteLine("BEGIN\t" + wx + "\t" + wy + "\t" + ww + "\t" + wh);
                using (cacheReq.Activate()) {
                    var root = AutomationElement.FromHandle(hwnd);
                    if (root != null) {
                        var queue = new System.Collections.Generic.Queue<AutomationElement>();
                        queue.Enqueue(root);
                        int visited = 0;
                        int count = 0;
                        while (queue.Count > 0 && count < 150 && visited < 2500) {
                            var cur = queue.Dequeue();
                            AutomationElement child = null;
                            try { child = walker.GetFirstChild(cur); } catch {}
                            while (child != null && count < 150 && visited < 2500) {
                                visited++;
                                try {
                                    queue.Enqueue(child);
                                    Rect r = child.Cached.BoundingRectangle;
                                    if (!r.IsEmpty && r.Width >= 4 && r.Height >= 4 && child.Cached.IsEnabled && !child.Cached.IsOffscreen) {
                                        string role = child.Cached.ControlType.ProgrammaticName;
                                        if (role.StartsWith("ControlType.")) role = role.Substring(12);
                                        if (role != "ScrollBar" && role != "Thumb" && role != "Separator" && role != "ToolTip") {
                                            string name = Clean(child.Cached.Name, 72);
                                            bool interactive = role == "Edit" || role == "ComboBox" || role == "CheckBox" ||
                                                role == "RadioButton" || role == "Button" || role == "Hyperlink" ||
                                                role == "MenuItem" || role == "TabItem" || role == "ListItem" || role == "TreeItem";
                                            if (name.Length > 0 || interactive) {
                                                bool focused = child.Cached.HasKeyboardFocus;
                                                bool isPw = child.Cached.IsPassword;
                                                string val = "";
                                                if (!isPw) {
                                                    object patObj;
                                                    if (child.TryGetCachedPattern(ValuePattern.Pattern, out patObj)) {
                                                        val = Clean(((ValuePattern)patObj).Cached.Value, 48);
                                                    }
                                                }
                                                count++;
                                                int x = (int)Math.Round(r.X);
                                                int y = (int)Math.Round(r.Y);
                                                int w = (int)Math.Round(r.Width);
                                                int h = (int)Math.Round(r.Height);
                                                Console.WriteLine(
                                                    "e" + count + "\t" + role + "\t" + name + "\t" +
                                                    x + "\t" + y + "\t" + w + "\t" + h + "\t" +
                                                    (focused ? "1" : "0") + "\t" + (isPw ? "1" : "0") + "\t" + val
                                                );
                                            }
                                        }
                                    }
                                } catch {}
                                try { child = walker.GetNextSibling(child); } catch { child = null; }
                            }
                        }
                    }
                }
            } catch {}
            Console.WriteLine("END");
            Console.Out.Flush();
        }
    }
}
'@
[SaydoUiaScanner]::RunLoop()
"#;
        let mut child = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ToolError::Io(std::io::Error::other("UIA helper missing stdin")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ToolError::Io(std::io::Error::other("UIA helper missing stdout")))?;
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("saydo-uia-reader".to_owned())
            .spawn(move || {
                use std::io::BufRead;
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines() {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        let helper = Self {
            child,
            stdin,
            lines_rx: rx,
        };
        // Wait for one-time C# compilation handshake before returning ready.
        match helper.lines_rx.recv_timeout(UIA_READY_TIMEOUT) {
            Ok(Ok(line)) if line.trim() == "READY" => Ok(helper),
            Ok(Ok(other)) => Err(ToolError::Io(std::io::Error::other(format!(
                "unexpected UIA helper banner: {other}"
            )))),
            Ok(Err(e)) => Err(ToolError::Io(e)),
            Err(_) => Err(ToolError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "warm UIA helper startup timed out",
            ))),
        }
    }

    fn scan(&mut self) -> Result<UiScanResult, ToolError> {
        use std::io::Write;
        self.stdin
            .write_all(b"SCAN\n")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;

        let deadline = Instant::now() + UIA_SCAN_TIMEOUT;
        let mut win_x = 0i32;
        let mut win_y = 0i32;
        let mut win_w = 0i32;
        let mut win_h = 0i32;
        let mut elements = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(ToolError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "warm UIA scan timed out",
                )));
            }
            let line = match self.lines_rx.recv_timeout(remaining) {
                Ok(Ok(l)) => l,
                Ok(Err(e)) => return Err(ToolError::Io(e)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    return Err(ToolError::Io(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "warm UIA scan timed out",
                    )));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(ToolError::Io(std::io::Error::other(
                        "warm UIA helper closed stdout",
                    )));
                }
            };
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed == "END" {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("BEGIN\t") {
                let parts: Vec<&str> = rest.split('\t').collect();
                if parts.len() >= 4 {
                    win_x = parts[0].parse().unwrap_or(0);
                    win_y = parts[1].parse().unwrap_or(0);
                    win_w = parts[2].parse().unwrap_or(0);
                    win_h = parts[3].parse().unwrap_or(0);
                }
                continue;
            }
            let parts: Vec<&str> = trimmed.split('\t').collect();
            if parts.len() < 9 {
                continue;
            }
            let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                parts[3].parse::<i32>(),
                parts[4].parse::<i32>(),
                parts[5].parse::<i32>(),
                parts[6].parse::<i32>(),
            ) else {
                continue;
            };
            let focused = parts[7] == "1";
            let is_password = parts[8] == "1";
            let value = parts
                .get(9)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty() && !is_password)
                .map(str::to_owned);
            elements.push(UiElementSummary {
                id: parts[0].to_owned(),
                role: parts[1].to_owned(),
                name: parts[2].to_owned(),
                cx: x.saturating_add(w / 2),
                cy: y.saturating_add(h / 2),
                focused,
                is_password,
                value,
            });
        }
        Ok(UiScanResult {
            win_x,
            win_y,
            win_w,
            win_h,
            elements,
        })
    }
}

#[cfg(windows)]
impl Drop for WarmUiaHelper {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[cfg(windows)]
static WARM_UIA: OnceLock<Mutex<Option<WarmUiaHelper>>> = OnceLock::new();

/// Pre-warms the hidden UI Automation helper on a background thread so the first `controls`
/// scan does not pay the one-time startup cost. No-op in tests or on non-Windows platforms.
pub fn warm_ui_controls_helper() {
    #[cfg(windows)]
    if !cfg!(test) {
        let _ = std::thread::Builder::new()
            .name("saydo-uia-warm".to_owned())
            .spawn(|| {
                let cell = WARM_UIA.get_or_init(|| Mutex::new(None));
                let mut guard = cell
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if guard.is_none()
                    && let Ok(helper) = WarmUiaHelper::spawn()
                {
                    *guard = Some(helper);
                }
            });
    }
}

/// Reads up to 150 interactive UI Automation elements from the foreground window on Windows
/// via a warm persistent hidden `UIAutomationClient` + `CacheRequest` helper (~15-30ms per scan,
/// keeping Rust 100% `#![forbid(unsafe_code)]`).
pub(crate) fn collect_foreground_ui_elements() -> Result<UiScanResult, ToolError> {
    #[cfg(not(windows))]
    {
        Err(ToolError::Io(std::io::Error::other(
            "UI Automation `controls` inspection is currently supported on Windows only",
        )))
    }
    #[cfg(windows)]
    {
        let cell = WARM_UIA.get_or_init(|| Mutex::new(None));
        let mut guard = cell
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(WarmUiaHelper::spawn()?);
        }
        if let Some(helper) = guard.as_mut() {
            match helper.scan() {
                Ok(res) => return Ok(res),
                Err(_) => {
                    // Helper exited or pipe broke; respawn once transparently.
                    *guard = Some(WarmUiaHelper::spawn()?);
                }
            }
        }
        let helper = guard
            .as_mut()
            .ok_or_else(|| ToolError::Io(std::io::Error::other("UIA helper unavailable")))?;
        helper.scan()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_matrix_maps_elements_and_masks_passwords() {
        let scan = UiScanResult {
            win_x: 100,
            win_y: 50,
            win_w: 1200,
            win_h: 600,
            elements: vec![
                UiElementSummary {
                    id: "e1".to_owned(),
                    role: "Button".to_owned(),
                    name: "Save".to_owned(),
                    cx: 160,
                    cy: 85,
                    focused: true,
                    is_password: false,
                    value: None,
                },
                UiElementSummary {
                    id: "e2".to_owned(),
                    role: "Edit".to_owned(),
                    name: "Password".to_owned(),
                    cx: 1000,
                    cy: 515,
                    focused: false,
                    is_password: true,
                    value: Some("super_secret".to_owned()),
                },
            ],
        };
        let rendered = format_controls_with_matrix(&scan);
        assert!(rendered.contains("Spatial layout matrix (12x6"));
        assert!(rendered.contains("R1: C1:e1"));
        assert!(rendered.contains("R5: C10:e2"));
        assert!(rendered.contains("[e1] Button \"Save\" (160, 85) [focused]"));
        assert!(rendered.contains("[password]"));
        assert!(!rendered.contains("super_secret"));
    }
}
