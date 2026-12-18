//! Text a model has written so far, passed on while the call still runs.
//!
//! The caller wraps `ModelAdapter::generate` in [`with_draft_sink`]; an adapter that streams
//! calls [`DraftWriter::push`] for each piece of text. Adapters that do not stream ignore it.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Receives the whole visible text written so far (not just the new piece).
pub type DraftSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Shortest gap between two drafts passed on, so a page redraws a few times a second.
const DRAFT_EVERY: Duration = Duration::from_millis(120);

tokio::task_local! {
    static DRAFT_SINK: DraftSink;
}

/// Runs `call` with `sink` receiving the text of any model call made inside it.
pub async fn with_draft_sink<F: Future>(sink: DraftSink, call: F) -> F::Output {
    DRAFT_SINK.scope(sink, call).await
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

/// The text before the first tool block (```` ```valence_tool ````), holding back a fence
/// that may still turn into one. Tool calls are shown as steps, not as text.
#[must_use]
pub fn visible_draft(text: &str) -> &str {
    const TOOL_FENCE: &str = "```valence_tool";
    let mut end = ["```valence_tool", "```valence-tool"]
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
            visible_draft("Let me look.\n```valence_tool\n{\"name\":"),
            "Let me look."
        );
        assert_eq!(visible_draft("Almost ``"), "Almost");
        assert_eq!(visible_draft("Run it:\n```vale"), "Run it:");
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
}
