//! The floating pill window's state and presentation.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

use crate::insert::OverlayReason;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PillKind {
    Hidden,
    Listening,
    Thinking,
    Done,
    Message { text: String, tone: Tone },
    Copy { text: String, reason: OverlayReason },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PillState {
    pub seq: u64,
    #[serde(flatten)]
    pub kind: PillKind,
}

impl Default for PillState {
    fn default() -> Self {
        Self {
            seq: 0,
            kind: PillKind::Hidden,
        }
    }
}

#[derive(Default)]
pub struct Pill {
    current: Mutex<PillState>,
}

impl Pill {
    pub fn set(&self, app: &AppHandle, kind: PillKind) -> u64 {
        let state = {
            let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
            current.seq = current.seq.wrapping_add(1);
            current.kind = kind.clone();
            current.clone()
        };
        let seq = state.seq;

        if let Err(e) = app.emit("pill://state", &state) {
            crate::log_warn!("pill state emit failed: {e}");
        }

        let Some(window) = app.get_webview_window("pill") else {
            crate::log_warn!("pill window not found");
            return seq;
        };

        if matches!(kind, PillKind::Hidden) {
            if let Err(e) = window.hide() {
                crate::log_warn!("pill hide failed: {e}");
            }
        } else {
            if let Err(e) = position(&window) {
                crate::log_warn!("pill position failed: {e}");
            }
            if let Err(e) = window.set_ignore_cursor_events(!matches!(kind, PillKind::Copy { .. })) {
                crate::log_warn!("pill cursor setting failed: {e}");
            }
            if let Err(e) = window.show() {
                crate::log_warn!("pill show failed: {e}");
            }
        }

        seq
    }

    pub fn dismiss(&self, app: &AppHandle, seq: u64) {
        let matches = {
            let current = self.current.lock().unwrap_or_else(|e| e.into_inner());
            current.seq == seq
        };
        if matches {
            self.set(app, PillKind::Hidden);
        }
    }

    pub fn current(&self) -> PillState {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn level(&self, app: &AppHandle, level: f32) {
        if let Err(e) = app.emit("pill://level", serde_json::json!({ "level": level })) {
            crate::log_warn!("pill level emit failed: {e}");
        }
    }
}

fn position(window: &tauri::WebviewWindow) -> Result<(), String> {
    let Some(monitor) = window.primary_monitor().map_err(|e| e.to_string())? else {
        return Err("no primary monitor".to_string());
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let outer = window.outer_size().map_err(|e| e.to_string())?;
    let width = outer.width as i32;
    let height = outer.height as i32;
    let margin = (40.0 * scale).round() as i32;
    let x = area.position.x + (area.size.width as i32 - width) / 2;
    let y = area.position.y + area.size.height as i32 - height - margin;
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_state_serializes_with_flattened_kind() {
        let state = PillState {
            seq: 3,
            kind: PillKind::Copy {
                text: "hi".to_string(),
                reason: OverlayReason::FocusMoved,
            },
        };
        assert_eq!(
            serde_json::to_string(&state).unwrap(),
            r#"{"seq":3,"kind":"copy","text":"hi","reason":"focusMoved"}"#
        );
    }

    #[test]
    fn message_tone_serializes() {
        let state = PillState {
            seq: 4,
            kind: PillKind::Message {
                text: "nope".to_string(),
                tone: Tone::Error,
            },
        };
        assert_eq!(
            serde_json::to_string(&state).unwrap(),
            r#"{"seq":4,"kind":"message","text":"nope","tone":"error"}"#
        );
        assert_eq!(serde_json::to_string(&Tone::Info).unwrap(), r#""info""#);
    }
}
