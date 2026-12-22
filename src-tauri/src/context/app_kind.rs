//! Guessing what kind of app a window belongs to.

use crate::context::AppKind;

/// Guesses the app family from its process name and window title.
pub fn app_kind(process: &str, title: &str) -> AppKind {
    let trimmed = process.trim();
    let file_name = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed);
    let lower = file_name.to_lowercase();
    let name = lower.strip_suffix(".exe").unwrap_or(&lower);
    match name {
        "code" | "cursor" | "devenv" | "idea64" | "pycharm64" | "webstorm64"
        | "rustrover64" | "sublime_text" | "windowsterminal" => AppKind::Code,
        "discord" | "slack" | "ms-teams" | "whatsapp" | "telegram" => AppKind::Chat,
        "outlook" | "olk" | "thunderbird" => AppKind::Email,
        "chrome" | "msedge" | "firefox" | "brave" => {
            let lower_title = title.to_lowercase();
            if lower_title.contains("gmail") || lower_title.contains("outlook") {
                AppKind::Email
            } else {
                AppKind::Prose
            }
        }
        _ => AppKind::Prose,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_code_editors() {
        for process in [
            "Code.exe",
            "Cursor.exe",
            "devenv.exe",
            "idea64.exe",
            "pycharm64.exe",
            "webstorm64.exe",
            "rustrover64.exe",
            "sublime_text.exe",
            "WindowsTerminal.exe",
            "code.EXE",
        ] {
            assert_eq!(app_kind(process, "anything"), AppKind::Code);
        }
    }

    #[test]
    fn recognises_chat_apps() {
        for process in [
            "Discord.exe",
            "slack.exe",
            "ms-teams.exe",
            "WhatsApp.exe",
            "Telegram.exe",
            "SLACK.EXE",
        ] {
            assert_eq!(app_kind(process, "anything"), AppKind::Chat);
        }
    }

    #[test]
    fn recognises_email_apps() {
        for process in ["OUTLOOK.EXE", "olk.exe", "thunderbird.exe", "Thunderbird.exe"] {
            assert_eq!(app_kind(process, "anything"), AppKind::Email);
        }
    }

    #[test]
    fn browsers_use_the_title_to_choose_email_or_prose() {
        assert_eq!(app_kind("chrome.exe", "Inbox - Gmail"), AppKind::Email);
        assert_eq!(app_kind("MSEDGE.EXE", "OUTLOOK"), AppKind::Email);
        assert_eq!(app_kind("firefox.exe", "Rust documentation"), AppKind::Prose);
        assert_eq!(app_kind("brave.exe", "Gmail"), AppKind::Email);
        assert_eq!(app_kind("brave", "Search"), AppKind::Prose);
    }

    #[test]
    fn defaults_to_prose() {
        assert_eq!(app_kind("notepad.exe", "Gmail"), AppKind::Prose);
        assert_eq!(app_kind("unknown.exe", "Outlook"), AppKind::Prose);
    }
}
