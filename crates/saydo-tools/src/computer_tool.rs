use crate::cursor_overlay;
use crate::error::ToolError;
use crate::registry::{Tool, ToolFuture, ToolOutput};
use crate::ui_tree::{
    UiElementSummary, UiScanResult, collect_foreground_ui_elements, format_controls_with_matrix,
};
use chrono::Utc;
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use saydo_gemini::{ToolDescriptor, ToolSchema};
use saydo_sentinel::{DesktopActionContext, Sentinel, is_denied_desktop_window};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};
use uuid::Uuid;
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

/// Who currently holds desktop input control for a given computer key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlHolder {
    /// Agents may send desktop input under the input lease.
    #[default]
    Agent,
    /// A human operator has taken control; agent input actions pause with a clear error.
    User,
}

static CONTROL_HOLDERS: OnceLock<Mutex<std::collections::HashMap<String, ControlHolder>>> =
    OnceLock::new();

fn control_holders() -> &'static Mutex<std::collections::HashMap<String, ControlHolder>> {
    CONTROL_HOLDERS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// Returns the current control holder (`Agent` by default) for `key`.
#[must_use]
pub fn computer_control_holder(key: &str) -> ControlHolder {
    control_holders()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(key)
        .copied()
        .unwrap_or(ControlHolder::Agent)
}

/// Gives desktop control for `key` to the human operator, blocking agent input actions.
pub fn take_computer_control(key: impl Into<String>) {
    control_holders()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key.into(), ControlHolder::User);
}

/// Releases desktop control for `key` back to agents.
pub fn release_computer_control(key: &str) {
    control_holders()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(key);
}

/// Execution backend for `ComputerTool`.
#[derive(Debug, Clone)]
pub enum ComputerBackend {
    /// Native host screen capture (`xcap`) and input (`enigo`).
    Host,
    /// Remote isolated desktop container running `sbx-kit/computer/control.py`.
    Container {
        /// Base URL of the container control server (e.g. `http://127.0.0.1:6081`).
        control_url: String,
        /// Bearer token matching `SAYDO_COMPUTER_CONTROL_TOKEN`.
        token: String,
    },
    /// Container mode is selected, but no URL/token is connected; fails closed without touching the host.
    ContainerUnavailable {
        /// Clear explanation returned to the caller instead of falling back to the host desktop.
        reason: String,
    },
}

/// Maximum response body accepted from a container computer control server (16 MiB).
const MAX_CONTAINER_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const CONTAINER_TIMEOUT_SECS: u64 = 30;

/// Result of dynamically resolving a container endpoint: `None` means use the static backend,
/// `Some(Ok((control_url, token)))` connects live, and `Some(Err(reason))` fails closed.
pub type ContainerResolution = Option<Result<(String, String), String>>;

/// Per-agent lifecycle hook bound strictly to one agent's own isolated computer.
/// Never accepts a target agent/key from the model, so one agent cannot control another's.
pub trait ComputerLifecycle: Send + Sync + std::fmt::Debug {
    /// Starts or reconnects this agent's own isolated computer container.
    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>;
    /// Stops this agent's own isolated computer container.
    fn stop(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>;
    /// Returns the status of this agent's own isolated computer container.
    fn status(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>;
    /// Opens this agent's own Computer card in the user's open chat window.
    fn show(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>;
    /// Resolves this agent's container `(control_url, token)` live on each tool call.
    /// Returns `None` when no dynamic resolver is attached (use the static `backend`).
    fn resolve_container(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = ContainerResolution> + Send + '_>> {
        Box::pin(async { None })
    }
}

/// Native embedded computer-use tool (screen capture via `xcap`, input simulation via `enigo`),
/// or remote isolated container backend (`sbx-kit/computer/`).
#[derive(Debug, Clone)]
pub struct ComputerTool {
    cell_dir: PathBuf,
    dry_run: bool,
    backend: ComputerBackend,
    control_key: String,
    lifecycle: Option<Arc<dyn ComputerLifecycle>>,
}

impl ComputerTool {
    /// Creates a `ComputerTool` saving screenshots inside `<cell_dir>/.saydo/screenshots`.
    #[must_use]
    pub fn new(cell_dir: impl Into<PathBuf>, dry_run: bool) -> Self {
        Self {
            cell_dir: cell_dir.into(),
            dry_run,
            backend: ComputerBackend::Host,
            control_key: "default".to_owned(),
            lifecycle: None,
        }
    }

    /// Attaches a lifecycle hook strictly scoped to this agent's own isolated computer.
    #[must_use]
    pub fn with_lifecycle(mut self, lifecycle: Arc<dyn ComputerLifecycle>) -> Self {
        self.lifecycle = Some(lifecycle);
        self
    }

    /// Routes actions to an isolated container computer running `sbx-kit/computer/control.py`.
    #[must_use]
    pub fn with_container(
        mut self,
        control_url: impl Into<String>,
        token: impl Into<String>,
    ) -> Self {
        self.backend = ComputerBackend::Container {
            control_url: control_url.into().trim_end_matches('/').to_owned(),
            token: token.into(),
        };
        self
    }

    /// Fails closed whenever container mode is selected without an active URL/token.
    #[must_use]
    pub fn with_container_unavailable(mut self, reason: impl Into<String>) -> Self {
        self.backend = ComputerBackend::ContainerUnavailable {
            reason: reason.into(),
        };
        self
    }

    /// Sets the lease key checked for human Take-control state (defaults to `"default"`).
    #[must_use]
    pub fn with_control_key(mut self, key: impl Into<String>) -> Self {
        self.control_key = key.into();
        self
    }

    /// Resolves the live container endpoint when a dynamic lifecycle resolver is attached,
    /// falling back to the static backend configured when this tool was built.
    async fn resolve_container_backend(&self) -> Result<(String, String), ToolError> {
        if let Some(lc) = self.lifecycle.as_ref()
            && let Some(resolved) = lc.resolve_container().await
        {
            return resolved.map_err(Self::err);
        }
        match &self.backend {
            ComputerBackend::Container { control_url, token } => {
                Ok((control_url.clone(), token.clone()))
            }
            ComputerBackend::ContainerUnavailable { reason } => Err(Self::err(reason)),
            ComputerBackend::Host => Err(Self::err("expected container backend")),
        }
    }

    async fn execute_container(
        &self,
        action: &str,
        args: &Value,
        control_url: &str,
        token: &str,
    ) -> Result<ToolOutput, ToolError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(CONTAINER_TIMEOUT_SECS))
            .build()
            .map_err(|e| Self::err(format!("failed to build HTTP client: {e}")))?;
        let url = format!("{}/control", control_url.trim_end_matches('/'));
        let resp = client
            .post(&url)
            .bearer_auth(token)
            .json(args)
            .send()
            .await
            .map_err(|e| Self::err(format!("container computer request failed: {e}")))?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| Self::err(format!("container computer response read failed: {e}")))?;
        if bytes.len() > MAX_CONTAINER_RESPONSE_BYTES {
            return Err(Self::err("container computer response exceeded 16 MiB"));
        }
        let body: Value = serde_json::from_slice(&bytes)
            .map_err(|e| Self::err(format!("container computer returned invalid JSON: {e}")))?;
        if !status.is_success() || body.get("ok").and_then(Value::as_bool) == Some(false) {
            let msg = body
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("request failed");
            return Err(Self::err(format!(
                "container computer error ({status}): {msg}"
            )));
        }
        if let Some(b64) = body.get("image_base64").and_then(Value::as_str) {
            let png = decode_base64(b64)
                .map_err(|e| Self::err(format!("invalid screenshot base64: {e}")))?;
            let dir = self.cell_dir.join(".saydo").join("screenshots");
            fs::create_dir_all(&dir)?;
            let file_name = format!(
                "shot-{}-{}.png",
                Utc::now().format("%H%M%S"),
                Uuid::new_v4()
            );
            let abs_path = dir.join(&file_name);
            fs::write(&abs_path, &png)?;
            let w = body.get("width").and_then(Value::as_u64).unwrap_or(1280) as u32;
            let h = body.get("height").and_then(Value::as_u64).unwrap_or(800) as u32;
            let captured = CapturedImage {
                file_name,
                abs_path,
                width: w,
                height: h,
                phys_width: w,
                phys_height: h,
                label: "Container desktop".to_owned(),
                mime_type: "image/png",
                redacted_windows: 0,
            };
            let summary = captured.summary_line("Captured");
            return Ok(captured.into_tool_output(summary));
        }
        let text = serde_json::to_string(&body).unwrap_or_else(|_| "{}".to_owned());
        Ok(ToolOutput::ok(format!(
            "Container action `{action}` completed: {text}"
        )))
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
        self.cell_dir.join(".saydo").join("screenshots")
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

    /// Captures a fast native-resolution JPEG of the primary display speculatively for Turn 1
    /// vision fallback (1:1 with physical click coordinates, redacting built-in sensitive windows).
    pub fn capture_speculative_screenshot(&self) -> Result<CapturedImage, ToolError> {
        self.capture_image_file(None, None, None, Some("jpeg"), None)
    }

    /// Tree-first fast desktop snapshot: queries the warm UI Automation helper (~15-30ms) and
    /// returns a compact 2D spatial matrix + element index when at least `min_elements`
    /// interactive controls are visible in a non-denied foreground window.
    ///
    /// Returns `None` on denied windows, non-Windows platforms, or sparse/canvas apps so the
    /// caller can fall back to a JPEG screenshot.
    #[must_use]
    pub fn quick_desktop_controls_map(min_elements: usize) -> Option<String> {
        let scan = scan_foreground_controls().ok()?;
        if scan.elements.len() < min_elements {
            return None;
        }
        Some(format_controls_with_matrix(&scan))
    }

    fn cursor_coords() -> Result<(i32, i32), ToolError> {
        let enigo = Enigo::new(&Settings::default())
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        let (lx, ly) = enigo
            .location()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        Ok(enigo_to_physical(&enigo, lx, ly))
    }

    fn capture_image_file(
        &self,
        monitor_index: Option<usize>,
        window_id: Option<u32>,
        window_title: Option<&str>,
        format: Option<&str>,
        max_edge: Option<u32>,
    ) -> Result<CapturedImage, ToolError> {
        let (mut img, label, origin_x, origin_y) = if window_id.is_some() || window_title.is_some()
        {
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
            let title = win.title().unwrap_or_default();
            let app = win.app_name().unwrap_or_default();
            if is_denied_desktop_window(&app, &title) {
                return Err(ToolError::Sentinel(
                    saydo_sentinel::SentinelError::CapabilityDenied {
                        action: "computer.screenshot".to_owned(),
                        reason: format!(
                            "screenshot of sensitive window `{title}` (`{app}`) is blocked by Sentinel"
                        ),
                    },
                ));
            }
            let label = format!("window `{title}`");
            let ox = win.x().unwrap_or(0);
            let oy = win.y().unwrap_or(0);
            let captured = win
                .capture_image()
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            (captured, label, ox, oy)
        } else {
            let selected = select_monitor(monitor_index)?;
            let label = format!(
                "display `{}`",
                selected.name().unwrap_or_else(|_| "primary".to_owned())
            );
            let ox = selected.x().unwrap_or(0);
            let oy = selected.y().unwrap_or(0);
            let captured = selected
                .capture_image()
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
            (captured, label, ox, oy)
        };

        // Redact any visible denied-app windows (even behind the foreground window).
        let redacted_windows = mask_denied_windows_on_rgba(&mut img, origin_x, origin_y);
        let phys_width = img.width();
        let phys_height = img.height();

        // Optional downscale for lower vision latency and token cost.
        if let Some(limit) = max_edge.filter(|&e| e >= 128) {
            let longest = img.width().max(img.height());
            if longest > limit {
                let scale = f64::from(limit) / f64::from(longest);
                let nw = ((f64::from(img.width()) * scale).round() as u32).max(1);
                let nh = ((f64::from(img.height()) * scale).round() as u32).max(1);
                img = xcap::image::imageops::resize(
                    &img,
                    nw,
                    nh,
                    xcap::image::imageops::FilterType::Triangle,
                );
            }
        }

        let use_jpeg = matches!(
            format
                .map(str::trim)
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("jpeg" | "jpg")
        );
        let (ext, mime_type) = if use_jpeg {
            ("jpg", "image/jpeg")
        } else {
            ("png", "image/png")
        };

        let width = img.width();
        let height = img.height();
        let dir = self.screenshots_dir();
        fs::create_dir_all(&dir)?;
        let ts = Utc::now().format("%Y%m%d-%H%M%S");
        let short = &Uuid::new_v4().simple().to_string()[..8];
        let file_name = format!("shot-{ts}-{short}.{ext}");
        let path = dir.join(&file_name);
        if use_jpeg {
            let rgb = xcap::image::DynamicImage::ImageRgba8(img).to_rgb8();
            rgb.save(&path)
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        } else {
            img.save(&path)
                .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
        }
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let abs_path = strip_verbatim_prefix(canonical);
        Ok(CapturedImage {
            file_name,
            abs_path,
            width,
            height,
            phys_width,
            phys_height,
            label,
            mime_type,
            redacted_windows,
        })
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
        let stop = INPUT_STOP.try_with(Clone::clone).ok();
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
        let format_opt = args
            .get("format")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let max_edge = args
            .get("max_edge")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let quiet_ms = args
            .get("quiet_ms")
            .and_then(Value::as_u64)
            .unwrap_or(120)
            .clamp(40, 2_000);
        let ceiling_ms = args
            .get("ceiling_ms")
            .or_else(|| args.get("ms"))
            .and_then(Value::as_u64)
            .unwrap_or(1_500)
            .clamp(150, 10_000);
        let tiny_pixels = args
            .get("tiny_pixels")
            .and_then(Value::as_u64)
            .unwrap_or(600);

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
                let mut redacted = 0usize;
                let visible: Vec<&WindowSummary> = windows
                    .iter()
                    .filter(|w| {
                        if is_denied_desktop_window(&w.app_name, &w.title) {
                            redacted += 1;
                            false
                        } else {
                            true
                        }
                    })
                    .collect();
                let mut lines = vec![format!(
                    "Visible windows ({}{}):",
                    visible.len(),
                    if redacted > 0 {
                        format!(", {redacted} sensitive hidden")
                    } else {
                        String::new()
                    }
                )];
                for w in visible.iter().take(40) {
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
            "controls" => {
                let scan = scan_foreground_controls()?;
                let count = scan.elements.len();
                Ok(ToolOutput::ok(format_controls_with_matrix(&scan)).with_receipt(json!({
                    "kind": "controls",
                    "count": count,
                    "window_rect": [scan.win_x, scan.win_y, scan.win_w, scan.win_h],
                })))
            }
            "wait_settle" => {
                let settled = wait_for_screen_settle(
                    monitor_index,
                    quiet_ms,
                    ceiling_ms,
                    tiny_pixels,
                    stop,
                )?;
                Ok(ToolOutput::ok(format!(
                    "Screen settled in {} ms (changes={}, hit_ceiling={}, stopped={})",
                    settled.waited_ms, settled.changes, settled.hit_ceiling, settled.stopped
                ))
                .with_receipt(json!({
                    "kind": "wait_settle",
                    "waited_ms": settled.waited_ms,
                    "changes": settled.changes,
                    "hit_ceiling": settled.hit_ceiling,
                    "stopped": settled.stopped,
                })))
            }
            "screenshot" => {
                cursor_overlay::notify_desktop_action("Looking at screen…");
                let cap = this.capture_image_file(
                    monitor_index,
                    window_id,
                    window_title.as_deref(),
                    format_opt.as_deref(),
                    max_edge,
                )?;
                let body = cap.summary_line("Captured");
                Ok(cap.into_tool_output(body))
            }
            "snapshot" => {
                cursor_overlay::notify_desktop_action("Looking at screen…");
                let monitors = Self::collect_monitors()?;
                let windows = Self::collect_windows()?;
                let cursor = Self::cursor_coords().ok();
                let cap = this.capture_image_file(
                    monitor_index,
                    window_id,
                    window_title.as_deref(),
                    format_opt.as_deref(),
                    max_edge,
                )?;
                let mut lines = vec![cap.summary_line("Snapshot captured")];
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
                let visible_windows: Vec<&WindowSummary> = windows
                    .iter()
                    .filter(|w| !is_denied_desktop_window(&w.app_name, &w.title))
                    .collect();
                lines.push(format!("Visible windows ({}):", visible_windows.len()));
                for w in visible_windows.iter().take(25) {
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
                Ok(cap.into_tool_output(lines.join("\n")))
            }
            other => Err(Self::err(format!("unsupported observe action `{other}`"))),
        })
        .await
        .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?
    }

    async fn handle_control(
        &self,
        action: &str,
        args: &Value,
        sentinel: &Sentinel,
    ) -> Result<ToolOutput, ToolError> {
        let dry_run = self.dry_run;
        let (cmd, target_label) = if action == "click_element" || action == "type_element" {
            let elem_id = args
                .get("element_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Self::err(format!("`{action}` requires non-empty `element_id`")))?;
            let live_fg = Self::collect_windows()
                .ok()
                .and_then(|ws| ws.into_iter().find(|w| w.is_focused));
            let found = {
                let guard = last_ui_elements()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let (Some(cached_id), Some(fg)) = (guard.window_id, live_fg.as_ref())
                    && fg.id != cached_id
                {
                    return Err(Self::err(format!(
                        "foreground window changed from `{}` to `{}` since `controls` ran; call `controls` again before `{action}`",
                        guard.window_title, fg.title
                    )));
                }
                guard
                    .elements
                    .iter()
                    .find(|e| e.id.eq_ignore_ascii_case(elem_id))
                    .cloned()
            }
            .ok_or_else(|| {
                Self::err(format!(
                    "unknown element_id `{elem_id}`; call `controls` first to refresh UI elements"
                ))
            })?;
            let label = if found.is_password {
                format!("password {}", found.name)
            } else {
                found.name.clone()
            };
            if action == "type_element" {
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Self::err("`type_element` requires non-empty `text`"))?
                    .to_owned();
                (
                    ControlCmd::Sequence {
                        steps: vec![
                            ControlCmd::Click {
                                x: Some(found.cx),
                                y: Some(found.cy),
                                button: Button::Left,
                                double: false,
                            },
                            ControlCmd::TypeText { text },
                        ],
                    },
                    Some(label),
                )
            } else {
                let button = Self::parse_button(args.get("button").and_then(Value::as_str))?;
                let double = args.get("double").and_then(Value::as_bool).unwrap_or(false);
                (
                    ControlCmd::Click {
                        x: Some(found.cx),
                        y: Some(found.cy),
                        button,
                        double,
                    },
                    Some(label),
                )
            }
        } else {
            (Self::parse_control_cmd(action, args, true)?, None)
        };
        if cmd.contains_secret_surrogate() {
            return Ok(ToolOutput::err(
                "refused to type unresolved `{{SECRET:...}}` surrogate into UI",
            ));
        }

        // Enforce deterministic Sentinel desktop policy (sensitive-app deny list, single-app
        // scope confinement, and Send/Delete/Pay/Run/Secret Allow-once holds).
        if !dry_run {
            let windows = Self::collect_windows().unwrap_or_default();
            authorize_control_cmd(&cmd, &windows, target_label.as_deref(), sentinel)?;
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
                let app =
                    normalize_app_alias(app_raw).map_or_else(|| app_raw.to_owned(), str::to_owned);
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
                    let norm = args
                        .get("normalized")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let (x, y) =
                        resolve_xy_pair(Self::req_i32(args, "x")?, Self::req_i32(args, "y")?, norm);
                    Ok(ControlCmd::Move { x, y })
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
                let norm = args
                    .get("normalized")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let raw_x = args.get("x").and_then(Value::as_i64);
                let raw_y = args.get("y").and_then(Value::as_i64);
                let (x, y) = match (raw_x, raw_y) {
                    (Some(xv), Some(yv)) => {
                        let rx = i32::try_from(xv)
                            .map_err(|_| Self::err("field `x` is out of i32 range"))?;
                        let ry = i32::try_from(yv)
                            .map_err(|_| Self::err("field `y` is out of i32 range"))?;
                        let (px, py) = resolve_xy_pair(rx, ry, norm);
                        (Some(px), Some(py))
                    }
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
            "drag" => {
                let norm = args
                    .get("normalized")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let (from_x, from_y) = resolve_xy_pair(
                    Self::req_i32(args, "from_x")?,
                    Self::req_i32(args, "from_y")?,
                    norm,
                );
                let (to_x, to_y) = resolve_xy_pair(
                    Self::req_i32(args, "to_x")?,
                    Self::req_i32(args, "to_y")?,
                    norm,
                );
                Ok(ControlCmd::Drag {
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                })
            }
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

#[derive(Clone)]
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

fn scale_normalized_xy(x: i32, y: i32, screen_w: i32, screen_h: i32) -> (i32, i32) {
    let max_x = screen_w.saturating_sub(1).max(0);
    let max_y = screen_h.saturating_sub(1).max(0);
    let px = (((f64::from(x.clamp(0, 1000)) * f64::from(screen_w.max(1))) / 1000.0).round() as i32)
        .clamp(0, max_x);
    let py = (((f64::from(y.clamp(0, 1000)) * f64::from(screen_h.max(1))) / 1000.0).round() as i32)
        .clamp(0, max_y);
    (px, py)
}

fn resolve_xy_pair(x: i32, y: i32, normalized: bool) -> (i32, i32) {
    if !normalized {
        return (x, y);
    }
    let (sw, sh) = select_monitor(None)
        .ok()
        .map(|m| {
            (
                m.width().unwrap_or(1920) as i32,
                m.height().unwrap_or(1080) as i32,
            )
        })
        .unwrap_or((1920, 1080));
    scale_normalized_xy(x, y, sw, sh)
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
            return Err(ComputerTool::err(format!(
                "unsupported app `{app}` on this platform"
            )));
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
    let app_id =
        pick_start_app(&String::from_utf8_lossy(&listing.stdout), name).ok_or_else(|| {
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
                "click_element".to_owned(),
                "type_element".to_owned(),
                "double_click".to_owned(),
                "right_click".to_owned(),
                "drag".to_owned(),
                "scroll".to_owned(),
                "type_text".to_owned(),
                "key".to_owned(),
                "hotkey".to_owned(),
                "wait".to_owned(),
                "wait_settle".to_owned(),
                "snapshot".to_owned(),
                "screenshot".to_owned(),
                "controls".to_owned(),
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
            description: "Native embedded desktop control and tree-first UI mapping (zero external installation). Prefer `controls` (spatial layout matrix + numbered element IDs, no screenshot needed) paired with `click_element` / `type_element`. When clicking/dragging from a `screenshot` (`format: \"jpeg\"`), either pass `normalized: true` with 0..1000 coordinates (500,500 = screen center) OR exact physical screen pixels (never pass 0..1000 coords without `normalized: true`). If an app is already open in `windows`, use `focus_window` instead of `open_app` so you do not open a duplicate window. Set `done: false` only if another turn is required after acting.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "start_computer", "stop_computer", "computer_status", "show_computer",
                            "open_url", "open_app", "focus_window", "sequence",
                            "move", "click", "click_element", "type_element", "double_click", "right_click", "drag",
                            "scroll", "type_text", "key", "hotkey", "wait", "wait_settle",
                            "snapshot", "screenshot", "controls", "windows", "screen_info", "cursor_position", "annotate", "battery"
                        ]
                    },
                    "element_id": { "type": "string", "description": "Element ID from `controls` (e.g. `e12`) for `click_element`" },
                    "double": { "type": "boolean", "description": "Double-click when using `click_element`" },
                    "format": { "type": "string", "enum": ["png", "jpeg"], "description": "Image format for `screenshot`/`snapshot` (default png; jpeg reduces payload size)" },
                    "max_edge": { "type": "integer", "description": "Optional max long-edge pixels for `screenshot`/`snapshot` downscaling (e.g. 1280)" },
                    "quiet_ms": { "type": "integer", "description": "Quiet duration in ms for `wait_settle` (default 120)" },
                    "ceiling_ms": { "type": "integer", "description": "Maximum wait duration in ms for `wait_settle` (default 1500)" },
                    "tiny_pixels": { "type": "integer", "description": "Changed-pixel threshold ignored as caret flicker in `wait_settle` (default 600)" },
                    "url": { "type": "string", "description": "HTTP/HTTPS URL to open for `open_url`" },
					"app": { "type": "string", "description": "App for `open_app`: an installed app's Start-menu name (e.g. Outlook, Teams, Word) or explorer, edge, chrome, notepad, calc, terminal, code, paint" },
                    "new_window": { "type": "boolean", "description": "Open in a fresh window when supported (default true)" },
                    "done": { "type": "boolean", "description": "Set to false only if another turn is required after this control action" },
                    "steps": {
                        "type": "array",
                        "items": { "type": "object" },
                        "description": "Ordered list of 1..=16 control actions for `sequence` (each object takes `action` plus that action's fields)"
                    },
                    "x": { "type": "integer", "description": "Screen X coordinate (physical pixels, or 0..1000 when `normalized: true`)" },
                    "y": { "type": "integer", "description": "Screen Y coordinate (physical pixels, or 0..1000 when `normalized: true`)" },
                    "normalized": { "type": "boolean", "description": "Set true when passing 0..1000 normalized screen coordinates for click/move/drag (500,500 = screen center)" },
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
                "computer_status" => {
                    sentinel.authorize_computer_observe()?;
                    let Some(lc) = self.lifecycle.as_ref() else {
                        return Ok(ToolOutput::ok(match &self.backend {
                            ComputerBackend::Host => {
                                "Backend: host desktop (no isolated container attached).".to_owned()
                            }
                            ComputerBackend::Container { control_url, .. } => {
                                format!("Backend: isolated container connected at {control_url}.")
                            }
                            ComputerBackend::ContainerUnavailable { reason } => reason.clone(),
                        }));
                    };
                    return Ok(ToolOutput::ok(lc.status().await?));
                }
                "show_computer" => {
                    sentinel.authorize_computer_observe()?;
                    let Some(lc) = self.lifecycle.as_ref() else {
                        return Err(Self::err(
                            "No isolated computer lifecycle is attached for this agent.",
                        ));
                    };
                    return Ok(ToolOutput::ok(lc.show().await?));
                }
                "start_computer" => {
                    sentinel.authorize_computer_control()?;
                    let Some(lc) = self.lifecycle.as_ref() else {
                        return Err(Self::err(
                            "No isolated computer lifecycle is attached for this agent.",
                        ));
                    };
                    return Ok(ToolOutput::ok(lc.start().await?));
                }
                "stop_computer" => {
                    sentinel.authorize_computer_control()?;
                    let Some(lc) = self.lifecycle.as_ref() else {
                        return Err(Self::err(
                            "No isolated computer lifecycle is attached for this agent.",
                        ));
                    };
                    return Ok(ToolOutput::ok(lc.stop().await?));
                }
                "snapshot" | "screenshot" | "controls" | "wait_settle" | "windows"
                | "screen_info" | "cursor_position" | "annotate" | "battery" => {
                    sentinel.authorize_computer_observe()?;
                    match &self.backend {
                        ComputerBackend::Host => self.handle_observe(action, &args).await,
                        ComputerBackend::Container { .. }
                        | ComputerBackend::ContainerUnavailable { .. } => {
                            let (control_url, token) = self.resolve_container_backend().await?;
                            self.execute_container(action, &args, &control_url, &token)
                                .await
                        }
                    }
                }
                "open_url" | "open_app" | "focus_window" | "sequence" | "move" | "click"
                | "click_element" | "type_element" | "double_click" | "right_click" | "drag"
                | "scroll" | "type_text" | "key" | "hotkey" | "wait" => {
                    sentinel.authorize_computer_control()?;
                    if computer_control_holder(&self.control_key) == ControlHolder::User {
                        return Err(ToolError::InputCut(
                            "A user has control of this computer. Release control in Settings → Desktop before acting.".to_owned(),
                        ));
                    }
                    match &self.backend {
                        ComputerBackend::Host => self.handle_control(action, &args, sentinel).await,
                        ComputerBackend::Container { .. }
                        | ComputerBackend::ContainerUnavailable { .. } => {
                            let (control_url, token) = self.resolve_container_backend().await?;
                            if self.dry_run {
                                return Ok(ToolOutput::ok(format!(
                                    "Dry run: would send `{action}` to container computer."
                                )));
                            }
                            self.execute_container(action, &args, &control_url, &token)
                                .await
                        }
                    }
                }
                other => Err(Self::err(format!("unsupported action `{other}`"))),
            }
        })
    }
}

/// Metadata for a saved desktop screenshot or snapshot image.
#[derive(Debug, Clone)]
pub struct CapturedImage {
    /// File name under `.saydo/screenshots/`.
    pub file_name: String,
    /// Absolute canonical path on disk.
    pub abs_path: PathBuf,
    /// Saved image width in pixels.
    pub width: u32,
    /// Saved image height in pixels.
    pub height: u32,
    /// Original physical screen/window width before any `max_edge` downscale.
    pub phys_width: u32,
    /// Original physical screen/window height before any `max_edge` downscale.
    pub phys_height: u32,
    /// Human-readable display or window label.
    pub label: String,
    /// MIME type (`"image/png"` or `"image/jpeg"`).
    pub mime_type: &'static str,
    /// Number of sensitive windows masked out before saving.
    pub redacted_windows: usize,
}

impl CapturedImage {
    fn summary_line(&self, verb: &str) -> String {
        let mut s = format!(
            "{verb} {} ({}x{}) -> .saydo/screenshots/{}\nScreenshot file: {}\nCoordinates: physical pixels are 0..{} x 0..{} (center {},{}), or pass `\"normalized\": true` with 0..1000 coordinates.",
            self.label,
            self.width,
            self.height,
            self.file_name,
            self.abs_path.display(),
            self.phys_width,
            self.phys_height,
            self.phys_width / 2,
            self.phys_height / 2,
        );
        if self.width != self.phys_width || self.height != self.phys_height {
            let sx = f64::from(self.phys_width) / f64::from(self.width.max(1));
            let sy = f64::from(self.phys_height) / f64::from(self.height.max(1));
            s.push_str(&format!(
                "\nCoordinate scale: original capture is {}x{} (multiply image x by {sx:.3}, y by {sy:.3}, or pass `\"normalized\": true` with 0..1000).",
                self.phys_width, self.phys_height
            ));
        }
        if self.redacted_windows > 0 {
            s.push_str(&format!(
                "\nRedacted {} sensitive window(s) before saving.",
                self.redacted_windows
            ));
        }
        s
    }

    fn into_tool_output(self, body: String) -> ToolOutput {
        ToolOutput::ok(body)
            .with_image(self.abs_path, self.mime_type)
            .with_receipt(json!({
                "kind": "screenshot",
                "file": self.file_name,
                "width": self.width,
                "height": self.height,
                "label": self.label,
                "mime_type": self.mime_type,
                "redacted_windows": self.redacted_windows,
            }))
    }
}

fn select_monitor(monitor_index: Option<usize>) -> Result<Monitor, ToolError> {
    let monitors =
        Monitor::all().map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?;
    if let Some(idx) = monitor_index {
        monitors
            .into_iter()
            .nth(idx)
            .ok_or_else(|| ComputerTool::err(format!("monitor_index {idx} out of bounds")))
    } else {
        let mut iter = monitors.into_iter();
        let first = iter
            .next()
            .ok_or_else(|| ToolError::Io(std::io::Error::other("no display monitors found")))?;
        if first.is_primary().unwrap_or(false) {
            Ok(first)
        } else {
            Ok(iter
                .find(|m| m.is_primary().unwrap_or(false))
                .unwrap_or(first))
        }
    }
}

#[derive(Debug, Clone, Default)]
struct UiElementCache {
    window_id: Option<u32>,
    window_title: String,
    elements: Vec<UiElementSummary>,
}

static LAST_UI_ELEMENTS: OnceLock<Mutex<UiElementCache>> = OnceLock::new();

fn last_ui_elements() -> &'static Mutex<UiElementCache> {
    LAST_UI_ELEMENTS.get_or_init(|| Mutex::new(UiElementCache::default()))
}

/// Paints a solid dark slate rectangle (`#0C0F16`) over `(rx, ry, rw, rh)` in image-local pixels.
fn mask_rect_on_rgba(img: &mut xcap::image::RgbaImage, rx: i32, ry: i32, rw: i32, rh: i32) -> bool {
    if rw <= 0 || rh <= 0 {
        return false;
    }
    let fw = img.width() as i32;
    let fh = img.height() as i32;
    let x0 = rx.clamp(0, fw);
    let y0 = ry.clamp(0, fh);
    let x1 = rx.saturating_add(rw).clamp(0, fw);
    let y1 = ry.saturating_add(rh).clamp(0, fh);
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let mask_px = xcap::image::Rgba([12, 15, 22, 255]);
    for y in (y0 as u32)..(y1 as u32) {
        for x in (x0 as u32)..(x1 as u32) {
            img.put_pixel(x, y, mask_px);
        }
    }
    true
}

/// Redacts every visible non-minimized sensitive window from `img` before it is saved or sent.
fn mask_denied_windows_on_rgba(
    img: &mut xcap::image::RgbaImage,
    origin_x: i32,
    origin_y: i32,
) -> usize {
    let Ok(windows) = ComputerTool::collect_windows() else {
        return 0;
    };
    let mut redacted = 0usize;
    for w in &windows {
        if is_denied_desktop_window(&w.app_name, &w.title)
            && mask_rect_on_rgba(
                img,
                w.x.saturating_sub(origin_x),
                w.y.saturating_sub(origin_y),
                w.width as i32,
                w.height as i32,
            )
        {
            redacted += 1;
        }
    }
    redacted
}

/// Scans the foreground window's UI controls, refusing sensitive windows and updating the
/// cached element table (bound to the foreground window's id/title) for subsequent
/// `click_element` / `type_element` calls.
fn scan_foreground_controls() -> Result<UiScanResult, ToolError> {
    let windows = ComputerTool::collect_windows().unwrap_or_default();
    let fg = windows.iter().find(|w| w.is_focused);
    if let Some(fg) = fg
        && is_denied_desktop_window(&fg.app_name, &fg.title)
    {
        return Err(ToolError::Sentinel(
            saydo_sentinel::SentinelError::CapabilityDenied {
                action: "computer.controls".to_owned(),
                reason: format!(
                    "reading UI controls of sensitive window `{}` (`{}`) is blocked by Sentinel",
                    fg.title, fg.app_name
                ),
            },
        ));
    }
    let scan = collect_foreground_ui_elements()?;
    if let Ok(mut guard) = last_ui_elements().lock() {
        *guard = UiElementCache {
            window_id: fg.map(|w| w.id),
            window_title: fg.map(|w| w.title.clone()).unwrap_or_default(),
            elements: scan.elements.clone(),
        };
    }
    Ok(scan)
}

fn find_target_window<'a>(
    windows: &'a [WindowSummary],
    window_id: Option<u32>,
    window_title: Option<&str>,
    point: Option<(i32, i32)>,
) -> Option<&'a WindowSummary> {
    if let Some(id) = window_id
        && let Some(w) = windows.iter().find(|w| w.id == id)
    {
        return Some(w);
    }
    if let Some(title) = window_title {
        let needle = title.trim().to_ascii_lowercase();
        if !needle.is_empty()
            && let Some(w) = windows.iter().find(|w| {
                w.title.to_ascii_lowercase().contains(&needle)
                    || w.app_name.to_ascii_lowercase().contains(&needle)
            })
        {
            return Some(w);
        }
    }
    if let Some((px, py)) = point {
        // Prefer the topmost/focused window containing `(px, py)`.
        if let Some(w) = windows.iter().find(|w| {
            w.is_focused
                && px >= w.x
                && px <= w.x.saturating_add(w.width as i32)
                && py >= w.y
                && py <= w.y.saturating_add(w.height as i32)
        }) {
            return Some(w);
        }
        if let Some(w) = windows.iter().find(|w| {
            px >= w.x
                && px <= w.x.saturating_add(w.width as i32)
                && py >= w.y
                && py <= w.y.saturating_add(w.height as i32)
        }) {
            return Some(w);
        }
    }
    windows.iter().find(|w| w.is_focused)
}

fn authorize_control_cmd(
    cmd: &ControlCmd,
    windows: &[WindowSummary],
    target_label: Option<&str>,
    sentinel: &Sentinel,
) -> Result<(), ToolError> {
    let mut active_win = windows.iter().find(|w| w.is_focused).cloned();
    authorize_control_cmd_with_focus(cmd, windows, &mut active_win, target_label, sentinel)
}

fn authorize_control_cmd_with_focus(
    cmd: &ControlCmd,
    windows: &[WindowSummary],
    active_win: &mut Option<WindowSummary>,
    target_label: Option<&str>,
    sentinel: &Sentinel,
) -> Result<(), ToolError> {
    if let ControlCmd::Sequence { steps } = cmd {
        for step in steps {
            authorize_control_cmd_with_focus(step, windows, active_win, target_label, sentinel)?;
        }
        return Ok(());
    }

    let (action, target_win, keys, text) = match cmd {
        ControlCmd::FocusWindow {
            window_id,
            window_title,
            ..
        } => {
            let resolved =
                find_target_window(windows, *window_id, window_title.as_deref(), None).cloned();
            if let Some(ref w) = resolved {
                *active_win = Some(w.clone());
            } else if let Some(title) = window_title {
                *active_win = Some(WindowSummary {
                    id: window_id.unwrap_or(0),
                    title: title.clone(),
                    app_name: title.clone(),
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    is_focused: true,
                });
            }
            (
                "focus_window",
                resolved.or_else(|| active_win.clone()),
                Vec::new(),
                window_title.clone(),
            )
        }
        ControlCmd::OpenApp { app, .. } => {
            let launched = WindowSummary {
                id: 0,
                title: app.clone(),
                app_name: app.clone(),
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                is_focused: true,
            };
            *active_win = Some(launched);
            (
                "open_app",
                active_win.clone(),
                Vec::new(),
                Some(app.clone()),
            )
        }
        ControlCmd::OpenUrl { url, .. } => (
            "open_url",
            active_win.clone(),
            Vec::new(),
            Some(url.clone()),
        ),
        ControlCmd::Click { x, y, .. } => {
            let resolved = if x.is_some() && y.is_some() {
                find_target_window(windows, None, None, x.zip(*y)).cloned()
            } else {
                active_win.clone()
            };
            if let Some(ref w) = resolved {
                *active_win = Some(w.clone());
            }
            ("click", resolved, Vec::new(), None)
        }
        ControlCmd::Drag { to_x, to_y, .. } => {
            let resolved = find_target_window(windows, None, None, Some((*to_x, *to_y)))
                .cloned()
                .or_else(|| active_win.clone());
            if let Some(ref w) = resolved {
                *active_win = Some(w.clone());
            }
            ("drag", resolved, Vec::new(), None)
        }
        ControlCmd::TypeText { text } => (
            "type_text",
            active_win.clone(),
            Vec::new(),
            Some(text.clone()),
        ),
        ControlCmd::Key { label, .. } => ("key", active_win.clone(), vec![label.clone()], None),
        ControlCmd::Hotkey { labels, .. } => ("hotkey", active_win.clone(), labels.clone(), None),
        ControlCmd::Move { .. }
        | ControlCmd::MoveRel { .. }
        | ControlCmd::Scroll { .. }
        | ControlCmd::Wait { .. } => {
            return Ok(());
        }
        ControlCmd::Sequence { .. } => unreachable!(),
    };

    let (app_name, window_title) = match target_win {
        Some(w) => (w.app_name, w.title),
        None => (String::new(), text.clone().unwrap_or_default()),
    };

    let ctx = DesktopActionContext {
        action: action.to_owned(),
        app_name,
        window_title,
        target_label: target_label.map(str::to_owned),
        keys,
        text,
    };
    sentinel.authorize_desktop_action(&ctx)?;
    Ok(())
}

/// Counts pixels whose RGB channels differ by more than a small tolerance between two equal-size RGBA buffers.
fn pixel_diff_count(prev: &[u8], next: &[u8]) -> u64 {
    if prev.len() != next.len() {
        return u64::MAX;
    }
    let mut changed = 0u64;
    for (a, b) in prev
        .as_chunks::<4>()
        .0
        .iter()
        .zip(next.as_chunks::<4>().0.iter())
    {
        if a[0].abs_diff(b[0]) > 8 || a[1].abs_diff(b[1]) > 8 || a[2].abs_diff(b[2]) > 8 {
            changed += 1;
        }
    }
    changed
}

struct SettleOutcome {
    waited_ms: u64,
    changes: u32,
    hit_ceiling: bool,
    stopped: bool,
}

/// Polls the screen until meaningful pixel changes stop for `quiet_ms`, ignoring tiny caret
/// flicker (`tiny_pixels`) and repeating small spinners, bounded by `ceiling_ms` and `stop`.
fn wait_for_screen_settle(
    monitor_index: Option<usize>,
    quiet_ms: u64,
    ceiling_ms: u64,
    tiny_pixels: u64,
    stop: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<SettleOutcome, ToolError> {
    let selected = select_monitor(monitor_index)?;

    let start = Instant::now();
    let min_wait = Duration::from_millis(100);
    let quiet = Duration::from_millis(quiet_ms);
    let ceiling = Duration::from_millis(ceiling_ms);
    let poll = Duration::from_millis(60);

    let mut prev = selected
        .capture_image()
        .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?
        .into_raw();
    let mut last_change = start;
    let mut changes = 0u32;
    let mut last_diff = 0u64;
    let mut spinner_streak = 0u32;

    loop {
        if Fence::stopped(stop.as_ref()) {
            return Ok(SettleOutcome {
                waited_ms: start.elapsed().as_millis() as u64,
                changes,
                hit_ceiling: false,
                stopped: true,
            });
        }
        let elapsed = start.elapsed();
        if elapsed >= ceiling {
            return Ok(SettleOutcome {
                waited_ms: elapsed.as_millis() as u64,
                changes,
                hit_ceiling: true,
                stopped: false,
            });
        }
        if elapsed >= min_wait && Instant::now().saturating_duration_since(last_change) >= quiet {
            return Ok(SettleOutcome {
                waited_ms: elapsed.as_millis() as u64,
                changes,
                hit_ceiling: false,
                stopped: false,
            });
        }
        std::thread::sleep(poll);
        let next = selected
            .capture_image()
            .map_err(|e| ToolError::Io(std::io::Error::other(e.to_string())))?
            .into_raw();
        let diff = pixel_diff_count(&prev, &next);
        prev = next;
        if diff > tiny_pixels {
            // Detect a small repeating spinner (similar pixel count under 25k px for 6+ frames).
            if diff < 25_000 && diff.abs_diff(last_diff) <= 500 {
                spinner_streak += 1;
                if spinner_streak >= 6 && start.elapsed() >= Duration::from_millis(500) {
                    return Ok(SettleOutcome {
                        waited_ms: start.elapsed().as_millis() as u64,
                        changes,
                        hit_ceiling: false,
                        stopped: false,
                    });
                }
            } else {
                spinner_streak = 1;
            }
            last_diff = diff;
            changes += 1;
            last_change = Instant::now();
        }
    }
}

/// Minimal RFC 4648 base64 decoder (ignores ASCII whitespace).
fn decode_base64(input: &str) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val: u8 = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("unexpected base64 character"),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1_u32 << bits) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use saydo_sentinel::CapabilityGrant;
    use tempfile::tempdir;

    #[test]
    fn normalized_0_to_1000_coords_map_to_physical_screen() {
        // 342, 95 in 0..1000 on 1920x1080 -> (657, 103) (Rectangle button in Paint).
        assert_eq!(scale_normalized_xy(342, 95, 1920, 1080), (657, 103));
        assert_eq!(scale_normalized_xy(500, 500, 1920, 1080), (960, 540));
        assert_eq!(scale_normalized_xy(1000, 1000, 1920, 1080), (1919, 1079));
    }

    #[test]
    fn jpeg_encoding_and_downscaling_work() {
        let dir = tempdir().unwrap();
        let img = xcap::image::RgbaImage::from_pixel(64, 32, xcap::image::Rgba([40, 80, 120, 255]));
        let resized = xcap::image::imageops::resize(
            &img,
            32,
            16,
            xcap::image::imageops::FilterType::Triangle,
        );
        assert_eq!((resized.width(), resized.height()), (32, 16));
        let path = dir.path().join("test.jpg");
        let rgb = xcap::image::DynamicImage::ImageRgba8(resized).to_rgb8();
        rgb.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // JPEG SOI magic bytes (FF D8).
        assert!(bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8);
    }

    #[test]
    fn mask_rect_paints_sensitive_region_only() {
        let mut img =
            xcap::image::RgbaImage::from_pixel(20, 20, xcap::image::Rgba([255, 255, 255, 255]));
        assert!(mask_rect_on_rgba(&mut img, 5, 5, 6, 6));
        assert_eq!(*img.get_pixel(7, 7), xcap::image::Rgba([12, 15, 22, 255]));
        assert_eq!(
            *img.get_pixel(0, 0),
            xcap::image::Rgba([255, 255, 255, 255])
        );
    }

    #[test]
    fn pixel_diff_counts_only_meaningful_changes() {
        let a = vec![100u8; 4 * 10];
        let mut b = a.clone();
        // Sub-tolerance noise (delta 4) ignored.
        b[0] = 104;
        assert_eq!(pixel_diff_count(&a, &b), 0);
        // Real change on two pixels.
        b[4] = 200;
        b[8] = 20;
        assert_eq!(pixel_diff_count(&a, &b), 2);
    }

    #[test]
    fn desktop_sentinel_denies_password_manager_and_holds_terminal_enter() {
        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseControl);

        let pm_win = vec![WindowSummary {
            id: 1,
            title: "1Password Vault".to_owned(),
            app_name: "1Password.exe".to_owned(),
            x: 0,
            y: 0,
            width: 800,
            height: 600,
            is_focused: true,
        }];
        let click = ControlCmd::Click {
            x: Some(100),
            y: Some(100),
            button: Button::Left,
            double: false,
        };
        let err = authorize_control_cmd(&click, &pm_win, None, &sentinel).unwrap_err();
        assert!(matches!(
            err,
            ToolError::Sentinel(saydo_sentinel::SentinelError::CapabilityDenied { .. })
        ));

        let term_win = vec![WindowSummary {
            id: 2,
            title: "PowerShell".to_owned(),
            app_name: "WindowsTerminal.exe".to_owned(),
            x: 0,
            y: 0,
            width: 800,
            height: 600,
            is_focused: true,
        }];
        let enter = ControlCmd::Key {
            label: "enter".to_owned(),
            key: Key::Return,
        };
        let err = authorize_control_cmd(&enter, &term_win, None, &sentinel).unwrap_err();
        assert!(matches!(
            err,
            ToolError::Sentinel(saydo_sentinel::SentinelError::NeedsConsent { .. })
        ));

        // Sequence focusing WindowsTerminal from Notepad must still hold `key("enter")`.
        let both_wins = vec![
            WindowSummary {
                id: 1,
                title: "notes.txt".to_owned(),
                app_name: "notepad.exe".to_owned(),
                x: 0,
                y: 0,
                width: 800,
                height: 600,
                is_focused: true,
            },
            WindowSummary {
                id: 2,
                title: "PowerShell".to_owned(),
                app_name: "WindowsTerminal.exe".to_owned(),
                x: 100,
                y: 100,
                width: 800,
                height: 600,
                is_focused: false,
            },
        ];
        let seq = ControlCmd::Sequence {
            steps: vec![
                ControlCmd::FocusWindow {
                    window_id: None,
                    window_title: Some("PowerShell".to_owned()),
                    move_cursor: false,
                },
                ControlCmd::TypeText {
                    text: "echo hi".to_owned(),
                },
                ControlCmd::Key {
                    label: "enter".to_owned(),
                    key: Key::Return,
                },
            ],
        };
        let err = authorize_control_cmd(&seq, &both_wins, None, &sentinel).unwrap_err();
        assert!(matches!(
            err,
            ToolError::Sentinel(saydo_sentinel::SentinelError::NeedsConsent { .. })
        ));

        // Sequence launching Slack from Notepad must still hold `key("enter")` as `Send`.
        let launch_and_send = ControlCmd::Sequence {
            steps: vec![
                ControlCmd::OpenApp {
                    app: "slack".to_owned(),
                    new_window: false,
                },
                ControlCmd::TypeText {
                    text: "hello".to_owned(),
                },
                ControlCmd::Key {
                    label: "enter".to_owned(),
                    key: Key::Return,
                },
            ],
        };
        let err = authorize_control_cmd(&launch_and_send, &both_wins, None, &sentinel).unwrap_err();
        assert!(matches!(
            err,
            ToolError::Sentinel(saydo_sentinel::SentinelError::NeedsConsent { .. })
        ));
    }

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
            .execute(
                json!({ "action": "open_app", "app": "calc\nnotepad" }),
                &sentinel,
            )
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
        assert_eq!(
            pick("outlook").as_deref(),
            Some("Microsoft.OutlookForWindows_8wekyb3d8bbwe!App")
        );
        assert_eq!(
            pick("Word").as_deref(),
            Some("Microsoft.Office.WINWORD.EXE.15")
        );
        assert_eq!(
            pick("teams").as_deref(),
            Some("MSTeams_8wekyb3d8bbwe!MSTeams")
        );
        assert_eq!(
            pick("microsoft outlook").as_deref(),
            Some("Microsoft.OutlookForWindows_8wekyb3d8bbwe!App")
        );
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

    #[tokio::test]
    async fn container_backend_and_user_takeover_lease_work() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = tempdir().unwrap();
        let mut sentinel = Sentinel::for_workspace(dir.path()).unwrap();
        sentinel.grant(CapabilityGrant::ComputerUseObserve);
        sentinel.grant(CapabilityGrant::ComputerUseControl);

        // User holds control -> agent input is blocked before touching the network.
        let key = format!("test-lease-{}", Uuid::new_v4());
        take_computer_control(key.clone());
        assert_eq!(computer_control_holder(&key), ControlHolder::User);
        let blocked = ComputerTool::new(dir.path(), false)
            .with_container("http://127.0.0.1:9", "tok-1234567890")
            .with_control_key(&key)
            .execute(json!({ "action": "click", "x": 10, "y": 20 }), &sentinel)
            .await;
        assert!(matches!(blocked, Err(ToolError::InputCut(_))));
        release_computer_control(&key);
        assert_eq!(computer_control_holder(&key), ControlHolder::Agent);

        // Mock container control endpoint checks bearer token and returns a tiny PNG.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0_u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(req.contains("authorization: bearer tok-1234567890"));
            let body = r#"{"ok":true,"width":1,"height":1,"image_base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let tool = ComputerTool::new(dir.path(), false)
            .with_container(format!("http://{addr}"), "tok-1234567890")
            .with_control_key(&key);
        let out = tool
            .execute(json!({ "action": "screenshot" }), &sentinel)
            .await
            .unwrap();
        assert!(out.ok);
        assert!(out.content.contains("Container desktop"));
        assert!(!out.images.is_empty());
        server.await.unwrap();

        // Fail-closed: container unavailable refuses both observe and control without touching host.
        let closed = ComputerTool::new(dir.path(), false)
            .with_container_unavailable("container token missing");
        assert!(
            closed
                .execute(json!({ "action": "screenshot" }), &sentinel)
                .await
                .is_err()
        );
        assert!(
            closed
                .execute(json!({ "action": "click", "x": 10, "y": 20 }), &sentinel)
                .await
                .is_err()
        );

        // Per-agent lifecycle hook handles start/stop/status/show strictly for this agent.
        #[derive(Debug)]
        struct MockLifecycle;
        impl ComputerLifecycle for MockLifecycle {
            fn start(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("started own".to_owned()) })
            }
            fn stop(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("stopped own".to_owned()) })
            }
            fn status(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("status own".to_owned()) })
            }
            fn show(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("shown own".to_owned()) })
            }
        }
        let own = ComputerTool::new(dir.path(), false)
            .with_control_key("coordinator")
            .with_lifecycle(Arc::new(MockLifecycle));
        assert!(
            own.execute(json!({ "action": "start_computer" }), &sentinel)
                .await
                .unwrap()
                .content
                .contains("started own")
        );
        assert!(
            own.execute(json!({ "action": "computer_status" }), &sentinel)
                .await
                .unwrap()
                .content
                .contains("status own")
        );
        assert!(
            own.execute(json!({ "action": "show_computer" }), &sentinel)
                .await
                .unwrap()
                .content
                .contains("shown own")
        );
        assert!(
            own.execute(json!({ "action": "stop_computer" }), &sentinel)
                .await
                .unwrap()
                .content
                .contains("stopped own")
        );

        // Dynamic container resolver heals mid-turn unavailable -> connected transitions.
        #[derive(Debug)]
        struct DynamicLifecycle(std::sync::Arc<std::sync::Mutex<Option<(String, String)>>>);
        impl ComputerLifecycle for DynamicLifecycle {
            fn start(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("started".to_owned()) })
            }
            fn stop(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("stopped".to_owned()) })
            }
            fn status(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("status".to_owned()) })
            }
            fn show(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, ToolError>> + Send + '_>>
            {
                Box::pin(async { Ok("shown".to_owned()) })
            }
            fn resolve_container(
                &self,
            ) -> std::pin::Pin<Box<dyn Future<Output = ContainerResolution> + Send + '_>>
            {
                let current = self.0.lock().unwrap().clone();
                Box::pin(
                    async move { Some(current.ok_or_else(|| "dynamic unavailable".to_owned())) },
                )
            }
        }
        let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let dyn_tool = ComputerTool::new(dir.path(), true)
            .with_control_key("coordinator")
            .with_container_unavailable("stale turn-start unavailable")
            .with_lifecycle(Arc::new(DynamicLifecycle(slot.clone())));
        let err = dyn_tool
            .execute(
                json!({ "action": "open_url", "url": "https://mail.google.com" }),
                &sentinel,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("dynamic unavailable"));
        *slot.lock().unwrap() = Some((
            "http://127.0.0.1:6081".to_owned(),
            "tok123456789".to_owned(),
        ));
        // Dry run succeeds once dynamic resolver returns a live endpoint.
        let ok = dyn_tool
            .execute(
                json!({ "action": "open_url", "url": "https://mail.google.com" }),
                &sentinel,
            )
            .await
            .unwrap();
        assert!(ok.content.contains("Dry run"));
        // And goes back to failing closed if disconnected again mid-turn.
        *slot.lock().unwrap() = None;
        assert!(
            dyn_tool
                .execute(
                    json!({ "action": "open_url", "url": "https://mail.google.com" }),
                    &sentinel,
                )
                .await
                .is_err()
        );
    }
}
