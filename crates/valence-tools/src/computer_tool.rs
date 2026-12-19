use crate::cursor_overlay;
use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use chrono::Utc;
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};
use uuid::Uuid;
use valence_gemini::{ToolDescriptor, ToolSchema};
use valence_sentinel::Sentinel;
use xcap::{Monitor, Window};

/// Lightweight snapshot metadata gathered without capturing display pixels.
#[derive(Debug, Clone)]
pub struct DesktopSnapshotMeta {
    /// Formatted display, cursor, and top-windows summary for prompt injection.
    pub summary: String,
    /// Title of the currently focused desktop window, if any.
    pub focused_window: Option<String>,
    /// Primary monitor `(width, height)` in pixels.
    pub screen_size: (i32, i32),
}

const DESKTOP_META_CACHE_TTL: Duration = Duration::from_millis(750);

static DESKTOP_META_CACHE: OnceLock<Mutex<Option<(Instant, DesktopSnapshotMeta)>>> =
    OnceLock::new();

fn desktop_meta_cache() -> &'static Mutex<Option<(Instant, DesktopSnapshotMeta)>> {
    DESKTOP_META_CACHE.get_or_init(|| Mutex::new(None))
}

/// A desktop has one cursor and one keyboard focus. Every control command (a `sequence`
/// counts as one) holds this lease while it sends input, so agents running at the same time
/// never interleave their mouse moves or keystrokes. Screenshots and other tools do not wait.
// ponytail: one lease per process, held per command. Another agent can still move the focus
// between two commands of one agent (use `sequence` with `focus_window` first); a lease per
// agent across commands, or one across processes (UI + CLI), when that bites.
static INPUT_LEASE: Mutex<()> = Mutex::new(());

/// Longest total `wait` one `sequence` may ask for.
const MAX_SEQUENCE_WAIT_MS: u64 = 10_000;
/// Longest one command may hold the lease; it is cut before its next step after that.
const HOLD_LIMIT: Duration = Duration::from_secs(25);
/// Longest a command queues for the lease before it gives up with "desktop busy".
const QUEUE_LIMIT: Duration = Duration::from_secs(40);
/// How often a queued command, and a running `wait`, look at Stop and the limits.
const FENCE_POLL: Duration = Duration::from_millis(10);

tokio::task_local! {
    static INPUT_STOP: tokio::sync::watch::Receiver<bool>;
}

/// Runs `call` so that desktop input sent inside it is cut between its steps, and leaves the
/// lease queue, once `stop` turns true. Without it, a started command runs to its end.
pub async fn with_input_stop<F: Future>(
    stop: tokio::sync::watch::Receiver<bool>,
    call: F,
) -> F::Output {
    INPUT_STOP.scope(stop, call).await
}

/// What a command checks before every step and while it waits: Stop and its hold limit.
#[derive(Debug)]
struct Fence {
    stop: Option<tokio::sync::watch::Receiver<bool>>,
    until: Instant,
}

impl Fence {
    fn stopped(stop: Option<&tokio::sync::watch::Receiver<bool>>) -> bool {
        stop.is_some_and(|s| *s.borrow())
    }

    fn check(&self) -> Result<(), ToolError> {
        if Self::stopped(self.stop.as_ref()) {
            return Err(ToolError::InputCut("stopped".to_owned()));
        }
        if Instant::now() >= self.until {
            return Err(ToolError::InputCut(format!(
                "held the desktop for {}s, the most one command may",
                HOLD_LIMIT.as_secs()
            )));
        }
        Ok(())
    }

    /// Sleeps `ms`, checking the fence every `FENCE_POLL`.
    fn sleep(&self, ms: u64) -> Result<(), ToolError> {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            self.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(FENCE_POLL));
        }
    }
}

/// Runs `send` under the input lease and returns its result with how long it queued. Stop
/// or `queue` ends the wait without sending anything; `hold` bounds the fence `send` checks.
// ponytail: polled `try_lock`, not a fair queue: a waiter can be overtaken, bounded by `queue`.
// A FIFO (or user-first) queue when several agents fight for the desktop for real.
fn with_input_lease<T>(
    stop: Option<tokio::sync::watch::Receiver<bool>>,
    hold: Duration,
    queue: Duration,
    send: impl FnOnce(&Fence) -> Result<T, ToolError>,
) -> Result<(T, Duration), ToolError> {
    let asked = Instant::now();
    let _lease = loop {
        match INPUT_LEASE.try_lock() {
            Ok(lease) => break lease,
            // A panic in another sender leaves no input state behind that the lease protects.
            Err(TryLockError::Poisoned(lease)) => break lease.into_inner(),
            Err(TryLockError::WouldBlock) => {}
        }
        if Fence::stopped(stop.as_ref()) {
            return Err(ToolError::InputCut(
                "stopped while waiting for the desktop".to_owned(),
            ));
        }
        if asked.elapsed() >= queue {
            return Err(ToolError::InputCut(format!(
                "desktop busy: another agent kept it for {}s; try again later",
                queue.as_secs()
            )));
        }
        std::thread::sleep(FENCE_POLL);
    };
    let waited = asked.elapsed();
    let fence = Fence {
        stop,
        until: Instant::now() + hold,
    };
    fence.check()?;
    Ok((send(&fence)?, waited))
}

/// Native embedded computer-use tool (screen capture via `xcap`, input simulation via `enigo`),
/// built directly into Valence with zero external desktop app dependencies.
#[derive(Debug, Clone)]
pub struct ComputerTool {
    cell_dir: PathBuf,
    dry_run: bool,
}

impl ComputerTool {
    /// Creates a `ComputerTool` saving screenshots inside `<cell_dir>/.valence/screenshots`.
    #[must_use]
    pub fn new(cell_dir: impl Into<PathBuf>, dry_run: bool) -> Self {
        Self {
            cell_dir: cell_dir.into(),
            dry_run,
        }
    }

    fn err(reason: impl Into<String>) -> ToolError {
        ToolError::InvalidArgs {
            tool: "computer".to_owned(),
            reason: reason.into(),
        }
    }

    fn req_i32(args: &Value, key: &str) -> Result<i32, ToolError> {
        let raw = args
            .get(key)
            .and_then(Value::as_i64)
            .ok_or_else(|| Self::err(format!("missing integer field `{key}`")))?;
        i32::try_from(raw).map_err(|_| Self::err(format!("`{key}` out of i32 range")))
    }

    fn parse_button(raw: Option<&str>) -> Result<Button, ToolError> {
        match raw.unwrap_or("left").trim().to_ascii_lowercase().as_str() {
            "left" => Ok(Button::Left),
            "right" => Ok(Button::Right),
            "middle" => Ok(Button::Middle),
            other => Err(Self::err(format!(
                "unsupported mouse button `{other}`; expected left, right, or middle"
            ))),
        }
    }

    fn parse_key(raw: &str) -> Result<Key, ToolError> {
        let normalized = raw.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return Err(Self::err("key cannot be empty"));
        }
        let key = match normalized.as_str() {
            "enter" | "return" => Key::Return,
            "tab" => Key::Tab,
            "escape" | "esc" => Key::Escape,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "space" => Key::Space,
            "up" | "arrowup" => Key::UpArrow,
            "down" | "arrowdown" => Key::DownArrow,
            "left" | "arrowleft" => Key::LeftArrow,
            "right" | "arrowright" => Key::RightArrow,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            "f1" => Key::F1,
            "f2" => Key::F2,
            "f3" => Key::F3,
            "f4" => Key::F4,
            "f5" => Key::F5,
            "f6" => Key::F6,
            "f7" => Key::F7,
            "f8" => Key::F8,
            "f9" => Key::F9,
            "f10" => Key::F10,
            "f11" => Key::F11,
            "f12" => Key::F12,
            "ctrl" | "control" => Key::Control,
            "alt" | "option" => Key::Alt,
            "shift" => Key::Shift,
            "meta" | "win" | "super" | "cmd" | "command" => Key::Meta,
            #[cfg(target_os = "windows")]
            "a" => Key::A,
            #[cfg(target_os = "windows")]
            "b" => Key::B,
            #[cfg(target_os = "windows")]
            "c" => Key::C,
            #[cfg(target_os = "windows")]
            "d" => Key::D,
            #[cfg(target_os = "windows")]
            "e" => Key::E,
            #[cfg(target_os = "windows")]
            "f" => Key::F,
            #[cfg(target_os = "windows")]
            "g" => Key::G,
            #[cfg(target_os = "windows")]
            "h" => Key::H,
            #[cfg(target_os = "windows")]
            "i" => Key::I,
            #[cfg(target_os = "windows")]
            "j" => Key::J,
            #[cfg(target_os = "windows")]
            "k" => Key::K,
            #[cfg(target_os = "windows")]
            "l" => Key::L,
            #[cfg(target_os = "windows")]
            "m" => Key::M,
            #[cfg(target_os = "windows")]
            "n" => Key::N,
            #[cfg(target_os = "windows")]
            "o" => Key::O,
            #[cfg(target_os = "windows")]
            "p" => Key::P,
            #[cfg(target_os = "windows")]
            "q" => Key::Q,
            #[cfg(target_os = "windows")]
            "r" => Key::R,
            #[cfg(target_os = "windows")]
            "s" => Key::S,
            #[cfg(target_os = "windows")]
            "t" => Key::T,
            #[cfg(target_os = "windows")]
            "u" => Key::U,
            #[cfg(target_os = "windows")]
            "v" => Key::V,
            #[cfg(target_os = "windows")]
            "w" => Key::W,
            #[cfg(target_os = "windows")]
            "x" => Key::X,
            #[cfg(target_os = "windows")]
            "y" => Key::Y,
            #[cfg(target_os = "windows")]
            "z" => Key::Z,
            #[cfg(target_os = "windows")]
            "0" => Key::Num0,
            #[cfg(target_os = "windows")]
            "1" => Key::Num1,
            #[cfg(target_os = "windows")]
            "2" => Key::Num2,
            #[cfg(target_os = "windows")]
            "3" => Key::Num3,
            #[cfg(target_os = "windows")]
            "4" => Key::Num4,
            #[cfg(target_os = "windows")]
            "5" => Key::Num5,
            #[cfg(target_os = "windows")]
            "6" => Key::Num6,
            #[cfg(target_os = "windows")]
            "7" => Key::Num7,
            #[cfg(target_os = "windows")]
            "8" => Key::Num8,
            #[cfg(target_os = "windows")]
            "9" => Key::Num9,
            _ => {
                let mut chars = raw.trim().chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Key::Unicode(c),
                    _ => {
                        return Err(Self::err(format!(
                            "unsupported key name `{raw}`; pass a standard key name or single character"
                        )));
                    }
                }
            }
        };
        Ok(key)
    }

    fn screenshots_dir(&self) -> PathBuf {
        self.cell_dir.join(".valence").join("screenshots")
    }

    fn collect_monitors() -> Result<Vec<MonitorSummary>, ToolError> {
        let monitors =
            Monitor::all().map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        let mut out = Vec::with_capacity(monitors.len());
        for (idx, m) in monitors.iter().enumerate() {
            let name = m.name().unwrap_or_else(|_| format!("Monitor {}", idx + 1));
            let x = m.x().unwrap_or(0);
            let y = m.y().unwrap_or(0);
            let width = m.width().unwrap_or(0);
            let height = m.height().unwrap_or(0);
            let is_primary = m.is_primary().unwrap_or(idx == 0);
            out.push(MonitorSummary {
                index: idx,
                name,
                x,
                y,
                width,
                height,
                is_primary,
            });
        }
        Ok(out)
    }

    fn collect_windows() -> Result<Vec<WindowSummary>, ToolError> {
        let windows =
            Window::all().map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        let mut out = Vec::new();
        for w in &windows {
            if w.is_minimized().unwrap_or(false) {
                continue;
            }
            let width = w.width().unwrap_or(0);
            let height = w.height().unwrap_or(0);
            if width == 0 || height == 0 {
                continue;
            }
            let title = w.title().unwrap_or_default();
            if title.trim().is_empty() {
                continue;
            }
            out.push(WindowSummary {
                id: w.id().unwrap_or(0),
                title,
                app_name: w.app_name().unwrap_or_default(),
                x: w.x().unwrap_or(0),
                y: w.y().unwrap_or(0),
                width,
                height,
                is_focused: w.is_focused().unwrap_or(false),
            });
        }
        Ok(out)
    }

    /// Returns screenshot-free desktop metadata (`summary`, `focused_window`, `screen_size`).
    #[must_use]
    pub fn quick_desktop_snapshot_info() -> Option<DesktopSnapshotMeta> {
        let monitors = Self::collect_monitors().ok()?;
        let windows = Self::collect_windows().unwrap_or_default();
        let cursor = Self::cursor_coords().ok();

        let mut lines = Vec::new();
        let mut screen_size = (1920, 1080);
        if let Some(primary) = monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| monitors.first())
        {
            screen_size = (
                i32::try_from(primary.width).unwrap_or(1920),
                i32::try_from(primary.height).unwrap_or(1080),
            );
            lines.push(format!(
                "Display: {} {}x{} at ({}, {})",
                primary.name, primary.width, primary.height, primary.x, primary.y
            ));
        }
        if let Some((cx, cy)) = cursor {
            lines.push(format!("Cursor: ({cx}, {cy})"));
        }
        lines.push(format!(
            "Visible windows (top {} of {}):",
            windows.len().min(12),
            windows.len()
        ));
        let mut focused_window = None;
        for w in windows.iter().take(12) {
            if w.is_focused && focused_window.is_none() {
                focused_window = Some(w.title.clone());
            }
            let center_x = w.x + (w.width as i32) / 2;
            let center_y = w.y + (w.height as i32) / 2;
            let focused = if w.is_focused { " [focused]" } else { "" };
            lines.push(format!(
                "  id={} [{}] \"{}\" rect=({}, {}, {}x{}) center=({}, {}){}",
                w.id, w.app_name, w.title, w.x, w.y, w.width, w.height, center_x, center_y, focused
            ));
        }
        Some(DesktopSnapshotMeta {
            summary: lines.join("\n"),
            focused_window,
            screen_size,
        })
    }

    /// Invalidates the short-lived desktop snapshot metadata cache after window focus or launch actions.
    pub fn invalidate_desktop_snapshot_cache() {
        if let Ok(mut guard) = desktop_meta_cache().lock() {
            *guard = None;
        }
    }

    /// Cached wrapper around `quick_desktop_snapshot_info` (750ms TTL) to avoid repeating OS
    /// window/monitor enumeration across back-to-back commands.
    #[must_use]
    pub fn quick_desktop_snapshot_info_cached() -> Option<DesktopSnapshotMeta> {
        if let Ok(guard) = desktop_meta_cache().lock()
            && let Some((captured_at, ref meta)) = *guard
            && captured_at.elapsed() < DESKTOP_META_CACHE_TTL
        {
            return Some(meta.clone());
        }
        let fresh = Self::quick_desktop_snapshot_info()?;
        if let Ok(mut guard) = desktop_meta_cache().lock() {
            *guard = Some((Instant::now(), fresh.clone()));
        }
        Some(fresh)
    }

    /// Returns a lightweight, screenshot-free summary of primary display, cursor position,
    /// and top 12 visible windows for low-latency Turn context injection.
    #[must_use]
    pub fn quick_desktop_summary() -> Option<String> {
        Self::quick_desktop_snapshot_info().map(|meta| meta.summary)
    }

    /// Captures the primary display PNG speculatively for Turn 1 vision queries.
    pub fn capture_speculative_screenshot(
        &self,
    ) -> Result<(String, PathBuf, u32, u32, String), ToolError> {
        self.capture_png(None, None, None)
    }

    fn cursor_coords() -> Result<(i32, i32), ToolError> {
        let enigo = Enigo::new(&Settings::default())
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        let (lx, ly) = enigo
            .location()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        Ok(enigo_to_physical(&enigo, lx, ly))
    }

    fn capture_png(
        &self,
        monitor_index: Option<usize>,
        window_id: Option<u32>,
        window_title: Option<&str>,
    ) -> Result<(String, PathBuf, u32, u32, String), ToolError> {
        let (img, label) = if window_id.is_some() || window_title.is_some() {
            let windows =
                Window::all().map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            let needle = window_title.map(|t| t.trim().to_ascii_lowercase());
            let found = windows.into_iter().find(|w| {
                if w.is_minimized().unwrap_or(false) {
                    return false;
                }
                if let Some(target_id) = window_id
                    && w.id().ok() == Some(target_id)
                {
                    return true;
                }
                if let Some(ref q) = needle {
                    return w
                        .title()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .contains(q);
                }
                false
            });
            let win = found.ok_or_else(|| {
                Self::err("no matching non-minimized window found for screenshot")
            })?;
            let label = format!("window `{}`", win.title().unwrap_or_default());
            let captured = win
                .capture_image()
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            (captured, label)
        } else {
            let monitors =
                Monitor::all().map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            if monitors.is_empty() {
                return Err(ToolError::Io(std::io::Error::other(
                    "no display monitors found",
                )));
            }
            let selected = if let Some(idx) = monitor_index {
                monitors
                    .into_iter()
                    .nth(idx)
                    .ok_or_else(|| Self::err(format!("monitor_index {idx} out of bounds")))?
            } else {
                let mut iter = monitors.into_iter();
                let first = iter.next().ok_or_else(|| {
                    ToolError::Io(std::io::Error::other("no display monitors found"))
                })?;
                if first.is_primary().unwrap_or(false) {
                    first
                } else {
                    iter.find(|m| m.is_primary().unwrap_or(false))
                        .unwrap_or(first)
                }
            };
            let label = format!(
                "display `{}`",
                selected.name().unwrap_or_else(|_| "primary".to_owned())
            );
            let captured = selected
                .capture_image()
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            (captured, label)
        };

        let width = img.width();
        let height = img.height();
        let dir = self.screenshots_dir();
        fs::create_dir_all(&dir)?;
        let ts = Utc::now().format("%Y%m%d-%H%M%S");
        let short = &Uuid::new_v4().simple().to_string()[..8];
        let file_name = format!("shot-{ts}-{short}.png");
        let path = dir.join(&file_name);
        img.save(&path)
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let abs_path = strip_verbatim_prefix(canonical);
        Ok((file_name, abs_path, width, height, label))
    }

    async fn handle_observe(&self, action: &str, args: &Value) -> Result<ToolOutput, ToolError> {
        if action == "annotate" {
            let x = Self::req_i32(args, "x")?;
            let y = Self::req_i32(args, "y")?;
            let width = args
                .get("width")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(120)
                .clamp(16, 1920);
            let height = args
                .get("height")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(48)
                .clamp(16, 1080);
            let label = args
                .get("label")
                .or_else(|| args.get("text"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let ms = args
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(2500)
                .clamp(400, 10_000);
            if self.dry_run {
                return Ok(ToolOutput::ok(format!(
                    "[DRY_RUN] Would highlight ({x}, {y}, {width}x{height})"
                ))
                .with_receipt(json!({
                    "kind": "computer",
                    "action": "annotate",
                    "dry_run": true,
                    "x": x,
                    "y": y,
                    "width": width,
                    "height": height,
                })));
            }
            cursor_overlay::notify_desktop_highlight(x, y, width, height, label, ms);
            return Ok(ToolOutput::ok(format!(
                "Highlighted ({x}, {y}, {width}x{height}) for {ms}ms"
            ))
            .with_receipt(json!({
                "kind": "computer",
                "action": "annotate",
                "x": x,
                "y": y,
                "width": width,
                "height": height,
                "ms": ms,
            })));
        }

        let this = self.clone();
        let action_owned = action.to_owned();
        let monitor_index = args
            .get("monitor_index")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok());
        let window_id = args
            .get("window_id")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let window_title = args
            .get("window_title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        tokio::task::spawn_blocking(move || match action_owned.as_str() {
			// Fixed read-only query; no part of it comes from the model.
			"battery" => {
				let out = std::process::Command::new("powershell.exe")
					.args([
						"-NoProfile",
						"-NonInteractive",
						"-Command",
						"Get-CimInstance Win32_Battery | ForEach-Object { \"$($_.EstimatedChargeRemaining)% \" + $(if ($_.BatteryStatus -in 1,4,5) { 'on battery' } else { 'plugged in' }) }",
					])
					.output()
					.map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
				if !out.status.success() {
					return Err(Self::err(format!(
						"could not read the battery: {}",
						String::from_utf8_lossy(&out.stderr).trim()
					)));
				}
				let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
				Ok(ToolOutput::ok(if text.is_empty() {
					"No battery found (desktop PC or not reported).".to_owned()
				} else {
					format!("Battery: {text}")
				}))
			}
            "screen_info" => {
                let monitors = Self::collect_monitors()?;
                let cursor = Self::cursor_coords().ok();
                let mut lines = vec![format!("Monitors ({}):", monitors.len())];
                for m in &monitors {
                    lines.push(format!(
                        "- [{}] `{}` {}x{} at ({}, {}){}",
                        m.index,
                        m.name,
                        m.width,
                        m.height,
                        m.x,
                        m.y,
                        if m.is_primary { " [primary]" } else { "" }
                    ));
                }
                if let Some((cx, cy)) = cursor {
                    lines.push(format!("Cursor: ({cx}, {cy})"));
                }
                Ok(ToolOutput::ok(lines.join("\n")))
            }
            "cursor_position" => {
                let (cx, cy) = Self::cursor_coords()?;
                Ok(ToolOutput::ok(format!("Cursor position: ({cx}, {cy})")))
            }
            "windows" => {
                let windows = Self::collect_windows()?;
                let mut lines = vec![format!("Visible windows ({}):", windows.len())];
                for w in windows.iter().take(40) {
                    lines.push(format!(
                        "- id={} [{}] `{}` at ({}, {}) {}x{}{}",
                        w.id,
                        w.app_name,
                        w.title,
                        w.x,
                        w.y,
                        w.width,
                        w.height,
                        if w.is_focused { " [focused]" } else { "" }
                    ));
                }
                Ok(ToolOutput::ok(lines.join("\n")))
            }
            "screenshot" => {
                cursor_overlay::notify_desktop_action("Looking at screen…");
                let (file, abs_path, width, height, label) =
                    this.capture_png(monitor_index, window_id, window_title.as_deref())?;
                Ok(ToolOutput::ok(format!(
                    "Captured {label} ({width}x{height}) -> .valence/screenshots/{file}\nScreenshot file: {}",
                    abs_path.display()
                ))
                .with_image(abs_path, "image/png")
                .with_receipt(json!({
                    "kind": "screenshot",
                    "file": file,
                    "width": width,
                    "height": height,
                    "label": label,
                })))
            }
            "snapshot" => {
                cursor_overlay::notify_desktop_action("Looking at screen…");
                let monitors = Self::collect_monitors()?;
                let windows = Self::collect_windows()?;
                let cursor = Self::cursor_coords().ok();
                let (file, abs_path, width, height, label) =
                    this.capture_png(monitor_index, window_id, window_title.as_deref())?;
                let mut lines = Vec::new();
                lines.push(format!(
                    "Snapshot captured {label} ({width}x{height}) -> .valence/screenshots/{file}\nScreenshot file: {}",
                    abs_path.display()
                ));
                if let Some((cx, cy)) = cursor {
                    lines.push(format!("Cursor: ({cx}, {cy})"));
                }
                lines.push(format!("Monitors ({}):", monitors.len()));
                for m in &monitors {
                    lines.push(format!(
                        "  [{}] {} {}x{} at ({}, {}){}",
                        m.index,
                        m.name,
                        m.width,
                        m.height,
                        m.x,
                        m.y,
                        if m.is_primary { " [primary]" } else { "" }
                    ));
                }
                lines.push(format!("Visible windows ({}):", windows.len()));
                for w in windows.iter().take(25) {
                    let center_x = w.x + (w.width as i32) / 2;
                    let center_y = w.y + (w.height as i32) / 2;
                    lines.push(format!(
                        "  id={} [{}] `{}` rect=({}, {}, {}x{}) center=({}, {}){}",
                        w.id,
                        w.app_name,
                        w.title,
                        w.x,
                        w.y,
                        w.width,
                        w.height,
                        center_x,
                        center_y,
                        if w.is_focused { " [focused]" } else { "" }
                    ));
                }
                Ok(ToolOutput::ok(lines.join("\n"))
                    .with_image(abs_path, "image/png")
                    .with_receipt(json!({
                        "kind": "screenshot",
                        "file": file,
                        "width": width,
                        "height": height,
                        "label": label,
                    })))
            }
            other => Err(Self::err(format!("unsupported observe action `{other}`"))),
        })
        .await
        .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?
    }

    async fn handle_control(&self, action: &str, args: &Value) -> Result<ToolOutput, ToolError> {
        let dry_run = self.dry_run;
        let cmd = Self::parse_control_cmd(action, args, true)?;
        if cmd.contains_secret_surrogate() {
            return Ok(ToolOutput::err(
                "refused to type unresolved `{{SECRET:...}}` surrogate into UI",
            ));
        }

        let summary = cmd.summary();
        let action_name = action.to_owned();
        let steps_meta = match &cmd {
            ControlCmd::Sequence { steps } => {
                Some(steps.iter().map(|s| s.summary()).collect::<Vec<_>>())
            }
            _ => None,
        };
        if dry_run {
            let mut receipt = json!({
                "kind": "computer",
                "action": action_name,
                "summary": summary,
                "dry_run": true,
            });
            if let Some(steps) = steps_meta {
                receipt["steps"] = json!(steps);
            }
            return Ok(ToolOutput::ok(format!("[DRY-RUN] Would {summary}")).with_receipt(receipt));
        }

        // Read on this task: the task-local does not follow into the blocking thread.
        let stop = INPUT_STOP.try_with(Clone::clone).ok();
        let waited = tokio::task::spawn_blocking(move || cmd.execute(stop))
            .await
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))??;

        let mut receipt = json!({
            "kind": "computer",
            "action": action_name,
            "summary": summary,
            "dry_run": false,
            "input_wait_ms": u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
        });
        if let Some(steps) = steps_meta {
            receipt["steps"] = json!(steps);
        }
        Ok(ToolOutput::ok(format!("Executed: {summary}")).with_receipt(receipt))
    }

    fn parse_control_cmd(
        action: &str,
        args: &Value,
        allow_sequence: bool,
    ) -> Result<ControlCmd, ToolError> {
        match action {
            "focus_window" => {
                let window_id = args
                    .get("window_id")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok());
                let window_title = args
                    .get("window_title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                if window_id.is_none() && window_title.is_none() {
                    return Err(Self::err(
                        "`focus_window` requires `window_id` or non-empty `window_title`",
                    ));
                }
                let move_cursor = args
                    .get("move_cursor")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                Ok(ControlCmd::FocusWindow {
                    window_id,
                    window_title,
                    move_cursor,
                })
            }
            "open_url" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Self::err("`open_url` requires non-empty `url`"))?
                    .to_owned();
                if !url.starts_with("http://") && !url.starts_with("https://") {
                    return Err(Self::err(
                        "`open_url` requires an `http://` or `https://` URL",
                    ));
                }
                if url.chars().any(|c| {
                    c.is_whitespace()
                        || c.is_control()
                        || matches!(c, '&' | '|' | '<' | '>' | '^' | '"')
                }) {
                    return Err(Self::err(
                        "`open_url` URL contains disallowed whitespace, control, or shell characters",
                    ));
                }
                let new_window = args
                    .get("new_window")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                Ok(ControlCmd::OpenUrl { url, new_window })
            }
            "open_app" => {
                let app_raw = args
                    .get("app")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Self::err("`open_app` requires non-empty `app`"))?;
                let new_window = args
                    .get("new_window")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
				// Any other name is looked up among the installed Start-menu apps when it runs.
				if app_raw.chars().count() > 80 || app_raw.chars().any(char::is_control) {
					return Err(Self::err(format!("unsupported app name `{app_raw}`")));
				}
				let app = normalize_app_alias(app_raw).map_or_else(|| app_raw.to_owned(), str::to_owned);
				Ok(ControlCmd::OpenApp { app, new_window })
            }
            "sequence" => {
                if !allow_sequence {
                    return Err(Self::err("nested `sequence` steps are not allowed"));
                }
                let arr = args
                    .get("steps")
                    .and_then(Value::as_array)
                    .filter(|a| !a.is_empty())
                    .ok_or_else(|| Self::err("`sequence` requires non-empty array `steps`"))?;
                if arr.len() > 16 {
                    return Err(Self::err("`sequence` supports at most 16 steps per call"));
                }
                let mut steps = Vec::with_capacity(arr.len());
                for (idx, step_val) in arr.iter().enumerate() {
                    let step_action =
                        step_val
                            .get("action")
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                Self::err(format!(
                                    "sequence step {idx} missing string field `action`"
                                ))
                            })?;
                    steps.push(Self::parse_control_cmd(step_action, step_val, false)?);
                }
                // Refuse up front a plan whose waits alone would run into `HOLD_LIMIT`.
                let waited: u64 = steps
                    .iter()
                    .map(|s| {
                        if let ControlCmd::Wait { ms } = s {
                            *ms
                        } else {
                            0
                        }
                    })
                    .sum();
                if waited > MAX_SEQUENCE_WAIT_MS {
                    return Err(Self::err(format!(
                        "`sequence` waits add up to {waited}ms; at most {MAX_SEQUENCE_WAIT_MS}ms per call"
                    )));
                }
                Ok(ControlCmd::Sequence { steps })
            }
            "move" => {
                if args.get("x").is_some() || args.get("y").is_some() {
                    Ok(ControlCmd::Move {
                        x: Self::req_i32(args, "x")?,
                        y: Self::req_i32(args, "y")?,
                    })
                } else {
                    let dx = args
                        .get("dx")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok());
                    let dy = args
                        .get("dy")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok());
                    if dx.is_none() && dy.is_none() {
                        return Err(Self::err(
                            "`move` requires (`x`, `y`) or relative (`dx`, `dy`) integers",
                        ));
                    }
                    Ok(ControlCmd::MoveRel {
                        dx: dx.unwrap_or(0),
                        dy: dy.unwrap_or(0),
                    })
                }
            }
            "click" | "double_click" | "right_click" => {
                let raw_x = args.get("x").and_then(Value::as_i64);
                let raw_y = args.get("y").and_then(Value::as_i64);
                let (x, y) = match (raw_x, raw_y) {
                    (Some(xv), Some(yv)) => (
                        Some(
                            i32::try_from(xv)
                                .map_err(|_| Self::err("field `x` is out of i32 range"))?,
                        ),
                        Some(
                            i32::try_from(yv)
                                .map_err(|_| Self::err("field `y` is out of i32 range"))?,
                        ),
                    ),
                    (None, None) => (None, None),
                    _ => {
                        return Err(Self::err(
                            "provide both `x` and `y`, or omit both to click at the current cursor position",
                        ));
                    }
                };
                let (button, double) = match action {
                    "double_click" => (Button::Left, true),
                    "right_click" => (Button::Right, false),
                    _ => (
                        Self::parse_button(args.get("button").and_then(Value::as_str))?,
                        false,
                    ),
                };
                Ok(ControlCmd::Click {
                    x,
                    y,
                    button,
                    double,
                })
            }
            "drag" => Ok(ControlCmd::Drag {
                from_x: Self::req_i32(args, "from_x")?,
                from_y: Self::req_i32(args, "from_y")?,
                to_x: Self::req_i32(args, "to_x")?,
                to_y: Self::req_i32(args, "to_y")?,
            }),
            "scroll" => {
                let delta_x = args.get("delta_x").and_then(Value::as_i64).unwrap_or(0);
                let delta_y = args.get("delta_y").and_then(Value::as_i64).unwrap_or(0);
                if delta_x == 0 && delta_y == 0 {
                    return Err(Self::err(
                        "`scroll` requires non-zero `delta_x` or `delta_y`",
                    ));
                }
                let x = args.get("x").and_then(Value::as_i64).map(|v| v as i32);
                let y = args.get("y").and_then(Value::as_i64).map(|v| v as i32);
                Ok(ControlCmd::Scroll {
                    x,
                    y,
                    delta_x: i32::try_from(delta_x).unwrap_or(0),
                    delta_y: i32::try_from(delta_y).unwrap_or(0),
                })
            }
            "type_text" => {
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Self::err("`type_text` requires non-empty `text`"))?
                    .to_owned();
                Ok(ControlCmd::TypeText { text })
            }
            "key" => {
                let raw = args
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Self::err("`key` requires string field `key`"))?;
                let parsed = Self::parse_key(raw)?;
                Ok(ControlCmd::Key {
                    label: raw.trim().to_owned(),
                    key: parsed,
                })
            }
            "hotkey" => {
                let arr = args
                    .get("keys")
                    .and_then(Value::as_array)
                    .filter(|a| !a.is_empty())
                    .ok_or_else(|| Self::err("`hotkey` requires non-empty string array `keys`"))?;
                let mut labels = Vec::with_capacity(arr.len());
                let mut keys = Vec::with_capacity(arr.len());
                for item in arr {
                    let s = item
                        .as_str()
                        .ok_or_else(|| Self::err("`keys` items must be strings"))?;
                    keys.push(Self::parse_key(s)?);
                    labels.push(s.trim().to_owned());
                }
                Ok(ControlCmd::Hotkey { labels, keys })
            }
            "wait" => {
                let ms = args
                    .get("ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(500)
                    .clamp(50, 5_000);
                Ok(ControlCmd::Wait { ms })
            }
            other => Err(Self::err(format!("unsupported action `{other}`"))),
        }
    }
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path
    }
}

struct MonitorSummary {
    index: usize,
    name: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    is_primary: bool,
}

struct WindowSummary {
    id: u32,
    title: String,
    app_name: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    is_focused: bool,
}

enum ControlCmd {
    FocusWindow {
        window_id: Option<u32>,
        window_title: Option<String>,
        move_cursor: bool,
    },
    OpenUrl {
        url: String,
        new_window: bool,
    },
    OpenApp {
        app: String,
        new_window: bool,
    },
    Sequence {
        steps: Vec<ControlCmd>,
    },
    Move {
        x: i32,
        y: i32,
    },
    MoveRel {
        dx: i32,
        dy: i32,
    },
    Click {
        x: Option<i32>,
        y: Option<i32>,
        button: Button,
        double: bool,
    },
    Drag {
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
    },
    Scroll {
        x: Option<i32>,
        y: Option<i32>,
        delta_x: i32,
        delta_y: i32,
    },
    TypeText {
        text: String,
    },
    Key {
        label: String,
        key: Key,
    },
    Hotkey {
        labels: Vec<String>,
        keys: Vec<Key>,
    },
    Wait {
        ms: u64,
    },
}

fn scale_coord(val: i32, src_max: i32, dst_max: i32) -> i32 {
    if src_max > 0 && dst_max > 0 && src_max != dst_max {
        ((f64::from(val) * f64::from(dst_max)) / f64::from(src_max)).round() as i32
    } else {
        val
    }
}

fn display_scale_pair(enigo: &Enigo) -> Option<((i32, i32), (i32, i32))> {
    let (lw, lh) = enigo.main_display().ok()?;
    let monitors = ComputerTool::collect_monitors().ok()?;
    let primary = monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())?;
    let pw = i32::try_from(primary.width).ok()?;
    let ph = i32::try_from(primary.height).ok()?;
    Some(((pw, ph), (lw, lh)))
}

fn physical_to_enigo(enigo: &Enigo, x: i32, y: i32) -> (i32, i32) {
    if let Some(((pw, ph), (lw, lh))) = display_scale_pair(enigo) {
        (
            scale_coord(x, pw, lw).clamp(0, (lw - 1).max(0)),
            scale_coord(y, ph, lh).clamp(0, (lh - 1).max(0)),
        )
    } else {
        (x, y)
    }
}

fn enigo_to_physical(enigo: &Enigo, x: i32, y: i32) -> (i32, i32) {
    if let Some(((pw, ph), (lw, lh))) = display_scale_pair(enigo) {
        (scale_coord(x, lw, pw), scale_coord(y, lh, ph))
    } else {
        (x, y)
    }
}

fn has_user_taken_mouse(expected_x: i32, expected_y: i32, actual_x: i32, actual_y: i32) -> bool {
    (actual_x - expected_x)
        .abs()
        .max((actual_y - expected_y).abs())
        > 45
}

fn smooth_move_mouse(enigo: &mut Enigo, target_x: i32, target_y: i32) -> Result<(), ToolError> {
    let map_err = |e: enigo::InputError| ToolError::Io(std::io::Error::other(e.to_string()));
    let (tx, ty) = physical_to_enigo(enigo, target_x, target_y);
    let (sx, sy) = enigo.location().unwrap_or((tx, ty));
    let dx = f64::from(tx - sx);
    let dy = f64::from(ty - sy);
    let dist = dx.hypot(dy);
    if dist < 4.0 {
        return enigo.move_mouse(tx, ty, Coordinate::Abs).map_err(map_err);
    }
    let dur_ms = (dist * 0.08).clamp(35.0, 95.0) as u64;
    let target_dur = Duration::from_millis(dur_ms);
    let start = Instant::now();
    let mut prev_x = sx;
    let mut prev_y = sy;
    let mut moved = false;
    while start.elapsed() < target_dur {
        if moved
            && let Ok((cx, cy)) = enigo.location()
            && has_user_taken_mouse(prev_x, prev_y, cx, cy)
        {
            return Err(ToolError::Io(std::io::Error::other(
                "User moved the mouse; yielded cursor control",
            )));
        }
        let t = (start.elapsed().as_secs_f64() / target_dur.as_secs_f64()).clamp(0.0, 1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        let nx = (f64::from(sx) + dx * ease).round() as i32;
        let ny = (f64::from(sy) + dy * ease).round() as i32;
        if nx != prev_x || ny != prev_y {
            enigo.move_mouse(nx, ny, Coordinate::Abs).map_err(map_err)?;
            prev_x = nx;
            prev_y = ny;
            moved = true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    if prev_x != tx || prev_y != ty {
        enigo.move_mouse(tx, ty, Coordinate::Abs).map_err(map_err)?;
    }
    Ok(())
}

fn normalize_app_alias(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "explorer" | "file explorer" | "explorer.exe" => Some("explorer"),
        "edge" | "msedge" | "msedge.exe" | "microsoft edge" | "browser" => Some("edge"),
        "chrome" | "chrome.exe" | "google chrome" => Some("chrome"),
        "notepad" | "notepad.exe" => Some("notepad"),
        "calc" | "calc.exe" | "calculator" => Some("calc"),
        "terminal" | "wt" | "wt.exe" | "windows terminal" => Some("terminal"),
        "code" | "vscode" | "visual studio code" => Some("code"),
        "paint" | "mspaint" | "mspaint.exe" => Some("paint"),
        _ => None,
    }
}

fn find_edge_executable() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(root) = std::env::var_os(var) {
                let candidate = PathBuf::from(root)
                    .join("Microsoft")
                    .join("Edge")
                    .join("Application")
                    .join("msedge.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn spawn_open_url(url: &str, new_window: bool) -> Result<(), ToolError> {
    #[cfg(windows)]
    {
        if new_window {
            let edge_bin = find_edge_executable().unwrap_or_else(|| PathBuf::from("msedge.exe"));
            if std::process::Command::new(&edge_bin)
                .args(["--new-window", url])
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
        std::process::Command::new("cmd.exe")
            .args(["/c", "start", "", url])
            .spawn()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = new_window;
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(opener)
            .arg(url)
            .spawn()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
}

fn spawn_open_app(app: &str, new_window: bool) -> Result<(), ToolError> {
    #[cfg(windows)]
    {
        let (exe, args): (PathBuf, Vec<&str>) = match app {
            "explorer" => (PathBuf::from("explorer.exe"), Vec::new()),
            "edge" => {
                let bin = find_edge_executable().unwrap_or_else(|| PathBuf::from("msedge.exe"));
                let flags = if new_window {
                    vec!["--new-window"]
                } else {
                    Vec::new()
                };
                (bin, flags)
            }
            "chrome" => (
                PathBuf::from("chrome.exe"),
                if new_window {
                    vec!["--new-window"]
                } else {
                    Vec::new()
                },
            ),
            "notepad" => (PathBuf::from("notepad.exe"), Vec::new()),
            "calc" => (PathBuf::from("calc.exe"), Vec::new()),
            "terminal" => (PathBuf::from("wt.exe"), Vec::new()),
            "code" => (PathBuf::from("code.cmd"), Vec::new()),
            "paint" => (PathBuf::from("mspaint.exe"), Vec::new()),
			other => return spawn_start_app(other),
        };
        if std::process::Command::new(&exe)
            .args(&args)
            .spawn()
            .is_err()
        {
            // Fallback through `cmd /c start "" <exe>` for App Execution Aliases (`wt.exe`, etc.).
            let exe_str = exe.to_string_lossy().into_owned();
            let mut cmd_args = vec!["/c".to_owned(), "start".to_owned(), String::new(), exe_str];
            cmd_args.extend(args.into_iter().map(str::to_owned));
            std::process::Command::new("cmd.exe")
                .args(&cmd_args)
                .spawn()
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = new_window;
		if normalize_app_alias(app).is_none() {
			return Err(ComputerTool::err(format!("unsupported app `{app}` on this platform")));
		}
        std::process::Command::new(app)
            .spawn()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
}

/// Launches an installed Start-menu app (Outlook, Teams, Word...) by display name. The name is
/// matched in Rust against `Get-StartApps`, and only the listed AppID reaches `explorer.exe`.
#[cfg(windows)]
fn spawn_start_app(name: &str) -> Result<(), ToolError> {
	let listing = std::process::Command::new("powershell.exe")
		.args([
			"-NoProfile",
			"-NonInteractive",
			"-Command",
			"[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { $_.Name + \"`t\" + $_.AppID }",
		])
		.output()
		.map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
	if !listing.status.success() {
		return Err(ComputerTool::err(format!(
			"could not list installed apps: {}",
			String::from_utf8_lossy(&listing.stderr).trim()
		)));
	}
	let app_id = pick_start_app(&String::from_utf8_lossy(&listing.stdout), name).ok_or_else(|| {
		ComputerTool::err(format!(
			"no installed app matches `{name}`; open its website with `open_url` instead"
		))
	})?;
	std::process::Command::new("explorer.exe")
		.arg(format!("shell:AppsFolder\\{app_id}"))
		.spawn()
		.map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
	Ok(())
}

/// Picks the AppID for `name` from `Name<TAB>AppID` lines: exact name first, then the shortest
/// name containing it, then the longest name (4+ chars) it contains ("microsoft outlook").
#[cfg_attr(not(windows), allow(dead_code))]
fn pick_start_app(listing: &str, name: &str) -> Option<String> {
	let want = name.trim().to_lowercase();
	let apps: Vec<(String, &str)> = listing
		.lines()
		.filter_map(|l| l.trim_end_matches('\r').split_once('\t'))
		.filter(|(_, id)| !id.trim().is_empty())
		.map(|(n, id)| (n.trim().to_lowercase(), id.trim()))
		.collect();
	let exact = apps.iter().find(|(n, _)| *n == want);
	// Two letters ("a", "it") would launch whatever app happens to contain them.
	let within = || {
		apps.iter()
			.filter(|(n, _)| want.chars().count() >= 3 && n.contains(&want))
			.min_by_key(|(n, _)| n.len())
	};
	let around = || {
		apps.iter()
			.filter(|(n, _)| n.chars().count() >= 4 && want.contains(n.as_str()))
			.max_by_key(|(n, _)| n.len())
	};
	exact
		.or_else(within)
		.or_else(around)
		.map(|(_, id)| (*id).to_owned())
}

fn activate_window_by_ids(hwnd: u32, pid: u32, was_minimized: bool) -> Result<(), ToolError> {
    #[cfg(windows)]
    {
        // Fast path: when not minimized and PID is known, avoid C# Add-Type compilation overhead.
        if !was_minimized && pid > 0 {
            let script = format!("[void](New-Object -ComObject WScript.Shell).AppActivate({pid})");
            if run_focus_helper(&script)? {
                return Ok(());
            }
        }
        // Only validated u32 numeric handles/PIDs enter this Win32 script; never user strings.
        let restore_flag = if was_minimized { 1 } else { 0 };
        let script = format!(
            "Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class WinAct {{ [DllImport(\"user32.dll\")] public static extern bool ShowWindow(IntPtr h, int n); [DllImport(\"user32.dll\")] public static extern bool IsIconic(IntPtr h); [DllImport(\"user32.dll\")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport(\"user32.dll\")] public static extern bool BringWindowToTop(IntPtr h); [DllImport(\"user32.dll\")] public static extern IntPtr GetForegroundWindow(); }}'; $h = [IntPtr]::new({hwnd}); if ({restore_flag} -eq 1 -or [WinAct]::IsIconic($h)) {{ [void][WinAct]::ShowWindow($h, 9) }}; [void][WinAct]::BringWindowToTop($h); $ok = [WinAct]::SetForegroundWindow($h); if ((-not $ok -or [WinAct]::GetForegroundWindow() -ne $h) -and {pid} -gt 0) {{ [void](New-Object -ComObject WScript.Shell).AppActivate({pid}) }}"
        );
        if !run_focus_helper(&script)? {
            return Err(ToolError::Io(std::io::Error::other(
                "window activation script failed or timed out",
            )));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, pid, was_minimized);
        Ok(())
    }
}

/// Runs a focus script in a hidden PowerShell; `false` when it fails or takes longer than
/// `FOCUS_HELPER_TIMEOUT`. It runs under the input lease, so it must never hang: a stuck
/// helper is killed instead of blocking every other agent's input.
#[cfg(windows)]
fn run_focus_helper(script: &str) -> Result<bool, ToolError> {
    const FOCUS_HELPER_TIMEOUT: Duration = Duration::from_secs(5);
    let io = |e: std::io::Error| ToolError::Io(std::io::Error::other(e.to_string()));
    let mut child = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .spawn()
        .map_err(io)?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(io)? {
            return Ok(status.success());
        }
        if started.elapsed() >= FOCUS_HELPER_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl ControlCmd {
    fn contains_secret_surrogate(&self) -> bool {
        match self {
            Self::TypeText { text } => text.contains("{{SECRET:"),
            Self::OpenUrl { url, .. } => url.contains("{{SECRET:"),
            Self::Sequence { steps } => steps.iter().any(Self::contains_secret_surrogate),
            _ => false,
        }
    }

    fn summary(&self) -> String {
        match self {
            Self::FocusWindow {
                window_id,
                window_title,
                ..
            } => match (window_id, window_title) {
                (Some(id), Some(title)) => format!("focus window `{title}` (id={id})"),
                (Some(id), None) => format!("focus window id={id}"),
                (None, Some(title)) => format!("focus window matching `{title}`"),
                (None, None) => "focus window".to_owned(),
            },
            Self::OpenUrl { url, new_window } => {
                if *new_window {
                    format!("open `{url}` in a new window")
                } else {
                    format!("open `{url}`")
                }
            }
            Self::OpenApp { app, new_window } => {
                if *new_window {
                    format!("open `{app}` in a new window")
                } else {
                    format!("open `{app}`")
                }
            }
            Self::Sequence { steps } => {
                let parts: Vec<String> = steps.iter().map(Self::summary).collect();
                format!(
                    "run sequence ({} steps): {}",
                    steps.len(),
                    parts.join(" -> ")
                )
            }
            Self::Move { x, y } => format!("move cursor to ({x}, {y})"),
            Self::MoveRel { dx, dy } => format!("move cursor by ({dx:+}, {dy:+})"),
            Self::Click {
                x,
                y,
                button,
                double,
            } => {
                let kind = if *double {
                    "double-click"
                } else {
                    match button {
                        Button::Left => "click",
                        Button::Right => "right-click",
                        Button::Middle => "middle-click",
                        _ => "click",
                    }
                };
                match (x, y) {
                    (Some(px), Some(py)) => format!("{kind} at ({px}, {py})"),
                    _ => format!("{kind} at current cursor"),
                }
            }
            Self::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
            } => format!("drag from ({from_x}, {from_y}) to ({to_x}, {to_y})"),
            Self::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => match (x, y) {
                (Some(px), Some(py)) => {
                    format!("scroll ({delta_x}, {delta_y}) at ({px}, {py})")
                }
                _ => format!("scroll ({delta_x}, {delta_y})"),
            },
            Self::TypeText { text } => format!("type {} character(s)", text.chars().count()),
            Self::Key { label, .. } => format!("press key `{label}`"),
            Self::Hotkey { labels, .. } => format!("press hotkey `{}`", labels.join("+")),
            Self::Wait { ms } => format!("wait {ms}ms"),
        }
    }

    /// Sends the input under the input lease; returns how long it waited for the lease.
    /// A lone `wait` sends nothing and does not take the lease, but still ends on Stop.
    fn execute(
        self,
        stop: Option<tokio::sync::watch::Receiver<bool>>,
    ) -> Result<Duration, ToolError> {
        if let Self::Wait { ms } = self {
            let fence = Fence {
                stop,
                until: Instant::now() + HOLD_LIMIT,
            };
            fence.sleep(ms)?;
            return Ok(Duration::ZERO);
        }
        with_input_lease(stop, HOLD_LIMIT, QUEUE_LIMIT, |fence| {
            let mut enigo = Enigo::new(&Settings::default())
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            self.execute_with_enigo(&mut enigo, fence)
        })
        .map(|((), waited)| waited)
    }

    fn execute_with_enigo(self, enigo: &mut Enigo, fence: &Fence) -> Result<(), ToolError> {
        let map_err = |e: enigo::InputError| ToolError::Io(std::io::Error::other(e.to_string()));

        match self {
            Self::FocusWindow {
                window_id,
                window_title,
                move_cursor,
            } => {
                let windows = Window::all()
                    .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
                let needle = window_title.map(|t| t.to_ascii_lowercase());
                let win = windows
                    .into_iter()
                    .find(|w| {
                        if let Some(target_id) = window_id
                            && w.id().ok() == Some(target_id)
                        {
                            return true;
                        }
                        if let Some(ref q) = needle {
                            let title = w.title().unwrap_or_default().to_ascii_lowercase();
                            let app = w.app_name().unwrap_or_default().to_ascii_lowercase();
                            return title.contains(q) || app.contains(q);
                        }
                        false
                    })
                    .ok_or_else(|| ComputerTool::err("no matching window found to focus"))?;

                let hwnd = win.id().unwrap_or(0);
                let pid = win.pid().unwrap_or(0);
                let is_min = win.is_minimized().unwrap_or(false);
                let already_focused = win.is_focused().unwrap_or(false) && !is_min;
                let mut wx = win.x().unwrap_or(0);
                let mut wy = win.y().unwrap_or(0);
                let mut ww = win.width().unwrap_or(0);
                let mut wh = win.height().unwrap_or(0);

                if !already_focused {
                    activate_window_by_ids(hwnd, pid, is_min)?;
                    std::thread::sleep(Duration::from_millis(80));
                }

                if move_cursor {
                    if !already_focused
                        && let Ok(refreshed) = Window::all()
                        && let Some(cur) = refreshed.into_iter().find(|w| w.id().ok() == Some(hwnd))
                    {
                        wx = cur.x().unwrap_or(wx);
                        wy = cur.y().unwrap_or(wy);
                        ww = cur.width().unwrap_or(ww);
                        wh = cur.height().unwrap_or(wh);
                    }
                    if ww > 0 && wh > 0 {
                        let cx = wx + (ww as i32) / 2;
                        let cy = wy + (wh as i32) / 2;
                        smooth_move_mouse(enigo, cx, cy)?;
                    }
                }
                ComputerTool::invalidate_desktop_snapshot_cache();
                Ok(())
            }
            Self::OpenUrl { url, new_window } => {
                let res = spawn_open_url(&url, new_window);
                ComputerTool::invalidate_desktop_snapshot_cache();
                res
            }
            Self::OpenApp { app, new_window } => {
                let res = spawn_open_app(&app, new_window);
                ComputerTool::invalidate_desktop_snapshot_cache();
                res
            }
            Self::Sequence { steps } => {
                let total = steps.len();
                for (idx, step) in steps.into_iter().enumerate() {
                    // The model reads how far the sequence got before it was cut.
                    let at_step = |err| match err {
                        ToolError::InputCut(why) if idx == 0 => {
                            ToolError::InputCut(format!("{why}; none of the {total} steps ran"))
                        }
                        ToolError::InputCut(why) => ToolError::InputCut(format!(
                            "{why}; steps 1 to {idx} of {total} ran, step {} did not finish",
                            idx + 1
                        )),
                        other => other,
                    };
                    fence.check().map_err(at_step)?;
                    step.execute_with_enigo(enigo, fence).map_err(at_step)?;
                }
                Ok(())
            }
            Self::Move { x, y } => {
                cursor_overlay::notify_desktop_action("Moving cursor…");
                smooth_move_mouse(enigo, x, y)
            }
            Self::MoveRel { dx, dy } => {
                cursor_overlay::notify_desktop_action("Moving cursor…");
                let (lx, ly) = enigo.location().unwrap_or((0, 0));
                let (px, py) = enigo_to_physical(enigo, lx, ly);
                smooth_move_mouse(enigo, px.saturating_add(dx), py.saturating_add(dy))
            }
            Self::Click {
                x,
                y,
                button,
                double,
            } => {
                let ripple_kind = match (button, double) {
                    (Button::Right, _) => "right-click",
                    (_, true) => "double-click",
                    _ => "click",
                };
                cursor_overlay::notify_desktop_action(if double {
                    "Double-clicking…"
                } else if matches!(button, Button::Right) {
                    "Right-clicking…"
                } else {
                    "Clicking…"
                });
                let (rx, ry) = if let (Some(px), Some(py)) = (x, y) {
                    smooth_move_mouse(enigo, px, py)?;
                    std::thread::sleep(Duration::from_millis(15));
                    (px, py)
                } else {
                    let (lx, ly) = enigo.location().unwrap_or((0, 0));
                    enigo_to_physical(enigo, lx, ly)
                };
                cursor_overlay::notify_desktop_ripple(rx, ry, ripple_kind);
                enigo.button(button, Direction::Click).map_err(map_err)?;
                if double {
                    enigo.button(button, Direction::Click).map_err(map_err)?;
                }
                Ok(())
            }
            Self::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                cursor_overlay::notify_desktop_action("Dragging…");
                smooth_move_mouse(enigo, from_x, from_y)?;
                cursor_overlay::notify_desktop_ripple(from_x, from_y, "drag-start");
                enigo
                    .button(Button::Left, Direction::Press)
                    .map_err(map_err)?;
                std::thread::sleep(Duration::from_millis(15));
                let moved = smooth_move_mouse(enigo, to_x, to_y);
                std::thread::sleep(Duration::from_millis(15));
                // Release even when the move failed: a held button would drag whatever the
                // next command (or the user) touches.
                let released = enigo
                    .button(Button::Left, Direction::Release)
                    .map_err(map_err);
                moved?;
                cursor_overlay::notify_desktop_ripple(to_x, to_y, "drag-end");
                released
            }
            Self::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                cursor_overlay::notify_desktop_action("Scrolling…");
                if let (Some(px), Some(py)) = (x, y) {
                    smooth_move_mouse(enigo, px, py)?;
                }
                if delta_y != 0 {
                    enigo.scroll(delta_y, Axis::Vertical).map_err(map_err)?;
                }
                if delta_x != 0 {
                    enigo.scroll(delta_x, Axis::Horizontal).map_err(map_err)?;
                }
                Ok(())
            }
            Self::TypeText { text } => {
                cursor_overlay::notify_desktop_action("Typing…");
                enigo.text(&text).map_err(map_err)
            }
            Self::Key { key, .. } => {
                cursor_overlay::notify_desktop_action("Pressing key…");
                enigo.key(key, Direction::Click).map_err(map_err)
            }
            Self::Hotkey { keys, .. } => {
                cursor_overlay::notify_desktop_action("Shortcut…");
                if let Some((last, mods)) = keys.split_last() {
                    for &m in mods {
                        enigo.key(m, Direction::Press).map_err(map_err)?;
                    }
                    if !mods.is_empty() {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    let click_res = enigo.key(*last, Direction::Click).map_err(map_err);
                    if !mods.is_empty() {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    for &m in mods.iter().rev() {
                        let _ = enigo.key(m, Direction::Release);
                    }
                    click_res?;
                }
                Ok(())
            }
            // A wait inside a sequence keeps the lease: the next step must find the screen as
            // this one left it (an app that opened, a page that loaded).
            Self::Wait { ms } => fence.sleep(ms),
        }
    }
}

impl Tool for ComputerTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "computer".to_owned(),
            summary: "Native desktop control (`open_url`, `open_app`, `focus_window`, `sequence`, `click`, `double_click`, `right_click`, `move`, `drag`, `scroll`, `type_text`, `key`, `hotkey`, `wait`) with smooth visible cursor motion and companion orb, plus desktop observation (`snapshot`, `screenshot`, `windows`, `screen_info`, `cursor_position`, `annotate`)."
                .to_owned(),
            actions: vec![
                "open_url".to_owned(),
                "open_app".to_owned(),
                "focus_window".to_owned(),
                "sequence".to_owned(),
                "move".to_owned(),
                "click".to_owned(),
                "double_click".to_owned(),
                "right_click".to_owned(),
                "drag".to_owned(),
                "scroll".to_owned(),
                "type_text".to_owned(),
                "key".to_owned(),
                "hotkey".to_owned(),
                "wait".to_owned(),
                "snapshot".to_owned(),
                "screenshot".to_owned(),
                "windows".to_owned(),
                "screen_info".to_owned(),
                "cursor_position".to_owned(),
                "annotate".to_owned(),
				"battery".to_owned(),
            ],
        }
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "computer".to_owned(),
            description: "Native embedded desktop control and screen vision (zero external installation). In Control mode, act directly: prefer `open_url` (with `new_window: true`) to open websites/searches reliably, `open_app` to launch any installed app by its Start-menu name (Outlook, Teams, Word, Excel, explorer, edge, chrome, notepad, calc, terminal, code, paint...), `battery` to read the charge level, `focus_window`, and `sequence` to batch actions without extra screenshots. Set `done: false` only if you still need another turn after observing or acting; otherwise Valence completes right after executing.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "open_url", "open_app", "focus_window", "sequence",
                            "move", "click", "double_click", "right_click", "drag",
                            "scroll", "type_text", "key", "hotkey", "wait",
							"snapshot", "screenshot", "windows", "screen_info", "cursor_position", "annotate", "battery"
                        ]
                    },
                    "url": { "type": "string", "description": "HTTP/HTTPS URL to open for `open_url`" },
					"app": { "type": "string", "description": "App for `open_app`: an installed app's Start-menu name (e.g. Outlook, Teams, Word) or explorer, edge, chrome, notepad, calc, terminal, code, paint" },
                    "new_window": { "type": "boolean", "description": "Open in a fresh window when supported (default true)" },
                    "done": { "type": "boolean", "description": "Set to false only if another turn is required after this control action" },
                    "steps": {
                        "type": "array",
                        "items": { "type": "object" },
                        "description": "Ordered list of 1..=16 control actions for `sequence` (each object takes `action` plus that action's fields)"
                    },
                    "x": { "type": "integer", "description": "Screen X coordinate (optional for click/double_click/right_click to use current cursor)" },
                    "y": { "type": "integer", "description": "Screen Y coordinate (optional for click/double_click/right_click to use current cursor)" },
                    "dx": { "type": "integer", "description": "Relative horizontal cursor offset in pixels for `move` (e.g. -150 left, +150 right)" },
                    "dy": { "type": "integer", "description": "Relative vertical cursor offset in pixels for `move` (e.g. -120 up, +120 down)" },
                    "from_x": { "type": "integer" },
                    "from_y": { "type": "integer" },
                    "to_x": { "type": "integer" },
                    "to_y": { "type": "integer" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "delta_x": { "type": "integer", "description": "Horizontal scroll ticks" },
                    "delta_y": { "type": "integer", "description": "Vertical scroll ticks" },
                    "text": { "type": "string", "description": "Text to type for `type_text`" },
                    "key": { "type": "string", "description": "Key name (enter, tab, esc, backspace, f1..f12, or single char)" },
                    "keys": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Key sequence for `hotkey`, e.g. [\"ctrl\", \"t\"]"
                    },
                    "width": { "type": "integer", "description": "Highlight box width in pixels for `annotate`" },
                    "height": { "type": "integer", "description": "Highlight box height in pixels for `annotate`" },
                    "label": { "type": "string", "description": "Optional callout label for `annotate`" },
                    "monitor_index": { "type": "integer", "description": "Optional display index for screenshot/snapshot" },
                    "window_id": { "type": "integer", "description": "Optional window id for `focus_window` or screenshot" },
                    "window_title": { "type": "string", "description": "Case-insensitive window title or app filter for `focus_window` or screenshot" },
                    "move_cursor": { "type": "boolean", "description": "Smoothly glide cursor to window center on `focus_window` (default true)" },
                    "ms": { "type": "integer", "description": "Wait duration in milliseconds (50..=5000)" }
                },
                "required": ["action"]
            }),
        }
    }

    fn execute<'a>(&'a self, args: Value, sentinel: &'a Sentinel) -> ToolFuture<'a> {
        Box::pin(async move {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| Self::err("missing required string field `action`"))?;
            match action {
                "snapshot" | "screenshot" | "windows" | "screen_info" | "cursor_position"
				| "annotate" | "battery" => {
                    sentinel.authorize_computer_observe()?;
                    self.handle_observe(action, &args).await
                }
                "open_url" | "open_app" | "focus_window" | "sequence" | "move" | "click"
                | "double_click" | "right_click" | "drag" | "scroll" | "type_text" | "key"
                | "hotkey" | "wait" => {
                    sentinel.authorize_computer_control()?;
                    self.handle_control(action, &args).await
                }
                other => Err(Self::err(format!("unsupported action `{other}`"))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use valence_sentinel::CapabilityGrant;

    /// The lease is global: tests that hold or time it run one at a time.
    fn lease_tests_one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn concurrent_senders_never_interleave_their_input() {
        let _serial = lease_tests_one_at_a_time();
        let log = std::sync::Arc::new(Mutex::new(Vec::new()));
        let senders: Vec<_> = (0..4)
            .map(|id| {
                let log = std::sync::Arc::clone(&log);
                std::thread::spawn(move || {
                    with_input_lease(None, HOLD_LIMIT, QUEUE_LIMIT, |_| {
                        log.lock().unwrap().push((id, "start"));
                        std::thread::sleep(Duration::from_millis(15));
                        log.lock().unwrap().push((id, "end"));
                        Ok(())
                    })
                    .unwrap()
                    .1
                })
            })
            .collect();
        let waits: Vec<Duration> = senders.into_iter().map(|s| s.join().unwrap()).collect();

        let log = log.lock().unwrap();
        assert_eq!(log.len(), 8);
        for pair in log.chunks(2) {
            assert_eq!(pair[0].0, pair[1].0, "another sender cut in: {log:?}");
            assert_eq!((pair[0].1, pair[1].1), ("start", "end"));
        }
        // Someone queued behind someone else.
        assert!(waits.iter().any(|w| *w >= Duration::from_millis(10)));
    }

    #[test]
    fn a_lone_wait_does_not_take_the_lease() {
        let _serial = lease_tests_one_at_a_time();
        // Holding the lease here, `execute` would queue until `QUEUE_LIMIT` if `wait` took it.
        let (waited, _) = with_input_lease(None, HOLD_LIMIT, QUEUE_LIMIT, |_| {
            ControlCmd::Wait { ms: 50 }.execute(None)
        })
        .unwrap();
        assert_eq!(waited, Duration::ZERO);
    }

    #[test]
    fn stop_cuts_a_running_wait_and_frees_the_lease() {
        let _serial = lease_tests_one_at_a_time();
        let (stop, seen) = tokio::sync::watch::channel(false);
        let holder = std::thread::spawn(move || {
            with_input_lease(Some(seen), HOLD_LIMIT, QUEUE_LIMIT, |fence| {
                fence.sleep(5_000)
            })
        });
        std::thread::sleep(Duration::from_millis(50));
        stop.send_replace(true);
        let pressed = Instant::now();
        let cut = holder.join().unwrap().unwrap_err();
        assert!(cut.to_string().contains("stopped"), "{cut}");
        assert!(pressed.elapsed() < Duration::from_millis(500));
        // Nobody holds it any more.
        assert!(with_input_lease(None, HOLD_LIMIT, Duration::from_secs(1), |_| Ok(())).is_ok());
    }

    #[test]
    fn a_command_past_its_hold_limit_is_cut() {
        let _serial = lease_tests_one_at_a_time();
        let held = with_input_lease(None, Duration::from_millis(30), QUEUE_LIMIT, |fence| {
            let started = Instant::now();
            Ok((fence.sleep(2_000), started.elapsed()))
        });
        let ((cut, held_for), _) = held.unwrap();
        assert!(cut.unwrap_err().to_string().contains("held the desktop"));
        assert!(held_for < Duration::from_millis(1_000));
    }

    /// `Enigo::new` sends no input on Windows, and a sequence of waits sends none either.
    #[cfg(windows)]
    #[test]
    fn stop_cuts_a_sequence_between_steps_and_says_how_far_it_got() {
        let _serial = lease_tests_one_at_a_time();
        let (stop, seen) = tokio::sync::watch::channel(false);
        let steps = vec![ControlCmd::Wait { ms: 100 }, ControlCmd::Wait { ms: 5_000 }];
        let runner = std::thread::spawn(move || ControlCmd::Sequence { steps }.execute(Some(seen)));
        std::thread::sleep(Duration::from_millis(300));
        stop.send_replace(true);
        let pressed = Instant::now();
        let cut = runner.join().unwrap().unwrap_err().to_string();
        assert!(pressed.elapsed() < Duration::from_millis(500));
        assert!(
            cut.contains("stopped; steps 1 to 1 of 2 ran, step 2"),
            "{cut}"
        );
        assert!(with_input_lease(None, HOLD_LIMIT, Duration::from_secs(1), |_| Ok(())).is_ok());
    }

    #[test]
    fn a_queued_command_leaves_on_stop_or_after_the_queue_limit() {
        let _serial = lease_tests_one_at_a_time();
        let (held_tx, held) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            with_input_lease(None, HOLD_LIMIT, QUEUE_LIMIT, |_| {
                held_tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(400));
                Ok(())
            })
        });
        held.recv().unwrap();

        let (_stop, stopped) = tokio::sync::watch::channel(true);
        let left = with_input_lease(Some(stopped), HOLD_LIMIT, QUEUE_LIMIT, |_| Ok(()));
        assert!(left.unwrap_err().to_string().contains("while waiting"));

        let busy = with_input_lease(None, HOLD_LIMIT, Duration::from_millis(50), |_| Ok(()));
        assert!(busy.unwrap_err().to_string().contains("desktop busy"));
        holder.join().unwrap().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn focus_helper_reports_the_script_result() {
        assert!(run_focus_helper("exit 0").unwrap());
        assert!(!run_focus_helper("exit 3").unwrap());
    }

    #[tokio::test]
    async fn sentinel_denies_computer_by_default_and_downgrades_read_only() {
        let dir = tempdir().unwrap();
        let sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        let tool = ComputerTool::new(dir.path(), true);

        let err = tool
            .execute(json!({ "action": "windows" }), &sentinel)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("capability denied"));

        let mut granted = sentinel.clone();
        granted.grant(CapabilityGrant::ComputerUseControl);
        let ro = granted.read_only();
        assert!(ro.authorize_computer_observe().is_ok());
        assert!(
            tool.execute(json!({ "action": "click", "x": 10, "y": 20 }), &ro)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn dry_run_validates_control_actions_without_executing_os_input() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let tool = ComputerTool::new(dir.path(), true);

        let click = tool
            .execute(
                json!({ "action": "click", "x": 120, "y": 340, "button": "left" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(click.ok);
        assert!(click.content.contains("[DRY-RUN]"));
        assert_eq!(click.receipt.as_ref().unwrap()["dry_run"], true);

        let hotkey = tool
            .execute(
                json!({ "action": "hotkey", "keys": ["ctrl", "s"] }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(hotkey.ok);
        assert!(hotkey.content.contains("ctrl+s"));

        let blocked_secret = tool
            .execute(
                json!({ "action": "type_text", "text": "token={{SECRET:gh_pat}}" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(!blocked_secret.ok);
    }

    #[test]
    fn key_parser_handles_modifiers_arrows_function_keys_and_unicode() {
        assert!(matches!(ComputerTool::parse_key("enter"), Ok(Key::Return)));
        assert!(matches!(ComputerTool::parse_key("ESC"), Ok(Key::Escape)));
        assert!(matches!(ComputerTool::parse_key("ctrl"), Ok(Key::Control)));
        assert!(matches!(ComputerTool::parse_key("win"), Ok(Key::Meta)));
        assert!(matches!(ComputerTool::parse_key("f11"), Ok(Key::F11)));
        #[cfg(target_os = "windows")]
        {
            assert!(matches!(ComputerTool::parse_key("a"), Ok(Key::A)));
            assert!(matches!(ComputerTool::parse_key("n"), Ok(Key::N)));
            assert!(matches!(ComputerTool::parse_key("l"), Ok(Key::L)));
            assert!(matches!(ComputerTool::parse_key("t"), Ok(Key::T)));
            assert!(matches!(ComputerTool::parse_key("0"), Ok(Key::Num0)));
        }
        #[cfg(not(target_os = "windows"))]
        assert!(matches!(
            ComputerTool::parse_key("a"),
            Ok(Key::Unicode('a'))
        ));
        assert!(ComputerTool::parse_key("nonexistent_key").is_err());
    }

    #[tokio::test]
    async fn open_url_and_open_app_validate_in_dry_run() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let tool = ComputerTool::new(dir.path(), true);

        let ok_url = tool
            .execute(
                json!({ "action": "open_url", "url": "https://www.google.com/search?q=rust" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(ok_url.ok);
        assert!(ok_url.content.contains("[DRY-RUN]"));
        assert!(ok_url.content.contains("google.com"));

        let bad_scheme = tool
            .execute(
                json!({ "action": "open_url", "url": "javascript:alert(1)" }),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(bad_scheme.to_string().contains("http"));

        let secret_url = tool
            .execute(
                json!({ "action": "open_url", "url": "https://example.com/?k={{SECRET:tok}}" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(!secret_url.ok);

        let ok_app = tool
            .execute(
                json!({ "action": "open_app", "app": "File Explorer" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(ok_app.ok);
        assert!(ok_app.content.contains("explorer"));

		let other_app = tool
			.execute(json!({ "action": "open_app", "app": "Outlook" }), &sentinel)
			.await
			.unwrap();
		assert!(other_app.ok);

		let bad_app = tool
			.execute(json!({ "action": "open_app", "app": "calc\nnotepad" }), &sentinel)
			.await
			.unwrap_err();
		assert!(bad_app.to_string().contains("unsupported app"));
    }

	#[test]
	fn start_app_lookup_prefers_exact_then_closest_name() {
		let listing = "Outlook (classic)\tMicrosoft.Office.OUTLOOK.EXE.15\r\n\
			Outlook\tMicrosoft.OutlookForWindows_8wekyb3d8bbwe!App\r\n\
			Word\tMicrosoft.Office.WINWORD.EXE.15\r\n\
			WordPad\tWordPadId\r\n\
			Microsoft Teams\tMSTeams_8wekyb3d8bbwe!MSTeams\r\n\
			Broken\t\r\n";
		let pick = |name| pick_start_app(listing, name);
		assert_eq!(pick("outlook").as_deref(), Some("Microsoft.OutlookForWindows_8wekyb3d8bbwe!App"));
		assert_eq!(pick("Word").as_deref(), Some("Microsoft.Office.WINWORD.EXE.15"));
		assert_eq!(pick("teams").as_deref(), Some("MSTeams_8wekyb3d8bbwe!MSTeams"));
		assert_eq!(pick("microsoft outlook").as_deref(), Some("Microsoft.OutlookForWindows_8wekyb3d8bbwe!App"));
		assert_eq!(pick("broken"), None);
		assert_eq!(pick("photoshop"), None);
		assert_eq!(pick("wo"), None);
	}

	// Opens Calculator (packaged app) and Character Map (Win32 app) on the real desktop.
	#[cfg(windows)]
	#[test]
	#[ignore = "launches real windows"]
	fn start_app_launches_packaged_and_win32_apps() {
		spawn_start_app("Calculator").unwrap();
		spawn_start_app("Character Map").unwrap();
		assert!(spawn_start_app("no such app xyz").is_err());
	}

	#[cfg(windows)]
	#[tokio::test]
	#[ignore = "reads the real battery"]
	async fn battery_reads_charge_level() {
		let dir = tempdir().unwrap();
		let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
		sentinel.grant(CapabilityGrant::ComputerUseObserve);
		let out = ComputerTool::new(dir.path(), false)
			.execute(json!({ "action": "battery" }), &sentinel)
			.await
			.unwrap();
		println!("{}", out.content);
		assert!(out.content.contains('%') || out.content.contains("No battery"));
	}

    #[tokio::test]
    async fn sequence_and_focus_window_validate_in_dry_run() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let tool = ComputerTool::new(dir.path(), true);

        let missing_focus = tool
            .execute(json!({ "action": "focus_window" }), &sentinel)
            .await
            .unwrap_err();
        assert!(missing_focus.to_string().contains("window_id"));

        let focus_ok = tool
            .execute(
                json!({ "action": "focus_window", "window_title": "Explorer" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(focus_ok.ok);
        assert!(focus_ok.content.contains("[DRY-RUN]"));
        assert!(focus_ok.content.contains("Explorer"));

        let seq_ok = tool
            .execute(
                json!({
                    "action": "sequence",
                    "steps": [
                        { "action": "focus_window", "window_title": "File Explorer" },
                        { "action": "wait", "ms": 80 },
                        { "action": "hotkey", "keys": ["ctrl", "t"] }
                    ]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(seq_ok.ok);
        assert!(seq_ok.content.contains("run sequence (3 steps)"));
        assert_eq!(seq_ok.receipt.as_ref().unwrap()["dry_run"], true);

        let empty_seq = tool
            .execute(json!({ "action": "sequence", "steps": [] }), &sentinel)
            .await
            .unwrap_err();
        assert!(empty_seq.to_string().contains("non-empty"));

        let long_hold = tool
            .execute(
                json!({
                    "action": "sequence",
                    "steps": [
                        { "action": "wait", "ms": 5000 },
                        { "action": "key", "key": "enter" },
                        { "action": "wait", "ms": 5000 },
                        { "action": "wait", "ms": 50 }
                    ]
                }),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(long_hold.to_string().contains("10000ms"));

        let nested_seq = tool
            .execute(
                json!({
                    "action": "sequence",
                    "steps": [{ "action": "sequence", "steps": [{ "action": "wait", "ms": 50 }] }]
                }),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(nested_seq.to_string().contains("nested"));

        let secret_seq = tool
            .execute(
                json!({
                    "action": "sequence",
                    "steps": [{ "action": "type_text", "text": "{{SECRET:api_key}}" }]
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(!secret_seq.ok);
    }

    #[tokio::test]
    async fn dpi_scaling_and_relative_move_work_cleanly() {
        assert_eq!(scale_coord(960, 1920, 1536), 768);
        assert_eq!(scale_coord(540, 1080, 864), 432);
        assert_eq!(scale_coord(768, 1536, 1920), 960);
        assert_eq!(scale_coord(1920, 1920, 1920), 1920);

        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);
        let tool = ComputerTool::new(dir.path(), true);

        let rel = tool
            .execute(json!({ "action": "move", "dx": 120, "dy": -40 }), &sentinel)
            .await
            .unwrap();
        assert!(rel.ok);
        assert!(rel.content.contains("+120"));
        assert!(rel.content.contains("-40"));

        let empty_move = tool
            .execute(json!({ "action": "move" }), &sentinel)
            .await
            .unwrap_err();
        assert!(empty_move.to_string().contains("relative"));
    }

    #[tokio::test]
    async fn takeover_yield_threshold_and_annotate_action_work() {
        assert!(!has_user_taken_mouse(500, 500, 520, 480));
        assert!(has_user_taken_mouse(500, 500, 560, 500));
        assert!(has_user_taken_mouse(500, 500, 500, 440));

        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseObserve);
        let dry = ComputerTool::new(dir.path(), true);

        let res = dry
            .execute(
                json!({
                    "action": "annotate",
                    "x": 120,
                    "y": 240,
                    "width": 200,
                    "height": 60,
                    "label": "Click here"
                }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(res.ok);
        assert!(res.content.contains("Would highlight (120, 240, 200x60)"));
        assert_eq!(res.receipt.as_ref().unwrap()["action"], "annotate");

        let live = ComputerTool::new(dir.path(), false);
        let res_live = live
            .execute(json!({ "action": "annotate", "x": 10, "y": 20 }), &sentinel)
            .await
            .unwrap();
        assert!(res_live.ok);
        assert!(res_live.content.contains("Highlighted (10, 20, 120x48)"));
    }
}
