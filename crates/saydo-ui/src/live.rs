//! The chat turns running now: which chats are working, the signal that stops each one, the
//! steps each has taken so far, and one feed of all of it for the pages that are open.
//!
//! Every change is published while the turn table is locked, and [`LiveTurns::watch`] takes
//! its snapshot under the same lock. A page that starts watching therefore sees each step
//! exactly once: in the snapshot or on the feed, never in both and never in neither.

use crate::error::UiError;
use crate::state::{ChatMessage, append_chat_message};
use saydo_orchestrator::{
    ConsentRequest, ConsentSink, LiveProgressEvent, ProgressSink, StopSignal,
};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::{broadcast, oneshot};

/// Steps a turn keeps for a page that opens or reloads while it runs.
const BACKLOG: usize = 200;
/// Updates a page may fall behind before its stream ends and it starts over from a snapshot.
const FEED_DEPTH: usize = 512;

type TurnKey = (PathBuf, String);

/// One step of a running turn. `seq` counts from 1 within the turn and never repeats, so a
/// page can tell a new step from one it has already shown.
#[derive(Debug, Clone, Serialize)]
pub struct LiveStep {
    pub seq: u64,
    #[serde(flatten)]
    pub event: LiveProgressEvent,
}

/// A destructive command a turn holds until the person answers. `id` is unique within the
/// turn (it is taken from the step numbering).
#[derive(Debug, Clone, Serialize)]
pub struct ConsentCard {
    pub id: u64,
    pub actor: String,
    pub tool: String,
    pub what: String,
    pub command: String,
}

/// A chat with a turn running, what that turn has done so far, and what it is holding for
/// the person's OK.
#[derive(Debug, Clone, Serialize)]
pub struct WorkingChat {
    pub channel: String,
    pub steps: Vec<LiveStep>,
    pub consents: Vec<ConsentCard>,
}

/// What an open page is told, as it happens.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveUpdate {
    /// Always first on a stream: the chats working now.
    Hello { working: Vec<WorkingChat> },
    /// A turn started in `channel`.
    Started { channel: String },
    /// The turn in `channel` took a step.
    Step {
        channel: String,
        #[serde(flatten)]
        step: LiveStep,
    },
    /// A message was stored in `channel`.
    Message { channel: String },
    /// The turn in `channel` holds a destructive command until the person answers.
    Consent {
        channel: String,
        #[serde(flatten)]
        card: ConsentCard,
    },
    /// The person answered; every open page drops the card.
    ConsentAnswered {
        channel: String,
        id: u64,
        allowed: bool,
    },
    /// The turn in `channel` ended.
    Finished { channel: String },
    /// A Routine Run into `channel` ended.
    Routine {
        channel: String,
        name: String,
        ok: bool,
    },
    /// The shared Roam board changed.
    Board { version: u64, author: String },
    /// A Saydo plugin was created, updated, approved, or deleted.
    Plugins { id: String },
    /// An A2UI v1.0 surface message streamed for `channel`.
    A2ui {
        channel: String,
        message: serde_json::Value,
    },
    /// Agents, teams, config, or connected providers changed; refresh state (and models if true).
    State { models: bool },
    /// Live stdout/stderr/exit update from an agent `shell.exec` or the UI Terminal panel.
    Terminal {
        source: String,
        command: String,
        stream: String,
        chunk: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
    },
    /// An agent started, stopped, or asked to show its own isolated computer card.
    Computer { key: String, action: String },
    /// Optional ghost-text next-prompt suggestion for an empty composer (`None` clears it).
    Suggestion {
        channel: String,
        text: Option<String>,
    },
}

/// An update and the Cell it belongs to.
pub type LiveFeed = broadcast::Receiver<(PathBuf, LiveUpdate)>;

#[derive(Debug)]
struct Turn {
    stop: StopSignal,
    next_seq: u64,
    steps: VecDeque<LiveStep>,
    /// Commands waiting for an answer, and the side of the turn that waits for it.
    consents: Vec<(ConsentCard, oneshot::Sender<bool>)>,
}

/// The running chat turns of every Cell.
#[derive(Debug, Clone)]
pub struct LiveTurns {
    turns: Arc<Mutex<HashMap<TurnKey, Turn>>>,
    feed: broadcast::Sender<(PathBuf, LiveUpdate)>,
    /// How many emergency stops there have been, so a message still waiting for its chat
    /// when one comes can tell.
    stops: Arc<AtomicU64>,
}

impl Default for LiveTurns {
    fn default() -> Self {
        Self {
            turns: Arc::default(),
            feed: broadcast::channel(FEED_DEPTH).0,
            stops: Arc::default(),
        }
    }
}

impl LiveTurns {
    fn turns(&self) -> MutexGuard<'_, HashMap<TurnKey, Turn>> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Nobody watching is not an error.
    fn publish(&self, cell: &Path, update: LiveUpdate) {
        let _ = self.feed.send((cell.to_path_buf(), update));
    }

    /// Marks the turn of `channel` as running. Call it while holding the chat's guard, so a
    /// chat has one running turn at most and a stop can only reach the turn it was meant for.
    #[must_use]
    pub fn begin(&self, cell: &Path, channel: &str) -> RunningTurn {
        let key = (cell.to_path_buf(), channel.to_owned());
        let stop = StopSignal::default();
        let mut turns = self.turns();
        turns.insert(
            key.clone(),
            Turn {
                stop: stop.clone(),
                next_seq: 1,
                steps: VecDeque::new(),
                consents: Vec::new(),
            },
        );
        self.publish(
            cell,
            LiveUpdate::Started {
                channel: channel.to_owned(),
            },
        );
        drop(turns);
        RunningTurn {
            live: self.clone(),
            key,
            stop,
        }
    }

    /// Records a step of the turn at `key` and passes it on. A step that arrives after its
    /// turn ended is dropped.
    fn record(&self, key: &TurnKey, event: LiveProgressEvent) {
        let mut turns = self.turns();
        let Some(turn) = turns.get_mut(key) else {
            return;
        };
        let step = LiveStep {
            seq: turn.next_seq,
            event,
        };
        turn.next_seq += 1;
        // A draft holds all the text written so far, so it replaces the agent's last one.
        if step.event.kind == "draft" {
            turn.steps
                .retain(|old| old.event.kind != "draft" || old.event.actor != step.event.actor);
        }
        if turn.steps.len() == BACKLOG {
            turn.steps.pop_front();
        }
        turn.steps.push_back(step.clone());
        self.publish(
            &key.0,
            LiveUpdate::Step {
                channel: key.1.clone(),
                step,
            },
        );
    }

    /// Holds `request` for the turn at `key` until a page answers it. The receiver reads
    /// `false` when the turn ends first (the sender is dropped with it), or when no turn runs.
    fn ask(&self, key: &TurnKey, request: ConsentRequest) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        let mut turns = self.turns();
        let Some(turn) = turns.get_mut(key) else {
            return rx;
        };
        let card = ConsentCard {
            id: turn.next_seq,
            actor: request.actor,
            tool: request.tool,
            what: request.what,
            command: request.command,
        };
        turn.next_seq += 1;
        turn.consents.push((card.clone(), tx));
        self.publish(
            &key.0,
            LiveUpdate::Consent {
                channel: key.1.clone(),
                card,
            },
        );
        rx
    }

    /// Answers the command `id` that the turn in `channel` holds. False when nothing with
    /// that id waits there: answered already, or the turn ended.
    #[must_use]
    pub fn answer_consent(&self, cell: &Path, channel: &str, id: u64, allow: bool) -> bool {
        let key = (cell.to_path_buf(), channel.to_owned());
        let mut turns = self.turns();
        let Some(turn) = turns.get_mut(&key) else {
            return false;
        };
        let Some(pos) = turn.consents.iter().position(|(card, _)| card.id == id) else {
            return false;
        };
        let (_, tx) = turn.consents.remove(pos);
        let _ = tx.send(allow);
        self.publish(
            cell,
            LiveUpdate::ConsentAnswered {
                channel: channel.to_owned(),
                id,
                allowed: allow,
            },
        );
        true
    }

    /// Asks the turn running in `channel` to stop. False when nothing runs there.
    #[must_use]
    pub fn stop(&self, cell: &Path, channel: &str) -> bool {
        let key = (cell.to_path_buf(), channel.to_owned());
        self.turns()
            .get(&key)
            .map(|turn| turn.stop.stop())
            .is_some()
    }

    /// Asks every running turn, in every Cell, to stop (the emergency switch: the desktop an
    /// agent may be driving belongs to the whole machine). Returns how many.
    pub fn stop_all(&self) -> usize {
        self.stops.fetch_add(1, Ordering::SeqCst);
        let turns = self.turns();
        for turn in turns.values() {
            turn.stop.stop();
        }
        turns.len()
    }

    /// Changes with every emergency stop: a message that sees another value after waiting
    /// for its chat must not start.
    #[must_use]
    pub fn stop_count(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }

    /// The chats of `cell` with a turn running now, sorted.
    #[must_use]
    pub fn working(&self, cell: &Path) -> Vec<String> {
        let mut chats: Vec<String> = self
            .turns()
            .keys()
            .filter(|(of_cell, _)| of_cell == cell)
            .map(|(_, channel)| channel.clone())
            .collect();
        chats.sort();
        chats
    }

    /// Tells the open pages that a message was stored in `channel`.
    pub fn message_stored(&self, cell: &Path, channel: &str) {
        self.publish(
            cell,
            LiveUpdate::Message {
                channel: channel.to_owned(),
            },
        );
    }

    /// Tells the open pages that a Routine Run into `channel` ended.
    pub fn routine_finished(&self, cell: &Path, channel: &str, name: &str, ok: bool) {
        self.publish(
            cell,
            LiveUpdate::Routine {
                channel: channel.to_owned(),
                name: name.to_owned(),
                ok,
            },
        );
    }

    /// Streams a terminal output event (`start`, `stdout`, `stderr`, `exit`) to open pages.
    pub fn terminal_event(
        &self,
        cell: &Path,
        source: impl Into<String>,
        command: impl Into<String>,
        stream: impl Into<String>,
        chunk: impl Into<String>,
        exit_code: Option<i32>,
    ) {
        self.publish(
            cell,
            LiveUpdate::Terminal {
                source: source.into(),
                command: command.into(),
                stream: stream.into(),
                chunk: chunk.into(),
                exit_code,
            },
        );
    }

    /// Notifies open pages when an agent starts, stops, or asks to show its own computer card.
    pub fn computer_event(&self, cell: &Path, key: impl Into<String>, action: impl Into<String>) {
        self.publish(
            cell,
            LiveUpdate::Computer {
                key: key.into(),
                action: action.into(),
            },
        );
    }

    /// Tells the open pages that the shared Roam board changed.
    pub fn board_updated(&self, cell: &Path, version: u64, author: &str) {
        self.publish(
            cell,
            LiveUpdate::Board {
                version,
                author: author.to_owned(),
            },
        );
    }

    /// Tells the open pages that plugins changed.
    pub fn plugins_updated(&self, cell: &Path, id: &str) {
        self.publish(cell, LiveUpdate::Plugins { id: id.to_owned() });
    }

    /// Streams an A2UI v1.0 surface message to open pages watching `cell`.
    pub fn a2ui_message(&self, cell: &Path, channel: &str, message: serde_json::Value) {
        self.publish(
            cell,
            LiveUpdate::A2ui {
                channel: channel.to_owned(),
                message,
            },
        );
    }

    /// Tells the open pages that agents, teams, or config changed.
    pub fn state_updated(&self, cell: &Path) {
        self.publish(cell, LiveUpdate::State { models: false });
    }

    /// Tells the open pages that providers, sign-ins, or model config changed.
    pub fn models_updated(&self, cell: &Path) {
        self.publish(cell, LiveUpdate::State { models: true });
    }

    /// True when `channel` currently has a running turn.
    #[must_use]
    pub fn is_working(&self, cell: &Path, channel: &str) -> bool {
        self.turns()
            .contains_key(&(cell.to_path_buf(), channel.to_owned()))
    }

    /// Publishes or clears a ghost-text next-prompt suggestion for `channel`.
    pub fn suggest(&self, cell: &Path, channel: &str, text: Option<String>) {
        self.publish(
            cell,
            LiveUpdate::Suggestion {
                channel: channel.to_owned(),
                text,
            },
        );
    }

    /// The chats of `cell` working now, sorted, each with its steps so far, and the feed of
    /// everything after that. The feed carries every Cell: keep the updates of `cell`.
    #[must_use]
    pub fn watch(&self, cell: &Path) -> (Vec<WorkingChat>, LiveFeed) {
        let turns = self.turns();
        let feed = self.feed.subscribe();
        let mut working: Vec<WorkingChat> = turns
            .iter()
            .filter(|((of_cell, _), _)| of_cell == cell)
            .map(|((_, channel), turn)| WorkingChat {
                channel: channel.clone(),
                steps: turn.steps.iter().cloned().collect(),
                consents: turn.consents.iter().map(|(card, _)| card.clone()).collect(),
            })
            .collect();
        working.sort_by(|a, b| a.channel.cmp(&b.channel));
        (working, feed)
    }
}

/// One running chat turn. While it lives the chat counts as working and can be stopped;
/// dropping it ends both, on every way out of the turn.
#[derive(Debug)]
pub struct RunningTurn {
    live: LiveTurns,
    key: TurnKey,
    /// Fires when a person stops this turn.
    pub stop: StopSignal,
}

impl RunningTurn {
    /// The Cell the turn runs in.
    #[must_use]
    pub fn cell(&self) -> &Path {
        &self.key.0
    }

    /// The chat the turn belongs to.
    #[must_use]
    pub fn channel(&self) -> &str {
        &self.key.1
    }

    /// A sink that records each step of this turn and shows it on the open pages.
    #[must_use]
    pub fn progress_sink(&self) -> ProgressSink {
        let (live, key) = (self.live.clone(), self.key.clone());
        Arc::new(move |event| live.record(&key, event))
    }

    /// A sink that holds a destructive command of this turn until a page answers it, and
    /// reads "no" when the turn ends first.
    #[must_use]
    pub fn consent_sink(&self) -> ConsentSink {
        let (live, key) = (self.live.clone(), self.key.clone());
        Arc::new(move |request| {
            let answer = live.ask(&key, request);
            Box::pin(async move { answer.await.unwrap_or(false) })
        })
    }

    /// Stores `msg` in the chat of this turn and shows it on the open pages.
    pub fn store(&self, msg: &ChatMessage) -> Result<(), UiError> {
        append_chat_message(self.cell(), msg)?;
        self.live.message_stored(self.cell(), self.channel());
        Ok(())
    }
}

impl Drop for RunningTurn {
    fn drop(&mut self) {
        let mut turns = self.live.turns();
        turns.remove(&self.key);
        self.live.publish(
            &self.key.0,
            LiveUpdate::Finished {
                channel: self.key.1.clone(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn progress(summary: &str) -> LiveProgressEvent {
        LiveProgressEvent {
            kind: "action".to_owned(),
            actor: "verifier".to_owned(),
            summary: summary.to_owned(),
            ok: None,
            detail: None,
            timestamp_ms: Utc::now().timestamp_millis(),
        }
    }

    fn ask(command: &str) -> ConsentRequest {
        ConsentRequest {
            actor: "verifier".to_owned(),
            tool: "shell".to_owned(),
            what: "git push --force".to_owned(),
            command: command.to_owned(),
        }
    }

    #[tokio::test]
    async fn a_held_command_is_shown_to_a_late_page_answered_once_and_dropped_with_its_turn() {
        let live = LiveTurns::default();
        let cell = Path::new("cell");
        let turn = live.begin(cell, "verifier");
        let sink = turn.consent_sink();
        let waiting = sink(ask("git push --force origin main"));

        // A page that opens now sees the card; the feed told the earlier pages.
        let (working, _feed) = live.watch(cell);
        assert_eq!(working[0].consents.len(), 1);
        let id = working[0].consents[0].id;
        assert_eq!(
            working[0].consents[0].command,
            "git push --force origin main"
        );
        // The page reads these keys (app.js, `applyLiveUpdate`): the card's fields sit at the
        // top of the update, next to `type` and `channel`.
        let shown = serde_json::to_value(LiveUpdate::Consent {
            channel: "verifier".to_owned(),
            card: working[0].consents[0].clone(),
        })
        .unwrap();
        assert_eq!(shown["type"], "consent");
        assert_eq!(shown["channel"], "verifier");
        assert_eq!(shown["id"], id);
        assert_eq!(shown["actor"], "verifier");
        assert_eq!(shown["what"], "git push --force");
        assert_eq!(shown["command"], "git push --force origin main");
        let answered = serde_json::to_value(LiveUpdate::ConsentAnswered {
            channel: "verifier".to_owned(),
            id,
            allowed: true,
        })
        .unwrap();
        assert_eq!(answered["type"], "consent_answered");
        assert_eq!(answered["id"], id);
        assert_eq!(answered["allowed"], true);

        // Nothing with another id or in another chat answers it.
        assert!(!live.answer_consent(cell, "verifier", id + 1, true));
        assert!(!live.answer_consent(cell, "other", id, true));
        assert!(live.answer_consent(cell, "verifier", id, true));
        assert!(waiting.await);
        // Answered once: a second click finds nothing.
        assert!(!live.answer_consent(cell, "verifier", id, true));
        assert!(live.watch(cell).0[0].consents.is_empty());

        // A turn that ends (Stop, a crash) answers "no" for everything it still held.
        let declined = sink(ask("git reset --hard"));
        drop(turn);
        assert!(!declined.await);
        // And nothing can be asked of a turn that is over.
        assert!(!sink(ask("git clean -fdx")).await);
    }

    #[test]
    fn a_late_watcher_sees_each_step_once_and_a_long_turn_keeps_its_numbering() {
        let live = LiveTurns::default();
        let cell = Path::new("cell");
        let turn = live.begin(cell, "verifier");
        let sink = turn.progress_sink();
        for n in 0..BACKLOG + 5 {
            sink(progress(&format!("step {n}")));
        }

        let (working, mut feed) = live.watch(cell);
        assert_eq!(working.len(), 1);
        let steps = &working[0].steps;
        assert_eq!(steps.len(), BACKLOG);
        // The oldest steps fell out of the backlog; the numbers still say which ones are left.
        assert_eq!(steps[0].seq, 6);
        assert_eq!(steps[BACKLOG - 1].seq, BACKLOG as u64 + 5);
        assert!(live.watch(Path::new("other")).0.is_empty());

        sink(progress("after the snapshot"));
        let Ok((of_cell, LiveUpdate::Step { channel, step })) = feed.try_recv() else {
            panic!("the next step is the first thing on the feed");
        };
        assert_eq!((of_cell.as_path(), channel.as_str()), (cell, "verifier"));
        assert_eq!(step.seq, BACKLOG as u64 + 6);

        // The emergency switch reaches the turns of every Cell.
        let elsewhere = live.begin(Path::new("other"), "researcher");
        assert_eq!(live.stop_all(), 2);
        assert!(elsewhere.stop.is_stopped() && turn.stop.is_stopped());
        drop(elsewhere);
        assert!(matches!(
            feed.try_recv(),
            Ok((_, LiveUpdate::Started { .. }))
        ));
        assert!(matches!(
            feed.try_recv(),
            Ok((_, LiveUpdate::Finished { .. }))
        ));

        assert!(live.stop(cell, "verifier"));
        drop(turn);
        assert!(matches!(
            feed.try_recv(),
            Ok((_, LiveUpdate::Finished { .. }))
        ));
        assert!(live.working(cell).is_empty());
        assert!(!live.stop(cell, "verifier"));
        // A sink that outlives its turn records nothing and brings no turn back.
        sink(progress("too late"));
        assert!(live.working(cell).is_empty());
        assert!(feed.try_recv().is_err());
    }

    #[tokio::test]
    async fn state_and_models_updated_broadcast_flags_to_watchers() {
        let live = LiveTurns::default();
        let cell = Path::new("cell");
        let (_working, mut feed) = live.watch(cell);

        live.state_updated(cell);
        let (seen_cell, event) = feed.recv().await.unwrap();
        assert_eq!(seen_cell, cell);
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            serde_json::json!({ "type": "state", "models": false })
        );

        live.models_updated(cell);
        let (seen_cell, event) = feed.recv().await.unwrap();
        assert_eq!(seen_cell, cell);
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            serde_json::json!({ "type": "state", "models": true })
        );
    }
}
