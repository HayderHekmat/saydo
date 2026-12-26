//! Deterministic desktop-control safety policy: sensitive-window redaction,
//! single-app confinement, and risk classification for human-in-the-loop approval.

use serde::{Deserialize, Serialize};

/// Executable stems (lowercase, without `.exe`) that Saydo never observes or automates:
/// password managers, authenticators, OS credential prompts, and Saydo itself.
pub const DENIED_DESKTOP_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "bitwarden desktop",
    "keepass",
    "keepassxc",
    "dashlane",
    "enpass",
    "lastpass",
    "roboform",
    "nordpass",
    "protonpass",
    "proton pass",
    "keeper",
    "keeperpasswordmanager",
    "authy desktop",
    "winauth",
    "credentialuibroker",
    "saydo",
];

/// Case-insensitive window title substrings that mark a window as sensitive/denied.
pub const DENIED_WINDOW_TOKENS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "dashlane",
    "enpass",
    "lastpass",
    "roboform",
    "nordpass",
    "proton pass",
    "protonpass",
    "keeper password",
    "authy",
    "winauth",
    "credential manager",
    "windows security",
    "saydo — ",
    "saydo - ",
];

const MAIL_APPS: &[&str] = &[
    "outlook",
    "olk",
    "hxoutlook",
    "thunderbird",
    "proton mail",
    "mailbird",
    "em client",
    "spark",
];

const MESSENGER_APPS: &[&str] = &[
    "slack",
    "teams",
    "ms-teams",
    "discord",
    "whatsapp",
    "telegram",
    "signal",
    "messenger",
    "skype",
    "zoom",
    "element",
    "viber",
    "line",
    "wechat",
    "mattermost",
    "zulip",
    "beeper",
    "webex",
];

const FILE_MANAGER_APPS: &[&str] = &[
    "explorer",
    "totalcmd",
    "totalcmd64",
    "files",
    "dopus",
    "onecommander",
    "freecommander",
    "xyplorer",
    "doublecmd",
];

const TERMINAL_APPS: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "windowsterminal",
    "wt",
    "conhost",
    "openconsole",
    "wsl",
    "bash",
    "mintty",
    "alacritty",
    "wezterm",
    "hyper",
    "tabby",
    "warp",
    "kitty",
    "putty",
    "git-bash",
];

const BROWSER_APPS: &[&str] = &[
    "chrome",
    "msedge",
    "edge",
    "firefox",
    "brave",
    "opera",
    "vivaldi",
    "arc",
    "chromium",
    "librewolf",
    "waterfox",
    "zen",
    "floorp",
    "thorium",
    "duckduckgo",
];

const RISKY_LAUNCH_NAMES: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "regedit",
    "reg",
    "msiexec",
    "rundll32",
    "mshta",
    "wscript",
    "cscript",
    "certutil",
    "bitsadmin",
    "diskpart",
    "format",
    "shutdown",
    "taskkill",
    "schtasks",
    "wmic",
    "bcdedit",
];

const PAYMENT_KEYWORDS: &[&str] = &[
    "pay now",
    "place order",
    "complete purchase",
    "confirm payment",
    "buy now",
    "checkout",
    "transfer funds",
    "wire transfer",
];

const DELETE_KEYWORDS: &[&str] = &[
    "delete permanently",
    "permanently delete",
    "empty recycle bin",
    "empty trash",
    "erase all",
    "wipe",
    "destroy",
    "remove permanently",
];

const SECRET_KEYWORDS: &[&str] = &[
    "password",
    "passcode",
    "pin code",
    "otp",
    "2fa",
    "verification code",
    "secret key",
    "api key",
    "card number",
    "cvv",
    "security code",
];

/// Risk classification assigned deterministically to a desktop control action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopRiskClass {
    /// Harmless navigation, observation, or non-destructive UI interaction.
    Safe,
    /// Sends an email, chat message, or form submission.
    Send,
    /// Permanently deletes files or records.
    Delete,
    /// Initiates a payment, purchase, or financial transfer.
    Pay,
    /// Executes a command in a terminal or launches a privileged/script interpreter.
    Run,
    /// Interacts with a password, PIN, OTP, or payment-card field.
    Secret,
}

impl DesktopRiskClass {
    /// Short machine-readable label used in consent cards and receipts.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Send => "send",
            Self::Delete => "delete",
            Self::Pay => "pay",
            Self::Run => "run",
            Self::Secret => "secret",
        }
    }
}

/// Snapshot of the target window and action parameters inspected by `DesktopPolicy`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopActionContext {
    /// Logical action name (`click`, `key`, `hotkey`, `type_text`, `open_app`, `focus_window`, ...).
    pub action: String,
    /// Foreground or targeted application executable/display name.
    pub app_name: String,
    /// Foreground or targeted window title.
    pub window_title: String,
    /// Optional target UI control label (from accessibility tree or explicit hint).
    pub target_label: Option<String>,
    /// Key or hotkey sequence (lowercase normalized, e.g. `["ctrl", "enter"]` or `["delete"]`).
    pub keys: Vec<String>,
    /// Optional text being typed or app/URL being opened.
    pub text: Option<String>,
}

/// Outcome of evaluating a desktop control action against `DesktopPolicy`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopVerdict {
    /// Action may proceed without pausing.
    Allow,
    /// Action requires explicit human "Allow once" confirmation.
    Confirm {
        class: DesktopRiskClass,
        /// Short category + cause shown on the consent card.
        what: String,
        /// Immutable host-generated deed description naming the exact action and target.
        deed: String,
    },
    /// Action is unconditionally forbidden (e.g., password manager or outside allowed app scope).
    Deny(String),
}

/// Normalize an executable/app name to lowercase without trailing `.exe`.
fn normalize_app_stem(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let base = lower
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(lower.as_str())
        .trim();
    base.strip_suffix(".exe").unwrap_or(base).to_owned()
}

/// Returns `true` if `app_name` or `window_title` matches a built-in sensitive window.
#[must_use]
pub fn is_denied_desktop_window(app_name: &str, window_title: &str) -> bool {
    let app_stem = normalize_app_stem(app_name);
    if !app_stem.is_empty() && DENIED_DESKTOP_APPS.contains(&app_stem.as_str()) {
        return true;
    }

    let title_lower = window_title.trim().to_ascii_lowercase();
    !title_lower.is_empty()
        && DENIED_WINDOW_TOKENS
            .iter()
            .any(|tok| title_lower.contains(tok))
}

fn app_in(app_stem: &str, list: &[&str]) -> bool {
    !app_stem.is_empty()
        && list
            .iter()
            .any(|entry| *entry == app_stem || app_stem.contains(entry))
}

fn any_key(keys: &[String], candidates: &[&str]) -> bool {
    keys.iter()
        .any(|k| candidates.iter().any(|c| k.eq_ignore_ascii_case(c)))
}

/// Deterministically classifies a desktop control action against sensitive-app deny lists,
/// optional single-app confinement (`allowed_apps`), and high-impact UI heuristics.
#[must_use]
pub fn evaluate_desktop_action(
    ctx: &DesktopActionContext,
    allowed_apps: &[String],
) -> DesktopVerdict {
    if is_denied_desktop_window(&ctx.app_name, &ctx.window_title) {
        return DesktopVerdict::Deny(format!(
            "desktop interaction with sensitive window `{}` (`{}`) is blocked by Sentinel",
            ctx.window_title, ctx.app_name
        ));
    }

    // If the operator pinned desktop control to specific app(s), deny everything else.
    if !allowed_apps.is_empty() {
        let permitted = if ctx.action == "open_app" {
            let req_stem = ctx
                .text
                .as_deref()
                .map(normalize_app_stem)
                .unwrap_or_default();
            allowed_apps.iter().any(|a| {
                let needle = normalize_app_stem(a);
                !needle.is_empty() && req_stem == needle
            })
        } else if ctx.action == "open_url" {
            allowed_apps.iter().any(|a| {
                let needle = normalize_app_stem(a);
                app_in(&needle, BROWSER_APPS)
            })
        } else {
            let app_stem = normalize_app_stem(&ctx.app_name);
            let title_lower = ctx.window_title.to_ascii_lowercase();
            allowed_apps.iter().any(|a| {
                let needle = normalize_app_stem(a);
                !needle.is_empty() && (app_stem == needle || title_lower.contains(&needle))
            })
        };
        if !permitted {
            return DesktopVerdict::Deny(format!(
                "desktop action `{}` outside allowed app scope ({}) targeting `{}` (`{}`)",
                ctx.action,
                allowed_apps.join(", "),
                ctx.text.as_deref().unwrap_or(&ctx.app_name),
                ctx.window_title
            ));
        }
    }

    let app_stem = normalize_app_stem(&ctx.app_name);
    let app_display = if ctx.app_name.trim().is_empty() {
        if ctx.window_title.trim().is_empty() {
            "active window"
        } else {
            ctx.window_title.as_str()
        }
    } else {
        ctx.app_name.as_str()
    };

    // 1. Launching risky interpreters/system tools via `open_app`.
    if ctx.action == "open_app"
        && let Some(app_req) = ctx.text.as_deref()
    {
        let req_stem = normalize_app_stem(app_req);
        if is_denied_desktop_window(app_req, app_req) {
            return DesktopVerdict::Deny(format!(
                "launching sensitive app `{app_req}` is blocked by Sentinel"
            ));
        }
        if RISKY_LAUNCH_NAMES.iter().any(|r| *r == req_stem) {
            return DesktopVerdict::Confirm {
                class: DesktopRiskClass::Run,
                what: format!("desktop.run ({req_stem})"),
                deed: format!("Open system/shell app `{app_req}`"),
            };
        }
    }

    // 2. Password / secret field interaction (by control label or window title).
    let label_lower = ctx
        .target_label
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !label_lower.is_empty() && SECRET_KEYWORDS.iter().any(|k| label_lower.contains(k)) {
        return DesktopVerdict::Confirm {
            class: DesktopRiskClass::Secret,
            what: "desktop.secret".to_owned(),
            deed: format!(
                "{} on sensitive field `{}` in {app_display}",
                ctx.action,
                ctx.target_label.as_deref().unwrap_or("field")
            ),
        };
    }

    // 3. Payment / checkout / destructive button labels.
    if !label_lower.is_empty() {
        if PAYMENT_KEYWORDS.iter().any(|k| label_lower.contains(k)) {
            return DesktopVerdict::Confirm {
                class: DesktopRiskClass::Pay,
                what: "desktop.pay".to_owned(),
                deed: format!(
                    "Click `{}` in {app_display}",
                    ctx.target_label.as_deref().unwrap_or("button")
                ),
            };
        }
        if DELETE_KEYWORDS.iter().any(|k| label_lower.contains(k)) {
            return DesktopVerdict::Confirm {
                class: DesktopRiskClass::Delete,
                what: "desktop.delete".to_owned(),
                deed: format!(
                    "Click `{}` in {app_display}",
                    ctx.target_label.as_deref().unwrap_or("button")
                ),
            };
        }
    }

    let is_enter = any_key(&ctx.keys, &["enter", "return"]);
    let is_delete = any_key(&ctx.keys, &["delete", "del"]);
    let has_ctrl = any_key(&ctx.keys, &["ctrl", "control"]);
    let has_shift = any_key(&ctx.keys, &["shift"]);
    let has_alt = any_key(&ctx.keys, &["alt", "option"]);
    let is_paste = has_ctrl && any_key(&ctx.keys, &["v"]);
    let types_newline = ctx
        .text
        .as_deref()
        .is_some_and(|t| t.contains('\n') || t.contains('\r'));

    // 4. Terminals: Enter, newline typing, or paste executes commands.
    if app_in(&app_stem, TERMINAL_APPS) && (is_enter || is_paste || types_newline) {
        return DesktopVerdict::Confirm {
            class: DesktopRiskClass::Run,
            what: "desktop.run".to_owned(),
            deed: format!("Execute/paste command in terminal `{app_display}`"),
        };
    }

    // 5. File managers: Delete or Shift+Delete removes files.
    if app_in(&app_stem, FILE_MANAGER_APPS) && is_delete {
        return DesktopVerdict::Confirm {
            class: DesktopRiskClass::Delete,
            what: if has_shift {
                "desktop.delete (Shift+Delete)".to_owned()
            } else {
                "desktop.delete".to_owned()
            },
            deed: format!(
                "Press {} in `{app_display}`",
                if has_shift { "Shift+Delete" } else { "Delete" }
            ),
        };
    }

    // 6. Mail apps: Ctrl+Enter or Alt+S sends mail.
    if app_in(&app_stem, MAIL_APPS)
        && ((has_ctrl && is_enter) || (has_alt && any_key(&ctx.keys, &["s"])))
    {
        return DesktopVerdict::Confirm {
            class: DesktopRiskClass::Send,
            what: "desktop.send".to_owned(),
            deed: format!("Send message via hotkey in `{app_display}`"),
        };
    }

    // 7. Messengers: bare Enter (without Shift) or newline sends a message.
    if app_in(&app_stem, MESSENGER_APPS) && ((is_enter && !has_shift) || types_newline) {
        return DesktopVerdict::Confirm {
            class: DesktopRiskClass::Send,
            what: "desktop.send".to_owned(),
            deed: format!("Send message in `{app_display}`"),
        };
    }

    DesktopVerdict::Allow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_managers_and_saydo_are_denied() {
        assert!(is_denied_desktop_window("1Password.exe", "Vault"));
        assert!(is_denied_desktop_window("bitwarden.exe", "Bitwarden"));
        assert!(is_denied_desktop_window("chrome.exe", "Saydo — Team Room"));
        assert!(is_denied_desktop_window(
            "msedge.exe",
            "Saydo - Work - Microsoft Edge"
        ));
        assert!(is_denied_desktop_window("saydo.exe", "Saydo"));
        assert!(!is_denied_desktop_window("notepad.exe", "notes.txt"));
    }

    #[test]
    fn app_scope_blocks_other_windows() {
        let ctx = DesktopActionContext {
            action: "click".to_owned(),
            app_name: "chrome.exe".to_owned(),
            window_title: "Inbox".to_owned(),
            ..Default::default()
        };
        let verdict = evaluate_desktop_action(&ctx, &["excel".to_owned()]);
        assert!(matches!(verdict, DesktopVerdict::Deny(_)));

        let ok_ctx = DesktopActionContext {
            action: "click".to_owned(),
            app_name: "EXCEL.EXE".to_owned(),
            window_title: "Budget.xlsx".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            evaluate_desktop_action(&ok_ctx, &["excel".to_owned()]),
            DesktopVerdict::Allow
        );

        // open_app and open_url must also respect allowed_apps even when an allowed app is focused.
        let launch_other = DesktopActionContext {
            action: "open_app".to_owned(),
            app_name: "notepad.exe".to_owned(),
            window_title: "notes.txt".to_owned(),
            text: Some("chrome".to_owned()),
            ..Default::default()
        };
        assert!(matches!(
            evaluate_desktop_action(&launch_other, &["notepad".to_owned()]),
            DesktopVerdict::Deny(_)
        ));
        let open_url_blocked = DesktopActionContext {
            action: "open_url".to_owned(),
            app_name: "notepad.exe".to_owned(),
            window_title: "notes.txt".to_owned(),
            text: Some("https://example.com".to_owned()),
            ..Default::default()
        };
        assert!(matches!(
            evaluate_desktop_action(&open_url_blocked, &["notepad".to_owned()]),
            DesktopVerdict::Deny(_)
        ));
        assert_eq!(
            evaluate_desktop_action(&open_url_blocked, &["msedge".to_owned()]),
            DesktopVerdict::Allow
        );
    }

    #[test]
    fn classifies_terminal_mail_messenger_and_delete_holds() {
        let term = DesktopActionContext {
            action: "key".to_owned(),
            app_name: "WindowsTerminal.exe".to_owned(),
            window_title: "PowerShell".to_owned(),
            keys: vec!["enter".to_owned()],
            ..Default::default()
        };
        assert!(matches!(
            evaluate_desktop_action(&term, &[]),
            DesktopVerdict::Confirm {
                class: DesktopRiskClass::Run,
                ..
            }
        ));

        let slack = DesktopActionContext {
            action: "key".to_owned(),
            app_name: "slack.exe".to_owned(),
            window_title: "#general".to_owned(),
            keys: vec!["enter".to_owned()],
            ..Default::default()
        };
        assert!(matches!(
            evaluate_desktop_action(&slack, &[]),
            DesktopVerdict::Confirm {
                class: DesktopRiskClass::Send,
                ..
            }
        ));

        // Shift+Enter in Slack only inserts a newline and is safe.
        let slack_newline = DesktopActionContext {
            keys: vec!["shift".to_owned(), "enter".to_owned()],
            ..slack
        };
        assert_eq!(
            evaluate_desktop_action(&slack_newline, &[]),
            DesktopVerdict::Allow
        );

        let explorer_del = DesktopActionContext {
            action: "hotkey".to_owned(),
            app_name: "explorer.exe".to_owned(),
            window_title: "Invoices".to_owned(),
            keys: vec!["shift".to_owned(), "delete".to_owned()],
            ..Default::default()
        };
        assert!(matches!(
            evaluate_desktop_action(&explorer_del, &[]),
            DesktopVerdict::Confirm {
                class: DesktopRiskClass::Delete,
                ..
            }
        ));

        let pay_btn = DesktopActionContext {
            action: "click_element".to_owned(),
            app_name: "msedge.exe".to_owned(),
            window_title: "Store".to_owned(),
            target_label: Some("Place Order".to_owned()),
            ..Default::default()
        };
        assert!(matches!(
            evaluate_desktop_action(&pay_btn, &[]),
            DesktopVerdict::Confirm {
                class: DesktopRiskClass::Pay,
                ..
            }
        ));
    }
}
