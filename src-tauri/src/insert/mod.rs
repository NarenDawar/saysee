//! Pure insert decision and clipboard session logic.
#[cfg(windows)]
pub mod win;

use serde::Serialize;

use crate::context::ElementId;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Target {
    pub foreground: isize,
    pub focus: isize,
    pub process_name: String,
    pub elevated: bool,
    pub element: Option<ElementId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OverlayReason {
    FocusMoved,
    Elevated,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Paste,
    Type,
    Overlay(OverlayReason),
}

pub fn choose(at_start: &Target, now: &Target, type_processes: &[String]) -> Method {
    if now.foreground != at_start.foreground || now.focus != at_start.focus {
        return Method::Overlay(OverlayReason::FocusMoved);
    }
    if let (Some(start), Some(now)) = (&at_start.element, &now.element)
        && start.is_edit
        && start.runtime_id != now.runtime_id
    {
        return Method::Overlay(OverlayReason::FocusMoved);
    }
    if at_start.elevated {
        return Method::Overlay(OverlayReason::Elevated);
    }
    let listed = type_processes
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&at_start.process_name));
    if listed {
        Method::Type
    } else {
        Method::Paste
    }
}

pub trait Clipboard {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, s: &str) -> Result<(), String>;
    fn clear(&mut self) -> Result<(), String>;
    fn sequence(&self) -> u32;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteSession {
    pub saved: Option<String>,
    pub sequence_after_set: u32,
}

pub fn begin_paste(c: &mut impl Clipboard, text: &str) -> Result<PasteSession, String> {
    let saved = c.get_text();
    c.set_text(text)?;
    Ok(PasteSession {
        saved,
        sequence_after_set: c.sequence(),
    })
}

pub fn finish_paste(c: &mut impl Clipboard, session: PasteSession) {
    if c.sequence() != session.sequence_after_set {
        return;
    }
    let result = match session.saved {
        Some(saved) => c.set_text(&saved),
        None => c.clear(),
    };
    if let Err(e) = result {
        crate::log_warn!("clipboard restore failed: {e}");
    }
}

pub fn utf16_units(text: &str) -> Vec<u16> {
    text.chars()
        .filter(|&ch| ch != '\r')
        .collect::<String>()
        .encode_utf16()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeClipboard {
        text: Option<String>,
        seq: u32,
        fail_set: bool,
    }

    impl FakeClipboard {
        fn new(text: Option<&str>) -> Self {
            Self {
                text: text.map(str::to_owned),
                seq: 1,
                fail_set: false,
            }
        }
    }

    impl Clipboard for FakeClipboard {
        fn get_text(&mut self) -> Option<String> {
            self.text.clone()
        }

        fn set_text(&mut self, s: &str) -> Result<(), String> {
            if self.fail_set {
                return Err("set failed".into());
            }
            self.text = Some(s.to_owned());
            self.seq += 1;
            Ok(())
        }

        fn clear(&mut self) -> Result<(), String> {
            self.text = None;
            self.seq += 1;
            Ok(())
        }

        fn sequence(&self) -> u32 {
            self.seq
        }
    }

    fn target(foreground: isize, focus: isize, process: &str, elevated: bool) -> Target {
        Target {
            foreground,
            focus,
            process_name: process.to_owned(),
            elevated,
            element: None,
        }
    }

    fn element(runtime_id: &[i32], is_edit: bool) -> Option<ElementId> {
        Some(ElementId {
            runtime_id: runtime_id.to_vec(),
            is_edit,
        })
    }

    #[test]
    fn choose_focus_moved_is_overlay() {
        let start = target(1, 10, "notepad.exe", false);
        let now = target(1, 11, "notepad.exe", false);
        assert_eq!(
            choose(&start, &now, &[]),
            Method::Overlay(OverlayReason::FocusMoved)
        );
    }

    #[test]
    fn choose_foreground_moved_is_overlay() {
        let start = target(1, 10, "notepad.exe", false);
        let now = target(2, 10, "notepad.exe", false);
        assert_eq!(
            choose(&start, &now, &[]),
            Method::Overlay(OverlayReason::FocusMoved)
        );
    }

    #[test]
    fn choose_elevated_is_overlay() {
        let start = target(1, 10, "notepad.exe", true);
        let now = start.clone();
        assert_eq!(
            choose(&start, &now, &[]),
            Method::Overlay(OverlayReason::Elevated)
        );
    }

    #[test]
    fn choose_type_list_is_ascii_case_insensitive() {
        let start = target(1, 10, "WindowsTerminal.exe", false);
        let now = start.clone();
        assert_eq!(
            choose(&start, &now, &["windowsterminal.exe".to_owned()]),
            Method::Type
        );
    }

    #[test]
    fn choose_defaults_to_paste() {
        let start = target(1, 10, "notepad.exe", false);
        let now = start.clone();
        assert_eq!(
            choose(&start, &now, &["code.exe".to_owned()]),
            Method::Paste
        );
    }

    #[test]
    fn choose_same_element_pastes() {
        let mut start = target(1, 10, "notepad.exe", false);
        start.element = element(&[1, 2], true);
        let mut now = start.clone();
        now.element = element(&[1, 2], true);
        assert_eq!(choose(&start, &now, &[]), Method::Paste);
    }

    #[test]
    fn choose_different_element_after_edit_is_overlay() {
        let mut start = target(1, 10, "notepad.exe", false);
        start.element = element(&[1, 2], true);
        let mut now = start.clone();
        now.element = element(&[1, 3], true);
        assert_eq!(
            choose(&start, &now, &[]),
            Method::Overlay(OverlayReason::FocusMoved)
        );
    }

    #[test]
    fn choose_different_element_after_non_edit_pastes() {
        let mut start = target(1, 10, "notepad.exe", false);
        start.element = element(&[1, 2], false);
        let mut now = start.clone();
        now.element = element(&[1, 3], false);
        assert_eq!(choose(&start, &now, &[]), Method::Paste);
    }

    #[test]
    fn choose_missing_now_element_pastes() {
        let mut start = target(1, 10, "notepad.exe", false);
        start.element = element(&[1, 2], true);
        let mut now = start.clone();
        now.element = None;
        assert_eq!(choose(&start, &now, &[]), Method::Paste);
    }

    #[test]
    fn choose_missing_start_element_pastes() {
        let start = target(1, 10, "notepad.exe", false);
        let mut now = start.clone();
        now.element = element(&[1, 3], true);
        assert_eq!(choose(&start, &now, &[]), Method::Paste);
    }

    #[test]
    fn paste_restores_saved_text() {
        let mut c = FakeClipboard::new(Some("old"));
        let session = begin_paste(&mut c, "new").expect("begin");
        assert_eq!(c.text.as_deref(), Some("new"));
        finish_paste(&mut c, session);
        assert_eq!(c.text.as_deref(), Some("old"));
    }

    #[test]
    fn paste_clears_when_nothing_saved() {
        let mut c = FakeClipboard::new(None);
        let session = begin_paste(&mut c, "new").expect("begin");
        finish_paste(&mut c, session);
        assert_eq!(c.text, None);
    }

    #[test]
    fn paste_leaves_clipboard_alone_when_sequence_changed() {
        let mut c = FakeClipboard::new(Some("old"));
        let session = begin_paste(&mut c, "new").expect("begin");
        c.set_text("user copy").expect("set");
        let seq_after_user = c.seq;
        finish_paste(&mut c, session);
        assert_eq!(c.text.as_deref(), Some("user copy"));
        assert_eq!(c.seq, seq_after_user);
    }

    #[test]
    fn begin_paste_propagates_set_text_error() {
        let mut c = FakeClipboard::new(Some("old"));
        c.fail_set = true;
        assert_eq!(begin_paste(&mut c, "new"), Err("set failed".into()));
    }

    #[test]
    fn utf16_units_emoji_is_surrogate_pair() {
        assert_eq!(utf16_units("a\u{1F600}").len(), 3);
    }

    #[test]
    fn utf16_units_strips_carriage_returns() {
        assert_eq!(
            utf16_units("a\r\nb"),
            vec![b'a' as u16, b'\n' as u16, b'b' as u16]
        );
    }
}
