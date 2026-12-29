//! Zero-token deterministic + Decision 2 desktop command router for low-latency execution.

use serde_json::{Value, json};

/// Action ready to execute via `ComputerTool` + `Sentinel` with zero generative LLM tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct FastDesktopAction {
    /// Action name matching `ComputerTool` (e.g. `"key"`, `"hotkey"`, `"move"`, `"scroll"`).
    pub action: String,
    /// Full JSON arguments payload for `ComputerTool::execute` (includes `"action"`).
    pub arguments: Value,
    /// Short human-warm reply shown in chat & spoken aloud.
    pub reply: String,
    /// Telemetry tag for receipts (`"fast-path"` or `"decision-2"`).
    pub route_label: &'static str,
}

fn is_video_window(focused_window: Option<&str>) -> bool {
    let Some(title) = focused_window else {
        return false;
    };
    let lower = title.to_ascii_lowercase();
    lower.contains("youtube")
        || lower.contains("netflix")
        || lower.contains("twitch")
        || lower.contains("vimeo")
        || lower.contains("vlc")
        || lower.contains("media player")
}

fn normalize_command(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if matches!(
            ch,
            '.' | ',' | '!' | '؟' | '،' | '؛' | ':' | ';' | '"' | '\''
        ) {
            out.push(' ');
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

const LEADING_FILLERS: &[&str] = &[
    "hey saydo",
    "ok saydo",
    "saydo",
    "hey",
    "can you please",
    "could you please",
    "would you please",
    "please",
    "can you",
    "could you",
    "would you",
    "go ahead and",
    "just",
    "now",
    "من فضلك",
    "لو سمحت",
    "bitte",
    "kannst du",
];

fn strip_leading_filler_raw(raw: &str) -> &str {
    let mut cur = raw.trim().trim_end_matches(['.', '!', '،', '؛']);
    loop {
        let lower = cur.to_lowercase();
        let mut matched = false;
        for p in LEADING_FILLERS {
            if let Some(rest) = lower.strip_prefix(p)
                && (rest.is_empty()
                    || rest.starts_with(char::is_whitespace)
                    || rest.starts_with([',', ':', ';']))
            {
                let byte_len = p.len();
                if let Some(tail) = cur.get(byte_len..) {
                    cur = tail.trim_start_matches([' ', '\t', ',', ':', ';', '-']);
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            break;
        }
    }
    cur.trim()
}

fn strip_conversational_fillers(norm: &str) -> String {
    let mut s = norm.trim();
    loop {
        let mut changed = false;
        for p in LEADING_FILLERS {
            if let Some(rest) = s.strip_prefix(p)
                && rest.starts_with(' ')
            {
                s = rest.trim();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    let trailing = [
        " right now",
        " for me",
        " please",
        " now",
        " bitte",
        " من فضلك",
    ];
    loop {
        let mut changed = false;
        for t in trailing {
            if let Some(rest) = s.strip_suffix(t) {
                s = rest.trim();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    s.to_owned()
}

fn split_compound_clauses(norm: &str) -> Vec<String> {
    let padded = format!(" {norm} ");
    let mut replaced = padded;
    for sep in [
        " and then ",
        " und dann ",
        " then ",
        " and ",
        " ثم ",
        " und ",
    ] {
        replaced = replaced.replace(sep, "\x1f");
    }
    replaced
        .split('\x1f')
        .map(|c| strip_conversational_fillers(c.trim()))
        .filter(|c| !c.is_empty())
        .collect()
}

fn single_clause_needs_window_context(norm: &str) -> bool {
    if matches!(
        norm,
        "maxim"
            | "max"
            | "fullscreen"
            | "full screen"
            | "toggle fullscreen"
            | "maximize video"
            | "maximize the video"
            | "vollbild"
            | "تكبير"
            | "شاشة كاملة"
            | "pause"
            | "play"
            | "resume"
            | "the video"
            | "pause video"
            | "pause the video"
            | "play video"
            | "play the video"
            | "stop video"
            | "stop the video"
            | "resume video"
            | "resume the video"
            | "أوقف الفيديو"
            | "شغل الفيديو"
            | "ايقاف الفيديو"
            | "pausieren"
            | "weiter"
    ) {
        return true;
    }
    norm.split_whitespace()
        .any(|w| matches!(w, "center" | "middle" | "وسط" | "منتصف" | "mitte"))
}

fn extract_typed_text(raw: &str) -> Option<String> {
    let stripped = strip_leading_filler_raw(raw);
    let lower = stripped.to_lowercase();
    for prefix in ["type ", "write "] {
        if lower.starts_with(prefix)
            && let Some(tail) = stripped.get(prefix.len()..)
        {
            let text = tail.trim();
            if !text.is_empty() && text.chars().count() <= 180 {
                return Some(text.to_owned());
            }
        }
    }
    None
}

fn has_single_clause_question_or_overflow(raw: &str, norm: &str) -> bool {
    if raw.contains('?') || raw.contains('؟') {
        return true;
    }
    let words: Vec<&str> = norm.split_whitespace().collect();
    if words.len() > 24 {
        return true;
    }
    words
        .iter()
        .any(|w| matches!(*w, "why" | "how" | "because" | "after"))
}

fn has_multi_clause_words(norm: &str) -> bool {
    norm.split_whitespace()
        .any(|w| matches!(w, "and" | "then" | "ثم" | "und" | "dann"))
}

fn key_action(key: &str, reply: &str, route_label: &'static str) -> FastDesktopAction {
    FastDesktopAction {
        action: "key".to_owned(),
        arguments: json!({ "action": "key", "key": key }),
        reply: reply.to_owned(),
        route_label,
    }
}

fn hotkey_action(keys: &[&str], reply: &str, route_label: &'static str) -> FastDesktopAction {
    FastDesktopAction {
        action: "hotkey".to_owned(),
        arguments: json!({ "action": "hotkey", "keys": keys }),
        reply: reply.to_owned(),
        route_label,
    }
}

fn percent_encode_query(q: &str) -> String {
    let mut encoded = String::with_capacity(q.len() * 2);
    for b in q.trim().as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(*b));
            }
            b' ' => encoded.push('+'),
            other => {
                use std::fmt::Write as _;
                let _ = write!(encoded, "%{other:02X}");
            }
        }
    }
    encoded
}

fn extract_pixel_step(words: &[&str], default_px: i32) -> i32 {
    for w in words {
        if let Ok(n) = w.parse::<i32>()
            && (20..=1500).contains(&n)
        {
            return n;
        }
    }
    if words.iter().any(|w| {
        matches!(
            *w,
            "bit" | "little" | "slightly" | "small" | "قليلا" | "bisschen"
        )
    }) {
        return 90;
    }
    if words
        .iter()
        .any(|w| matches!(*w, "far" | "more" | "lot" | "way" | "كثيرا" | "weit"))
    {
        return 420;
    }
    default_px
}

/// Returns `true` only when fast-command classification depends on the focused window title
/// or primary screen resolution (e.g. YouTube `f`/`k` vs `Win+Up`/`Space`, or `move center`).
#[must_use]
pub fn needs_window_context(user_text: &str) -> bool {
    let norm = strip_conversational_fillers(&normalize_command(user_text));
    if single_clause_needs_window_context(&norm) {
        return true;
    }
    if has_multi_clause_words(&norm) {
        let clauses = split_compound_clauses(&norm);
        if clauses.len() <= 4 {
            return clauses
                .iter()
                .any(|c| single_clause_needs_window_context(c));
        }
    }
    false
}

/// Attempts deterministic zero-token classification for short or compound desktop commands.
#[must_use]
pub fn match_fast_command(
    user_text: &str,
    focused_window: Option<&str>,
    screen_size: (i32, i32),
) -> Option<FastDesktopAction> {
    let base_norm = normalize_command(user_text);
    if base_norm.is_empty() || has_single_clause_question_or_overflow(user_text, &base_norm) {
        return None;
    }
    let norm = strip_conversational_fillers(&base_norm);
    if norm.is_empty() {
        return None;
    }

    // Try single-clause match first so queries like "search google for rust and wasm" stay intact.
    if let Some(single) =
        match_single_fast_command(user_text, &norm, focused_window, screen_size, true)
    {
        return Some(single);
    }

    // Try chained compound sentences (2..=4 unambiguous single-step commands).
    if has_multi_clause_words(&norm) {
        let clauses = split_compound_clauses(&norm);
        if (2..=4).contains(&clauses.len()) {
            let mut steps = Vec::with_capacity(clauses.len() * 2);
            let mut replies = Vec::with_capacity(clauses.len());
            for (idx, clause) in clauses.iter().enumerate() {
                if clause.split_whitespace().count() > 10 {
                    return None;
                }
                let action =
                    match_single_fast_command(clause, clause, focused_window, screen_size, false)?;
                if action.action == "sequence" {
                    return None;
                }
                if idx > 0 {
                    steps.push(json!({ "action": "wait", "ms": 40 }));
                }
                steps.push(action.arguments);
                replies.push(action.reply);
            }
            return Some(FastDesktopAction {
                action: "sequence".to_owned(),
                arguments: json!({
                    "action": "sequence",
                    "steps": steps,
                }),
                reply: replies.join(" "),
                route_label: "fast-path",
            });
        }
    }

    None
}

fn match_single_fast_command(
    raw_text: &str,
    norm: &str,
    focused_window: Option<&str>,
    screen_size: (i32, i32),
    allow_raw_text: bool,
) -> Option<FastDesktopAction> {
    if allow_raw_text && let Some(typed) = extract_typed_text(raw_text) {
        return Some(FastDesktopAction {
            action: "type_text".to_owned(),
            arguments: json!({ "action": "type_text", "text": typed }),
            reply: format!("Typed \"{typed}\"."),
            route_label: "fast-path",
        });
    }

    let video_focused = is_video_window(focused_window);

    // 1. Direct clicks at current cursor, media, window state, and editing hotkeys
    match norm {
        "click" | "left click" | "click here" | "انقر" | "klick" => {
            return Some(FastDesktopAction {
                action: "click".to_owned(),
                arguments: json!({ "action": "click" }),
                reply: "Clicked.".to_owned(),
                route_label: "fast-path",
            });
        }
        "double click" | "double click here" | "نقر مزدوج" | "doppelklick" => {
            return Some(FastDesktopAction {
                action: "double_click".to_owned(),
                arguments: json!({ "action": "double_click" }),
                reply: "Double-clicked.".to_owned(),
                route_label: "fast-path",
            });
        }
        "right click" | "right click here" | "كليك يمين" | "rechtsklick" => {
            return Some(FastDesktopAction {
                action: "right_click".to_owned(),
                arguments: json!({ "action": "right_click" }),
                reply: "Right-clicked.".to_owned(),
                route_label: "fast-path",
            });
        }
        "maxim"
        | "max"
        | "fullscreen"
        | "full screen"
        | "toggle fullscreen"
        | "maximize video"
        | "maximize the video"
        | "vollbild"
        | "تكبير"
        | "شاشة كاملة" => {
            return Some(if video_focused {
                key_action("f", "Toggling fullscreen.", "fast-path")
            } else {
                hotkey_action(&["win", "up"], "Maximizing the window.", "fast-path")
            });
        }
        "maximize" | "maximize window" | "maximize the window" | "maximieren" => {
            return Some(hotkey_action(
                &["win", "up"],
                "Maximizing the window.",
                "fast-path",
            ));
        }
        "pause"
        | "play"
        | "resume"
        | "the video"
        | "pause video"
        | "pause the video"
        | "play video"
        | "play the video"
        | "stop video"
        | "stop the video"
        | "resume video"
        | "resume the video"
        | "أوقف الفيديو"
        | "شغل الفيديو"
        | "ايقاف الفيديو"
        | "pausieren"
        | "weiter" => {
            return Some(if video_focused {
                key_action("k", "Toggling playback.", "fast-path")
            } else {
                key_action("space", "Toggling playback.", "fast-path")
            });
        }
        "mute" | "unmute" | "mute video" | "unmute video" | "كتم" | "stumm" => {
            return Some(key_action("m", "Toggling mute.", "fast-path"));
        }
        "minimize"
        | "minimise"
        | "minimize window"
        | "minimise window"
        | "minimize the window"
        | "minimieren"
        | "تصغير" => {
            return Some(FastDesktopAction {
                action: "sequence".to_owned(),
                arguments: json!({
                    "action": "sequence",
                    "steps": [
                        { "action": "hotkey", "keys": ["alt", "space"] },
                        { "action": "wait", "ms": 90 },
                        { "action": "key", "key": "n" }
                    ]
                }),
                reply: "Minimizing the window.".to_owned(),
                route_label: "fast-path",
            });
        }
        "new tab"
        | "open new tab"
        | "open a new tab"
        | "تبويب جديد"
        | "افتح تبويب جديد"
        | "neuer tab" => {
            return Some(hotkey_action(
                &["ctrl", "t"],
                "Opened a new tab.",
                "fast-path",
            ));
        }
        "close tab" | "close the tab" | "close this tab" | "أغلق التبويب" | "tab schließen" =>
        {
            return Some(hotkey_action(
                &["ctrl", "w"],
                "Closed the current tab.",
                "fast-path",
            ));
        }
        "new window"
        | "open new window"
        | "open a new window"
        | "نافذة جديدة"
        | "neues fenster" => {
            return Some(hotkey_action(
                &["ctrl", "n"],
                "Opened a new window.",
                "fast-path",
            ));
        }
        "switch window" | "next window" | "alt tab" | "بدل النافذة" | "fenster wechseln" =>
        {
            return Some(hotkey_action(
                &["alt", "tab"],
                "Switched to the previous window.",
                "fast-path",
            ));
        }
        "go back" | "back" | "navigate back" | "رجوع" | "zurück" => {
            return Some(hotkey_action(&["alt", "left"], "Going back.", "fast-path"));
        }
        "go forward" | "forward" | "تقدم" | "vorwärts" => {
            return Some(hotkey_action(
                &["alt", "right"],
                "Going forward.",
                "fast-path",
            ));
        }
        "refresh" | "reload" | "refresh page" | "reload page" | "تحديث" | "aktualisieren" => {
            return Some(key_action("f5", "Refreshing the page.", "fast-path"));
        }
        "copy" | "نسخ" | "kopieren" => {
            return Some(hotkey_action(&["ctrl", "c"], "Copied.", "fast-path"));
        }
        "paste" | "لصق" | "einfügen" => {
            return Some(hotkey_action(&["ctrl", "v"], "Pasted.", "fast-path"));
        }
        "cut" | "قص" | "ausschneiden" => {
            return Some(hotkey_action(&["ctrl", "x"], "Cut.", "fast-path"));
        }
        "undo" | "تراجع" | "rückgängig" => {
            return Some(hotkey_action(&["ctrl", "z"], "Undone.", "fast-path"));
        }
        "redo" | "wiederholen" => {
            return Some(hotkey_action(&["ctrl", "y"], "Redone.", "fast-path"));
        }
        "select all" | "تحديد الكل" | "alles auswählen" => {
            return Some(hotkey_action(
                &["ctrl", "a"],
                "Selected everything.",
                "fast-path",
            ));
        }
        "save" | "حفظ" | "speichern" => {
            return Some(hotkey_action(&["ctrl", "s"], "Saved.", "fast-path"));
        }
        "press enter" | "hit enter" | "enter" => {
            return Some(key_action("return", "Pressed Enter.", "fast-path"));
        }
        "press escape" | "escape" | "esc" => {
            return Some(key_action("escape", "Pressed Escape.", "fast-path"));
        }
        "press tab" => {
            return Some(key_action("tab", "Pressed Tab.", "fast-path"));
        }
        "page down" => {
            return Some(key_action("pagedown", "Paged down.", "fast-path"));
        }
        "page up" => {
            return Some(key_action("pageup", "Paged up.", "fast-path"));
        }
        _ => {}
    }

    let words: Vec<&str> = norm.split_whitespace().collect();

    // 2. Scroll commands (safe guard against click/open or compound multi-clause commands)
    if (!allow_raw_text || !has_multi_clause_words(norm))
        && (words.iter().any(|w| matches!(*w, "scroll" | "سكرول"))
            || matches!(
                norm,
                "page down"
                    | "page up"
                    | "انزل تحت"
                    | "اطلع فوق"
                    | "nach unten scrollen"
                    | "nach oben scrollen"
            ))
    {
        let ticks = if words
            .iter()
            .any(|w| matches!(*w, "more" | "lot" | "far" | "كثيرا"))
        {
            6
        } else {
            3
        };
        if words.iter().any(|w| matches!(*w, "down" | "تحت" | "unten")) {
            return Some(FastDesktopAction {
                action: "scroll".to_owned(),
                arguments: json!({ "action": "scroll", "delta_x": 0, "delta_y": -ticks }),
                reply: "Scrolling down.".to_owned(),
                route_label: "fast-path",
            });
        }
        if words.iter().any(|w| matches!(*w, "up" | "فوق" | "oben")) {
            return Some(FastDesktopAction {
                action: "scroll".to_owned(),
                arguments: json!({ "action": "scroll", "delta_x": 0, "delta_y": ticks }),
                reply: "Scrolling up.".to_owned(),
                route_label: "fast-path",
            });
        }
    }

    // 3. Directional cursor moves (must NOT mention clicking or specific UI targets)
    let mentions_target_ui = words.iter().any(|w| {
        matches!(
            *w,
            "click" | "button" | "icon" | "tab" | "link" | "video" | "window" | "menu"
        )
    });
    if !mentions_target_ui
        && (!allow_raw_text || !has_multi_clause_words(norm))
        && (words.iter().any(|w| {
            matches!(
                *w,
                "move" | "cursor" | "mouse" | "pointer" | "حرك" | "المؤشر" | "maus"
            )
        }))
    {
        if words
            .iter()
            .any(|w| matches!(*w, "center" | "middle" | "وسط" | "منتصف" | "mitte"))
        {
            let cx = (screen_size.0.max(640)) / 2;
            let cy = (screen_size.1.max(480)) / 2;
            return Some(FastDesktopAction {
                action: "move".to_owned(),
                arguments: json!({ "action": "move", "x": cx, "y": cy }),
                reply: "Moving the cursor to the center.".to_owned(),
                route_label: "fast-path",
            });
        }
        let step = extract_pixel_step(&words, 220);
        if words
            .iter()
            .any(|w| matches!(*w, "left" | "يسار" | "links"))
        {
            return Some(FastDesktopAction {
                action: "move".to_owned(),
                arguments: json!({ "action": "move", "dx": -step, "dy": 0 }),
                reply: "Moving the cursor left.".to_owned(),
                route_label: "fast-path",
            });
        }
        if words
            .iter()
            .any(|w| matches!(*w, "right" | "يمين" | "rechts"))
        {
            return Some(FastDesktopAction {
                action: "move".to_owned(),
                arguments: json!({ "action": "move", "dx": step, "dy": 0 }),
                reply: "Moving the cursor right.".to_owned(),
                route_label: "fast-path",
            });
        }
        if words.iter().any(|w| matches!(*w, "up" | "فوق" | "oben")) {
            return Some(FastDesktopAction {
                action: "move".to_owned(),
                arguments: json!({ "action": "move", "dx": 0, "dy": -step }),
                reply: "Moving the cursor up.".to_owned(),
                route_label: "fast-path",
            });
        }
        if words.iter().any(|w| matches!(*w, "down" | "تحت" | "unten")) {
            return Some(FastDesktopAction {
                action: "move".to_owned(),
                arguments: json!({ "action": "move", "dx": 0, "dy": step }),
                reply: "Moving the cursor down.".to_owned(),
                route_label: "fast-path",
            });
        }
    }

    // 4. Direct app & site opening
    if let Some(target) = norm
        .strip_prefix("open ")
        .or_else(|| norm.strip_prefix("launch "))
        .or_else(|| norm.strip_prefix("افتح "))
        .or_else(|| norm.strip_prefix("öffne "))
    {
        let clean_target = target.strip_prefix("the ").unwrap_or(target).trim();
        let site = match clean_target {
            "youtube" | "يوتيوب" => Some(("https://www.youtube.com", "Opening YouTube.")),
            "google" | "جوجل" => Some(("https://www.google.com", "Opening Google.")),
            "github" => Some(("https://github.com", "Opening GitHub.")),
            "gmail" => Some(("https://mail.google.com", "Opening Gmail.")),
            "email" | "my email" | "email provider" | "mail" => Some((
                "https://mail.google.com",
                "Opening Gmail. Say \"open outlook\" or \"open proton\" for another provider.",
            )),
            "outlook" | "hotmail" => Some(("https://outlook.office.com", "Opening Outlook.")),
            "proton" | "proton mail" | "protonmail" => {
                Some(("https://mail.proton.me", "Opening Proton Mail."))
            }
            "yahoo" | "yahoo mail" => Some(("https://mail.yahoo.com", "Opening Yahoo Mail.")),
            "icloud mail" => Some(("https://www.icloud.com/mail", "Opening iCloud Mail.")),
            "reddit" => Some(("https://www.reddit.com", "Opening Reddit.")),
            "wikipedia" => Some(("https://www.wikipedia.org", "Opening Wikipedia.")),
            "chatgpt" => Some(("https://chatgpt.com", "Opening ChatGPT.")),
            _ => None,
        };
        if let Some((url, reply)) = site {
            return Some(FastDesktopAction {
                action: "open_url".to_owned(),
                arguments: json!({ "action": "open_url", "url": url, "new_window": true }),
                reply: reply.to_owned(),
                route_label: "fast-path",
            });
        }
        let app = match clean_target {
            "explorer" | "file explorer" => Some(("explorer", "Opening File Explorer.")),
            "edge" | "microsoft edge" => Some(("edge", "Opening Microsoft Edge.")),
            "chrome" | "google chrome" => Some(("chrome", "Opening Chrome.")),
            "notepad" => Some(("notepad", "Opening Notepad.")),
            "calc" | "calculator" => Some(("calc", "Opening Calculator.")),
            "terminal" | "windows terminal" => Some(("terminal", "Opening Terminal.")),
            "code" | "vscode" | "vs code" => Some(("code", "Opening VS Code.")),
            "paint" | "mspaint" => Some(("paint", "Opening Paint.")),
            _ => None,
        };
        if let Some((app_id, reply)) = app {
            return Some(FastDesktopAction {
                action: "open_app".to_owned(),
                arguments: json!({ "action": "open_app", "app": app_id, "new_window": true }),
                reply: reply.to_owned(),
                route_label: "fast-path",
            });
        }
    }

    // 5. Direct web search
    if let Some(query) = norm
        .strip_prefix("search google for ")
        .or_else(|| norm.strip_prefix("search on google for "))
        .or_else(|| norm.strip_prefix("search for "))
        .or_else(|| norm.strip_prefix("google "))
    {
        let trimmed = query.trim();
        if !trimmed.is_empty() && !mentions_target_ui {
            let url = format!(
                "https://www.google.com/search?q={}",
                percent_encode_query(trimmed)
            );
            return Some(FastDesktopAction {
                action: "open_url".to_owned(),
                arguments: json!({ "action": "open_url", "url": url, "new_window": true }),
                reply: format!("Searching Google for \"{trimmed}\"."),
                route_label: "fast-path",
            });
        }
    }

    None
}

/// Maps a high-confidence `gemini-decision-2` intent key to a `ComputerTool` command.
#[must_use]
pub fn map_decision_intent(
    intent: &str,
    focused_window: Option<&str>,
    screen_size: (i32, i32),
) -> Option<FastDesktopAction> {
    let video_focused = is_video_window(focused_window);
    match intent {
        "play_pause_media" => Some(key_action(
            if video_focused { "k" } else { "space" },
            "Toggling playback.",
            "decision-2",
        )),
        "fullscreen_toggle" => Some(if video_focused {
            key_action("f", "Toggling fullscreen.", "decision-2")
        } else {
            hotkey_action(&["win", "up"], "Maximizing the window.", "decision-2")
        }),
        "mute_toggle" => Some(key_action("m", "Toggling mute.", "decision-2")),
        "minimize_window" => Some(FastDesktopAction {
            action: "sequence".to_owned(),
            arguments: json!({
                "action": "sequence",
                "steps": [
                    { "action": "hotkey", "keys": ["alt", "space"] },
                    { "action": "wait", "ms": 90 },
                    { "action": "key", "key": "n" }
                ]
            }),
            reply: "Minimizing the window.".to_owned(),
            route_label: "decision-2",
        }),
        "maximize_window" => Some(hotkey_action(
            &["win", "up"],
            "Maximizing the window.",
            "decision-2",
        )),
        "new_tab" => Some(hotkey_action(
            &["ctrl", "t"],
            "Opened a new tab.",
            "decision-2",
        )),
        "close_tab" => Some(hotkey_action(
            &["ctrl", "w"],
            "Closed the current tab.",
            "decision-2",
        )),
        "new_window" => Some(hotkey_action(
            &["ctrl", "n"],
            "Opened a new window.",
            "decision-2",
        )),
        "switch_window" => Some(hotkey_action(
            &["alt", "tab"],
            "Switched windows.",
            "decision-2",
        )),
        "go_back" => Some(hotkey_action(&["alt", "left"], "Going back.", "decision-2")),
        "refresh_page" => Some(key_action("f5", "Refreshing the page.", "decision-2")),
        "scroll_down" => Some(FastDesktopAction {
            action: "scroll".to_owned(),
            arguments: json!({ "action": "scroll", "delta_x": 0, "delta_y": -3 }),
            reply: "Scrolling down.".to_owned(),
            route_label: "decision-2",
        }),
        "scroll_up" => Some(FastDesktopAction {
            action: "scroll".to_owned(),
            arguments: json!({ "action": "scroll", "delta_x": 0, "delta_y": 3 }),
            reply: "Scrolling up.".to_owned(),
            route_label: "decision-2",
        }),
        "move_center" => Some(FastDesktopAction {
            action: "move".to_owned(),
            arguments: json!({
                "action": "move",
                "x": (screen_size.0.max(640)) / 2,
                "y": (screen_size.1.max(480)) / 2
            }),
            reply: "Moving the cursor to the center.".to_owned(),
            route_label: "decision-2",
        }),
        "move_left" => Some(FastDesktopAction {
            action: "move".to_owned(),
            arguments: json!({ "action": "move", "dx": -220, "dy": 0 }),
            reply: "Moving the cursor left.".to_owned(),
            route_label: "decision-2",
        }),
        "move_right" => Some(FastDesktopAction {
            action: "move".to_owned(),
            arguments: json!({ "action": "move", "dx": 220, "dy": 0 }),
            reply: "Moving the cursor right.".to_owned(),
            route_label: "decision-2",
        }),
        "move_up" => Some(FastDesktopAction {
            action: "move".to_owned(),
            arguments: json!({ "action": "move", "dx": 0, "dy": -220 }),
            reply: "Moving the cursor up.".to_owned(),
            route_label: "decision-2",
        }),
        "move_down" => Some(FastDesktopAction {
            action: "move".to_owned(),
            arguments: json!({ "action": "move", "dx": 0, "dy": 220 }),
            reply: "Moving the cursor down.".to_owned(),
            route_label: "decision-2",
        }),
        _ => None,
    }
}

/// Fast local heuristic determining whether a turn likely needs a fresh screenshot on Turn 1.
#[must_use]
pub fn needs_speculative_screenshot(user_text: &str) -> bool {
    let lower = user_text.to_ascii_lowercase();
    let cues = [
        "what do you see",
        "what are you seeing",
        "on my screen",
        "on the screen",
        "look at",
        "screenshot",
        "click ",
        "third video",
        "first video",
        "second video",
        "top right",
        "top left",
        "bottom left",
        "bottom right",
        "button",
        "what's open",
        "شوف",
        "الشاشة",
        "was siehst du",
        "bildschirm",
    ];
    cues.iter().any(|c| lower.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_command_matches_media_window_navigation_cursor_and_apps() {
        let max_yt =
            match_fast_command("maxim", Some("Video - YouTube - Edge"), (1920, 1080)).unwrap();
        assert_eq!(max_yt.action, "key");
        assert_eq!(max_yt.arguments["key"], "f");
        assert_eq!(max_yt.route_label, "fast-path");

        let max_gen = match_fast_command("maxim", Some("Explorer"), (1920, 1080)).unwrap();
        assert_eq!(max_gen.action, "hotkey");
        assert_eq!(max_gen.arguments["keys"], json!(["win", "up"]));

        let pause_yt = match_fast_command("The video.", Some("YouTube"), (1920, 1080)).unwrap();
        assert_eq!(pause_yt.arguments["key"], "k");

        let min_win = match_fast_command("minimize", None, (1920, 1080)).unwrap();
        assert_eq!(min_win.action, "sequence");

        let scroll = match_fast_command("scroll down", None, (1920, 1080)).unwrap();
        assert_eq!(scroll.action, "scroll");
        assert_eq!(scroll.arguments["delta_y"], -3);

        let move_left = match_fast_command("move mouse left 150", None, (1920, 1080)).unwrap();
        assert_eq!(move_left.action, "move");
        assert_eq!(move_left.arguments["dx"], -150);

        let move_center =
            match_fast_command("move cursor to the center", None, (1920, 1080)).unwrap();
        assert_eq!(move_center.arguments["x"], 960);
        assert_eq!(move_center.arguments["y"], 540);

        let arabic_tab = match_fast_command("تبويب جديد", None, (1920, 1080)).unwrap();
        assert_eq!(arabic_tab.arguments["keys"], json!(["ctrl", "t"]));

        let german_vol = match_fast_command("Vollbild", Some("YouTube"), (1920, 1080)).unwrap();
        assert_eq!(german_vol.arguments["key"], "f");

        let search =
            match_fast_command("search google for rust async", None, (1920, 1080)).unwrap();
        assert_eq!(search.action, "open_url");
        assert_eq!(
            search.arguments["url"],
            "https://www.google.com/search?q=rust+async"
        );

        // Complex/conversational sentences must NOT be hijacked.
        assert!(match_fast_command("Do you hear me?", None, (1920, 1080)).is_none());
        assert!(
            match_fast_command("Is the video on make stop?", Some("YouTube"), (1920, 1080))
                .is_none()
        );
        assert!(
            match_fast_command("Click on the third video from the top.", None, (1920, 1080))
                .is_none()
        );
    }

    #[test]
    fn decision_intent_and_speculative_screenshot_work() {
        let mapped =
            map_decision_intent("play_pause_media", Some("YouTube"), (1920, 1080)).unwrap();
        assert_eq!(mapped.route_label, "decision-2");
        assert_eq!(mapped.arguments["key"], "k");

        assert!(needs_speculative_screenshot(
            "Click the third video on the screen"
        ));
        assert!(needs_speculative_screenshot("What do you see right now?"));
        assert!(!needs_speculative_screenshot("Do you hear me?"));

        assert!(!needs_window_context("scroll down"));
        assert!(!needs_window_context("move mouse left 150"));
        assert!(!needs_window_context("new tab"));
        assert!(!needs_window_context("open youtube"));
        assert!(needs_window_context("maxim"));
        assert!(needs_window_context("pause"));
        assert!(needs_window_context("move cursor to the center"));
        assert!(!needs_window_context(
            "please move mouse left 200 and click"
        ));
        assert!(needs_window_context(
            "maximize the window then pause the video"
        ));
    }

    #[test]
    fn fast_command_handles_fillers_clicks_typing_and_compound_sentences() {
        let polite =
            match_fast_command("can you please move mouse left 200", None, (1920, 1080)).unwrap();
        assert_eq!(polite.action, "move");
        assert_eq!(polite.arguments["dx"], -200);

        let dbl = match_fast_command("double click", None, (1920, 1080)).unwrap();
        assert_eq!(dbl.action, "double_click");
        assert!(dbl.arguments.get("x").is_none());

        let typed = match_fast_command("Please type Hello World", None, (1920, 1080)).unwrap();
        assert_eq!(typed.action, "type_text");
        assert_eq!(typed.arguments["text"], "Hello World");

        let seq1 = match_fast_command("move mouse left 200 and click", None, (1920, 1080)).unwrap();
        assert_eq!(seq1.action, "sequence");
        let steps1 = seq1.arguments["steps"].as_array().unwrap();
        assert_eq!(steps1[0]["action"], "move");
        assert_eq!(steps1[0]["dx"], -200);
        assert_eq!(steps1[1]["action"], "wait");
        assert_eq!(steps1[2]["action"], "click");

        let seq2 =
            match_fast_command("open a new tab and scroll down", None, (1920, 1080)).unwrap();
        assert_eq!(seq2.action, "sequence");
        assert_eq!(seq2.arguments["steps"][0]["keys"], json!(["ctrl", "t"]));
        assert_eq!(seq2.arguments["steps"][2]["action"], "scroll");

        let seq3 = match_fast_command(
            "maximize the window then pause the video",
            Some("Video - YouTube"),
            (1920, 1080),
        )
        .unwrap();
        assert_eq!(seq3.action, "sequence");
        assert_eq!(seq3.arguments["steps"][0]["keys"], json!(["win", "up"]));
        assert_eq!(seq3.arguments["steps"][2]["key"], "k");
    }

    #[test]
    fn fast_command_matches_email_targets() {
        let generic = match_fast_command("open my email", None, (1920, 1080)).unwrap();
        assert_eq!(generic.action, "open_url");
        assert_eq!(generic.arguments["url"], "https://mail.google.com");
        assert!(generic.reply.contains("open outlook"));
        assert!(generic.reply.contains("open proton"));

        let gmail = match_fast_command("open gmail", None, (1920, 1080)).unwrap();
        assert_eq!(gmail.arguments["url"], "https://mail.google.com");
        assert_eq!(gmail.reply, "Opening Gmail.");

        let outlook = match_fast_command("open outlook", None, (1920, 1080)).unwrap();
        assert_eq!(outlook.arguments["url"], "https://outlook.office.com");

        let proton = match_fast_command("open proton mail", None, (1920, 1080)).unwrap();
        assert_eq!(proton.arguments["url"], "https://mail.proton.me");
    }
}
