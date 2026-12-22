//! What the focused window shows: read at key down, reduced to terms, and
//! kept in memory only.

pub mod app_kind;
pub mod terms;
#[cfg(windows)]
pub mod uia;

use std::thread;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::watch;

use crate::insert::Target;
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AppKind {
    Code,
    Chat,
    Email,
    Prose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ok,
    Off,
    AppBlocked,
    Password,
    Elevated,
    Unreadable,
}

/// Where a piece of screen text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The focused element. `caret` is a byte offset into the text.
    Focused { caret: Option<usize> },
    Title,
    Window,
}

/// Raw screen text. Deliberately not `Debug`, so it can't be logged by accident.
pub struct Snippet {
    pub source: Source,
    pub text: String,
}

/// Identity of a UI Automation element, for noticing that focus moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementId {
    pub runtime_id: Vec<i32>,
    pub is_edit: bool,
}

pub struct RawRead {
    pub status: Status,
    pub snippets: Vec<Snippet>,
    pub focus: Option<ElementId>,
    pub elapsed_ms: u64,
}

/// One dictation's screen reading, after the raw text has been dropped.
#[derive(Clone)]
pub struct Capture {
    pub status: Status,
    pub app_kind: AppKind,
    pub process_name: String,
    /// Best first.
    pub terms: Vec<String>,
    pub focus: Option<ElementId>,
    pub elapsed_ms: u64,
}

/// What the "What it saw" panel shows.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextView {
    pub status: Status,
    pub app_kind: AppKind,
    pub process_name: String,
    pub terms: Vec<String>,
    /// How many of `terms`, from the front, were given to Whisper.
    pub prompt_terms: usize,
    pub elapsed_ms: u64,
}

pub const READ_BUDGET: Duration = Duration::from_millis(150);
pub const STOP_WAIT: Duration = Duration::from_millis(150);
const RETRY_AFTER: Duration = Duration::from_millis(400);
const SPARSE_CHARS: usize = 200;
const MAX_TERMS: usize = 300;
pub type CaptureRx = tokio::sync::watch::Receiver<Option<Capture>>;

fn precheck(target: &Target, settings: &Settings) -> Option<Status> {
    if !settings.screen_reading {
        return Some(Status::Off);
    }
    let process = target.process_name.trim();
    if settings
        .blocked_apps
        .iter()
        .any(|blocked| blocked.trim().eq_ignore_ascii_case(process))
    {
        return Some(Status::AppBlocked);
    }
    if target.elevated {
        return Some(Status::Elevated);
    }
    None
}

pub fn start(target: &Target, settings: &Settings) -> CaptureRx {
    if let Some(status) = precheck(target, settings) {
        let capture = Capture {
            status,
            app_kind: app_kind::app_kind(&target.process_name, ""),
            process_name: target.process_name.clone(),
            terms: Vec::new(),
            focus: None,
            elapsed_ms: 0,
        };
        let (_tx, rx) = watch::channel(Some(capture));
        return rx;
    }

    let (tx, rx) = watch::channel(None);
    let foreground = target.foreground;
    let process_name = target.process_name.clone();
    let thread_process = process_name.clone();
    let thread_tx = tx.clone();
    let spawned = thread::Builder::new()
        .name("saysee-context".to_string())
        .spawn(move || read_loop(thread_tx, foreground, thread_process));
    if let Err(e) = spawned {
        crate::log_warn!("could not start context reader: {e}");
        let capture = Capture {
            status: Status::Unreadable,
            app_kind: app_kind::app_kind(&process_name, ""),
            process_name,
            terms: Vec::new(),
            focus: None,
            elapsed_ms: 0,
        };
        let _ = tx.send(Some(capture));
    }
    rx
}

fn read_loop(tx: watch::Sender<Option<Capture>>, foreground: isize, process_name: String) {
    let raw = read_raw(foreground);
    let count: usize = raw.snippets.iter().map(|s| s.text.chars().count()).sum();
    let status = raw.status;
    let first_focus = raw.focus.clone();
    let capture = digest(raw, &process_name);
    if tx.send(Some(capture)).is_err() {
        return;
    }
    if count >= SPARSE_CHARS || !matches!(status, Status::Ok | Status::Unreadable) {
        return;
    }
    thread::sleep(RETRY_AFTER);
    if tx.is_closed() {
        return;
    }
    let mut raw = read_raw(foreground);
    let retry_count: usize = raw.snippets.iter().map(|s| s.text.chars().count()).sum();
    if retry_count <= count {
        return;
    }
    if first_focus.as_ref().is_some_and(|f| f.is_edit) {
        raw.focus = first_focus;
    }
    let capture = digest(raw, &process_name);
    let _ = tx.send(Some(capture));
}

#[cfg(windows)]
fn read_raw(foreground: isize) -> RawRead {
    uia::read(foreground, READ_BUDGET)
}

#[cfg(not(windows))]
fn read_raw(_foreground: isize) -> RawRead {
    RawRead {
        status: Status::Unreadable,
        snippets: Vec::new(),
        focus: None,
        elapsed_ms: 0,
    }
}

fn digest(raw: RawRead, process_name: &str) -> Capture {
    let RawRead {
        status,
        snippets,
        focus,
        elapsed_ms,
    } = raw;
    let title = snippets
        .iter()
        .find(|s| matches!(s.source, Source::Title))
        .map(|s| s.text.as_str())
        .unwrap_or("");
    let kind = app_kind::app_kind(process_name, title);
    let terms = terms::extract(&snippets, MAX_TERMS);
    Capture {
        status,
        app_kind: kind,
        process_name: process_name.to_string(),
        terms,
        focus,
        elapsed_ms,
    }
}

pub async fn wait_for_capture(mut rx: CaptureRx, timeout: Duration) -> Option<Capture> {
    match tokio::time::timeout(timeout, rx.wait_for(|c| c.is_some())).await {
        Ok(Ok(capture)) => (*capture).clone(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(process: &str, elevated: bool) -> Target {
        Target {
            foreground: 1,
            focus: 2,
            process_name: process.to_string(),
            elevated,
            element: None,
        }
    }

    #[test]
    fn precheck_off_when_screen_reading_disabled() {
        let settings = Settings {
            screen_reading: false,
            ..Settings::default()
        };
        assert_eq!(
            precheck(&target("notepad.exe", false), &settings),
            Some(Status::Off)
        );
    }

    #[test]
    fn precheck_blocks_listed_apps_ignoring_case_and_spaces() {
        let settings = Settings {
            blocked_apps: vec!["  Bitwarden.exe ".to_string()],
            ..Settings::default()
        };
        assert_eq!(
            precheck(&target("  bitwarden.EXE  ", true), &settings),
            Some(Status::AppBlocked)
        );
    }

    #[test]
    fn precheck_elevated_when_target_is_elevated() {
        assert_eq!(
            precheck(&target("notepad.exe", true), &Settings::default()),
            Some(Status::Elevated)
        );
    }

    #[test]
    fn precheck_normal_is_none() {
        assert_eq!(
            precheck(&target("notepad.exe", false), &Settings::default()),
            None
        );
    }

    #[test]
    fn precheck_off_wins_over_blocked() {
        let settings = Settings {
            screen_reading: false,
            blocked_apps: vec!["KeePass.exe".to_string()],
            ..Settings::default()
        };
        assert_eq!(
            precheck(&target("KeePass.exe", true), &settings),
            Some(Status::Off)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn start_with_screen_reading_off_is_ready_at_once() {
        let settings = Settings {
            screen_reading: false,
            ..Settings::default()
        };
        let rx = start(&target("notepad.exe", false), &settings);
        let capture = wait_for_capture(rx, Duration::from_secs(1))
            .await
            .expect("capture");
        assert_eq!(capture.status, Status::Off);
        assert!(capture.terms.is_empty());
        assert!(capture.focus.is_none());
        assert_eq!(capture.elapsed_ms, 0);
    }

    #[tokio::test]
    async fn wait_for_capture_returns_value() {
        let capture = Capture {
            status: Status::Ok,
            app_kind: AppKind::Prose,
            process_name: "notepad.exe".to_string(),
            terms: vec!["Priyanka".to_string()],
            focus: None,
            elapsed_ms: 12,
        };
        let (_tx, rx) = watch::channel(Some(capture));
        let got = wait_for_capture(rx, Duration::from_secs(1))
            .await
            .expect("capture");
        assert_eq!(got.status, Status::Ok);
        assert_eq!(got.terms, ["Priyanka"]);
        assert_eq!(got.elapsed_ms, 12);
    }

    #[tokio::test(start_paused = true)]
    async fn wait_for_capture_times_out() {
        let (_tx, rx) = watch::channel::<Option<Capture>>(None);
        assert!(
            wait_for_capture(rx, Duration::from_millis(150))
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn wait_for_capture_returns_none_when_sender_is_gone() {
        let (tx, rx) = watch::channel::<Option<Capture>>(None);
        drop(tx);
        assert!(
            wait_for_capture(rx, Duration::from_secs(1))
                .await
                .is_none()
        );
    }

    #[test]
    fn digest_extracts_terms_and_app_kind() {
        let raw = RawRead {
            status: Status::Ok,
            snippets: vec![
                Snippet {
                    source: Source::Title,
                    text: "Inbox - Gmail".to_string(),
                },
                Snippet {
                    source: Source::Focused { caret: None },
                    text: "ask Priyanka why getUserById fails".to_string(),
                },
            ],
            focus: Some(ElementId {
                runtime_id: vec![7, 8],
                is_edit: true,
            }),
            elapsed_ms: 42,
        };
        let capture = digest(raw, "chrome.exe");
        assert_eq!(capture.status, Status::Ok);
        assert_eq!(capture.app_kind, AppKind::Email);
        assert_eq!(capture.process_name, "chrome.exe");
        assert!(capture.terms.iter().any(|t| t == "Priyanka"));
        assert!(capture.terms.iter().any(|t| t == "getUserById"));
        assert_eq!(
            capture.focus,
            Some(ElementId {
                runtime_id: vec![7, 8],
                is_edit: true
            })
        );
        assert_eq!(capture.elapsed_ms, 42);
    }
}
