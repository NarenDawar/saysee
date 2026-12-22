//! Pure dictation state machine and the async controller that runs its effects.

use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::hotkey::{self, Action};
use crate::insert::{self, Method, OverlayReason};
use crate::pill::{PillKind, Tone};
use crate::state::AppState;
use crate::voice;
use crate::{commands, context};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    Downloading(u8),
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Hotkey(Action),
    LimitReached,
    RecordFailed(String),
    Transcribed(Result<String, String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    ResetHotkey,
    StartRecording,
    StopAndTranscribe,
    CancelRecording,
    Insert(String),
    Pill(PillKind),
}

pub fn step(phase: Phase, event: Event, ready: Readiness) -> (Phase, Vec<Effect>) {
    match (phase, event) {
        (Phase::Idle, Event::Hotkey(Action::Start)) => match ready {
            Readiness::Ready => (
                Phase::Recording,
                vec![Effect::StartRecording, Effect::Pill(PillKind::Listening)],
            ),
            Readiness::Downloading(p) => (
                Phase::Idle,
                vec![
                    Effect::ResetHotkey,
                    Effect::Pill(PillKind::Message {
                        text: format!("Saysee is still downloading the speech model ({p}%)."),
                        tone: Tone::Info,
                    }),
                ],
            ),
            Readiness::Missing => (
                Phase::Idle,
                vec![
                    Effect::ResetHotkey,
                    Effect::Pill(PillKind::Message {
                        text: "Download a speech model in Saysee's settings first.".to_string(),
                        tone: Tone::Info,
                    }),
                ],
            ),
        },
        (Phase::Recording, Event::Hotkey(Action::Stop)) => (
            Phase::Transcribing,
            vec![
                Effect::Pill(PillKind::Thinking),
                Effect::StopAndTranscribe,
            ],
        ),
        (Phase::Recording, Event::LimitReached) => (
            Phase::Transcribing,
            vec![
                Effect::ResetHotkey,
                Effect::Pill(PillKind::Thinking),
                Effect::StopAndTranscribe,
            ],
        ),
        (Phase::Recording, Event::Hotkey(Action::Cancel)) => (
            Phase::Idle,
            vec![
                Effect::CancelRecording,
                Effect::Pill(PillKind::Hidden),
            ],
        ),
        (Phase::Recording, Event::RecordFailed(m)) => (
            Phase::Idle,
            vec![
                Effect::ResetHotkey,
                Effect::Pill(PillKind::Message {
                    text: m,
                    tone: Tone::Error,
                }),
            ],
        ),
        (Phase::Transcribing, Event::Hotkey(Action::Start)) => {
            (Phase::Transcribing, vec![Effect::ResetHotkey])
        }
        (Phase::Transcribing, Event::Transcribed(Ok(text))) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                (Phase::Idle, vec![Effect::Pill(PillKind::Hidden)])
            } else {
                (
                    Phase::Idle,
                    vec![Effect::Insert(trimmed.to_string())],
                )
            }
        }
        (Phase::Transcribing, Event::Transcribed(Err(m))) => (
            Phase::Idle,
            vec![Effect::Pill(PillKind::Message {
                text: m,
                tone: Tone::Error,
            })],
        ),
        (phase, _) => (phase, Vec::new()),
    }
}

pub fn spawn_controller(app: AppHandle, mut rx: tokio::sync::mpsc::UnboundedReceiver<Event>) {
    tauri::async_runtime::spawn(async move {
        while let Some(event) = rx.recv().await {
            let effects = {
                let state = app.state::<AppState>();
                let phase = *state.phase.lock().unwrap_or_else(|e| e.into_inner());
                let ready = state.readiness();
                let (next, effects) = step(phase, event, ready);
                *state.phase.lock().unwrap_or_else(|e| e.into_inner()) = next;
                effects
            };
            for effect in effects {
                run_effect(&app, effect).await;
            }
        }
    });
}

async fn run_effect(app: &AppHandle, effect: Effect) {
    match effect {
        Effect::ResetHotkey => hotkey::hook::reset(),
        Effect::StartRecording => {
            {
                let state = app.state::<AppState>();
                let model = state
                    .settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .speech_model;
                let path = voice::model::path(&state.models_dir, model);
                let transcriber = Arc::clone(&state.transcriber);
                tauri::async_runtime::spawn(async move { transcriber.preload(path).await });
            }
            let handle = app.clone();
            let joined = tauri::async_runtime::spawn_blocking(move || {
                let state = handle.state::<AppState>();
                let target = insert::win::capture_target();
                let settings = state
                    .settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let rx = context::start(&target, &settings);
                *state.context.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
                *state.target.lock().unwrap_or_else(|e| e.into_inner()) = Some(target);
                let microphone = settings.microphone.clone();
                let level_handle = handle.clone();
                let tx = state.events.clone();
                state.recorder.start(
                    &microphone,
                    Box::new(move |level| {
                        let state = level_handle.state::<AppState>();
                        state.pill.level(&level_handle, level);
                    }),
                    Box::new(move || {
                        let _ = tx.send(Event::LimitReached);
                    }),
                )
            })
            .await;

            match joined {
                Ok(Ok(())) => {}
                Ok(Err(msg)) => {
                    let state = app.state::<AppState>();
                    *state.context.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let _ = state.events.send(Event::RecordFailed(msg));
                }
                Err(e) => {
                    crate::log_error!("recording task failed: {e}");
                    let state = app.state::<AppState>();
                    *state.context.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let _ = state.events.send(Event::RecordFailed(
                        "Saysee couldn't start recording.".to_string(),
                    ));
                }
            }
        }
        Effect::StopAndTranscribe => {
            let rx = {
                let state = app.state::<AppState>();
                state
                    .context
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
            };
            let handle = app.clone();
            let stopped = tauri::async_runtime::spawn_blocking(move || {
                let state = handle.state::<AppState>();
                state.recorder.stop()
            })
            .await;

            let result: Result<(), String> = match stopped {
                Ok(Ok((samples, _))) => {
                    let handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let capture = match rx {
                            Some(rx) => {
                                context::wait_for_capture(rx, context::STOP_WAIT).await
                            }
                            None => None,
                        };
                        if let Some(focus) = capture.as_ref().and_then(|c| c.focus.clone()) {
                            let state = handle.state::<AppState>();
                            let mut target = state
                                .target
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            if let Some(target) = target.as_mut() {
                                target.element = Some(focus);
                            }
                        }
                        let (transcriber, model_path) = {
                            let state = handle.state::<AppState>();
                            let model = state
                                .settings
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .speech_model;
                            (
                                Arc::clone(&state.transcriber),
                                voice::model::path(&state.models_dir, model),
                            )
                        };
                        let terms = capture
                            .as_ref()
                            .map(|c| c.terms.clone())
                            .unwrap_or_default();
                        let (result, prompt_terms) = match transcriber
                            .transcribe(model_path, samples, terms)
                            .await
                        {
                            Ok(transcript) => (Ok(transcript.text), transcript.prompt_terms),
                            Err(msg) => (Err(msg), 0),
                        };
                        if let Some(capture) = capture {
                            let view = context::ContextView {
                                status: capture.status,
                                app_kind: capture.app_kind,
                                process_name: capture.process_name,
                                terms: capture.terms,
                                prompt_terms,
                                elapsed_ms: capture.elapsed_ms,
                            };
                            commands::publish_context(&handle, Some(view));
                        }
                        let _ = handle
                            .state::<AppState>()
                            .events
                            .send(Event::Transcribed(result));
                    });
                    return;
                }
                Ok(Err(msg)) => Err(msg),
                Err(e) => {
                    crate::log_error!("stop recording task failed: {e}");
                    Err("Saysee couldn't stop recording.".to_string())
                }
            };

            if let Err(msg) = result {
                let _ = app
                    .state::<AppState>()
                    .events
                    .send(Event::Transcribed(Err(msg)));
            }
        }
        Effect::CancelRecording => {
            let state = app.state::<AppState>();
            *state.context.lock().unwrap_or_else(|e| e.into_inner()) = None;
            state.recorder.cancel();
        }
        Effect::Insert(text) => {
            let target = {
                let state = app.state::<AppState>();
                state
                    .target
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            };
            let Some(target) = target else {
                app.state::<AppState>().pill.set(
                    app,
                    PillKind::Copy {
                        text,
                        reason: OverlayReason::Failed,
                    },
                );
                return;
            };
            let type_processes = app
                .state::<AppState>()
                .settings
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .type_processes
                .clone();
            let text_for_insert = text.clone();
            let joined = tauri::async_runtime::spawn_blocking(move || {
                insert::win::insert(&text_for_insert, &target, &type_processes)
            })
            .await;
            let method = match joined {
                Ok(method) => method,
                Err(e) => {
                    crate::log_error!("insert task failed: {e}");
                    Method::Overlay(OverlayReason::Failed)
                }
            };
            let state = app.state::<AppState>();
            match method {
                Method::Paste | Method::Type => {
                    state.pill.set(app, PillKind::Done);
                }
                Method::Overlay(reason) => {
                    state.pill.set(app, PillKind::Copy { text, reason });
                }
            }
        }
        Effect::Pill(kind) => {
            app.state::<AppState>().pill.set(app, kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str, tone: Tone) -> Effect {
        Effect::Pill(PillKind::Message {
            text: text.to_string(),
            tone,
        })
    }

    #[test]
    fn idle_start_ready_starts_recording() {
        assert_eq!(
            step(Phase::Idle, Event::Hotkey(Action::Start), Readiness::Ready),
            (
                Phase::Recording,
                vec![Effect::StartRecording, Effect::Pill(PillKind::Listening)]
            )
        );
    }

    #[test]
    fn idle_start_downloading_shows_progress_message() {
        assert_eq!(
            step(
                Phase::Idle,
                Event::Hotkey(Action::Start),
                Readiness::Downloading(42)
            ),
            (
                Phase::Idle,
                vec![
                    Effect::ResetHotkey,
                    message(
                        "Saysee is still downloading the speech model (42%).",
                        Tone::Info
                    ),
                ]
            )
        );
    }

    #[test]
    fn idle_start_missing_shows_info_message() {
        assert_eq!(
            step(Phase::Idle, Event::Hotkey(Action::Start), Readiness::Missing),
            (
                Phase::Idle,
                vec![
                    Effect::ResetHotkey,
                    message(
                        "Download a speech model in Saysee's settings first.",
                        Tone::Info
                    ),
                ]
            )
        );
    }

    #[test]
    fn recording_stop_transcribes() {
        assert_eq!(
            step(
                Phase::Recording,
                Event::Hotkey(Action::Stop),
                Readiness::Ready
            ),
            (
                Phase::Transcribing,
                vec![
                    Effect::Pill(PillKind::Thinking),
                    Effect::StopAndTranscribe
                ]
            )
        );
    }

    #[test]
    fn recording_limit_reached_transcribes() {
        assert_eq!(
            step(Phase::Recording, Event::LimitReached, Readiness::Ready),
            (
                Phase::Transcribing,
                vec![
                    Effect::ResetHotkey,
                    Effect::Pill(PillKind::Thinking),
                    Effect::StopAndTranscribe
                ]
            )
        );
    }

    #[test]
    fn recording_cancel_hides() {
        assert_eq!(
            step(
                Phase::Recording,
                Event::Hotkey(Action::Cancel),
                Readiness::Ready
            ),
            (
                Phase::Idle,
                vec![
                    Effect::CancelRecording,
                    Effect::Pill(PillKind::Hidden)
                ]
            )
        );
    }

    #[test]
    fn recording_record_failed_shows_error() {
        assert_eq!(
            step(
                Phase::Recording,
                Event::RecordFailed("Saysee couldn't use the microphone.".to_string()),
                Readiness::Ready
            ),
            (
                Phase::Idle,
                vec![
                    Effect::ResetHotkey,
                    message("Saysee couldn't use the microphone.", Tone::Error),
                ]
            )
        );
    }

    #[test]
    fn transcribing_start_resets_hotkey() {
        assert_eq!(
            step(
                Phase::Transcribing,
                Event::Hotkey(Action::Start),
                Readiness::Ready
            ),
            (Phase::Transcribing, vec![Effect::ResetHotkey])
        );
    }

    #[test]
    fn transcribing_ok_inserts_trimmed() {
        assert_eq!(
            step(
                Phase::Transcribing,
                Event::Transcribed(Ok("  hello there \n".to_string())),
                Readiness::Ready
            ),
            (
                Phase::Idle,
                vec![Effect::Insert("hello there".to_string())]
            )
        );
    }

    #[test]
    fn transcribing_whitespace_only_hides() {
        assert_eq!(
            step(
                Phase::Transcribing,
                Event::Transcribed(Ok("  \n\t ".to_string())),
                Readiness::Ready
            ),
            (Phase::Idle, vec![Effect::Pill(PillKind::Hidden)])
        );
    }

    #[test]
    fn transcribing_error_shows_error_message() {
        assert_eq!(
            step(
                Phase::Transcribing,
                Event::Transcribed(Err("Saysee couldn't turn that into text.".to_string())),
                Readiness::Ready
            ),
            (
                Phase::Idle,
                vec![message(
                    "Saysee couldn't turn that into text.",
                    Tone::Error
                )]
            )
        );
    }

    #[test]
    fn idle_stop_and_cancel_do_nothing() {
        assert_eq!(
            step(Phase::Idle, Event::Hotkey(Action::Stop), Readiness::Ready),
            (Phase::Idle, vec![])
        );
        assert_eq!(
            step(Phase::Idle, Event::Hotkey(Action::Cancel), Readiness::Ready),
            (Phase::Idle, vec![])
        );
    }

    #[test]
    fn recording_start_does_nothing() {
        assert_eq!(
            step(
                Phase::Recording,
                Event::Hotkey(Action::Start),
                Readiness::Ready
            ),
            (Phase::Recording, vec![])
        );
    }

    #[test]
    fn idle_transcribed_does_nothing() {
        assert_eq!(
            step(
                Phase::Idle,
                Event::Transcribed(Ok("hi".to_string())),
                Readiness::Ready
            ),
            (Phase::Idle, vec![])
        );
    }
}
