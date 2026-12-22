//! What the focused window shows: read at key down, reduced to terms, and
//! kept in memory only.

pub mod app_kind;
pub mod terms;
#[cfg(windows)]
pub mod uia;

use serde::Serialize;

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
