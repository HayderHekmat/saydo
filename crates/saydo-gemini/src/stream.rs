//! Text a model has written so far, passed on while the call still runs.
//!
//! The caller wraps `ModelAdapter::generate` in [`with_draft_sink`]; an adapter that streams
//! calls [`DraftWriter::push`] for each piece of text. Adapters that do not stream ignore it.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Receives the whole visible text written so far (not just the new piece).
pub type DraftSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Receives a short live status line (e.g. "Reasoning… (420 chars)") while a call runs.
pub type StatusSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Shortest gap between two drafts passed on, so a page redraws a few times a second.
const DRAFT_EVERY: Duration = Duration::from_millis(120);
/// Shortest gap between two throttled status updates.
const STATUS_EVERY: Duration = Duration::from_millis(500);

tokio::task_local! {
    static DRAFT_SINK: DraftSink;
    static STATUS_SINK: StatusSink;
    static MAX_TOKENS: u32;
}

/// Runs `call` with `sink` receiving the text of any model call made inside it.
pub async fn with_draft_sink<F: Future>(sink: DraftSink, call: F) -> F::Output {
    DRAFT_SINK.scope(sink, call).await
}

/// Runs `call` with `sink` receiving live status lines of any model call made inside it.
pub async fn with_status_sink<F: Future>(sink: StatusSink, call: F) -> F::Output {
    STATUS_SINK.scope(sink, call).await
}

/// Runs `call` with an output-token cap forwarded to provider adapters as `max_tokens`.
pub async fn with_max_tokens<F: Future>(max_tokens: u32, call: F) -> F::Output {
    MAX_TOKENS.scope(max_tokens, call).await
}

/// Returns the active output-token cap for the current model call, if any.
#[must_use]
pub fn current_max_tokens() -> Option<u32> {
    MAX_TOKENS.try_with(|&n| n).ok()
}

/// Collects streamed text and passes the visible part on, at most every [`DRAFT_EVERY`].
pub struct DraftWriter {
    sink: Option<DraftSink>,
    text: String,
    last: Option<Instant>,
}

impl std::fmt::Debug for DraftWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DraftWriter")
            .field("listening", &self.sink.is_some())
            .field("chars", &self.text.len())
            .finish()
    }
}

impl DraftWriter {
    /// A writer for the current call; it does nothing when nobody listens.
    #[must_use]
    pub fn current() -> Self {
        Self {
            sink: DRAFT_SINK.try_with(Arc::clone).ok(),
            text: String::new(),
            last: None,
        }
    }

    /// Adds a piece of text and passes the draft on when it is time.
    pub fn push(&mut self, piece: &str) {
        let Some(sink) = &self.sink else {
            return;
        };
        self.text.push_str(piece);
        if self.last.is_some_and(|at| at.elapsed() < DRAFT_EVERY) {
            return;
        }
        let visible = visible_draft(&self.text);
        if !visible.is_empty() {
            self.last = Some(Instant::now());
            sink(visible);
        }
    }
}

/// Reports short live status transitions while a model call runs (e.g. connected, reasoning).
pub struct StatusWriter {
    sink: Option<StatusSink>,
    last_text: String,
    last: Option<Instant>,
}

impl std::fmt::Debug for StatusWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusWriter")
            .field("listening", &self.sink.is_some())
            .field("last_text", &self.last_text)
            .finish()
    }
}

impl StatusWriter {
    /// A status writer for the current call; it does nothing when nobody listens.
    #[must_use]
    pub fn current() -> Self {
        Self {
            sink: STATUS_SINK.try_with(Arc::clone).ok(),
            last_text: String::new(),
            last: None,
        }
    }

    /// Emits `status` immediately unless nobody listens, it is empty, or it repeats the last line.
    pub fn set(&mut self, status: &str) {
        let Some(sink) = &self.sink else {
            return;
        };
        if status.is_empty() || status == self.last_text {
            return;
        }
        status.clone_into(&mut self.last_text);
        self.last = Some(Instant::now());
        sink(status);
    }

    /// Emits `status` at most once per [`STATUS_EVERY`], skipping empty or duplicate lines.
    pub fn update(&mut self, status: &str) {
        let Some(sink) = &self.sink else {
            return;
        };
        if status.is_empty() || status == self.last_text {
            return;
        }
        if self.last.is_some_and(|at| at.elapsed() < STATUS_EVERY) {
            return;
        }
        status.clone_into(&mut self.last_text);
        self.last = Some(Instant::now());
        sink(status);
    }
}

/// The text before the first tool block (```` ```saydo_tool ````), holding back a fence
/// that may still turn into one. Tool calls are shown as steps, not as text.
#[must_use]
pub fn visible_draft(text: &str) -> &str {
    const TOOL_FENCE: &str = "```saydo_tool";
    let mut end = ["```saydo_tool", "```saydo-tool"]
        .iter()
        .filter_map(|fence| text.find(fence))
        .min()
        .unwrap_or(text.len());
    if let Some(start) = text[..end].rfind("```")
        && TOOL_FENCE.starts_with(&text[start..end])
    {
        end = start;
    }
    text[..end].trim_end_matches('`').trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn hides_tool_blocks_and_half_written_fences() {
        assert_eq!(visible_draft("Opening it now."), "Opening it now.");
        assert_eq!(
            visible_draft("Let me look.\n```saydo_tool\n{\"name\":"),
            "Let me look."
        );
        assert_eq!(visible_draft("Almost ``"), "Almost");
        assert_eq!(visible_draft("Run it:\n```sayd"), "Run it:");
        // An ordinary code block keeps streaming.
        assert_eq!(
            visible_draft("Use:\n```sh\nls\n```\nthen"),
            "Use:\n```sh\nls\n```\nthen"
        );
    }

    #[tokio::test]
    async fn passes_drafts_only_inside_the_scope() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = Arc::clone(&seen);
        let sink: DraftSink = Arc::new(move |text| log.lock().unwrap().push(text.to_owned()));
        with_draft_sink(sink, async {
            let mut writer = DraftWriter::current();
            writer.push("Hello");
            writer.push(" world");
        })
        .await;
        DraftWriter::current().push("ignored");
        // The second piece falls inside the 120 ms gap.
        assert_eq!(*seen.lock().unwrap(), vec!["Hello".to_owned()]);
    }

    #[tokio::test]
    async fn status_writer_sets_dedups_throttles_and_ignores_outside_scope() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = Arc::clone(&seen);
        let sink: StatusSink = Arc::new(move |text| log.lock().unwrap().push(text.to_owned()));
        with_status_sink(sink, async {
            let mut writer = StatusWriter::current();
            writer.set("Connected");
            writer.set("Connected");
            writer.update("Reasoning… (10 chars)");
            writer.set("Preparing tool call…");
            writer.set("");
        })
        .await;
        StatusWriter::current().set("ignored");
        assert_eq!(
            *seen.lock().unwrap(),
            vec!["Connected".to_owned(), "Preparing tool call…".to_owned()]
        );
    }
}
