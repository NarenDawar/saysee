mod log;

pub mod commands;
pub mod context;
pub mod dictation;
pub mod download;
pub mod hotkey;
pub mod insert;
pub mod pill;
pub mod settings;
pub mod state;
pub mod tray;
pub mod voice;

use std::sync::{Arc, Mutex};

use tauri::Manager;

use crate::dictation::{Event, Phase};
use crate::pill::{Pill, PillKind, Tone};
use crate::state::AppState;
use crate::voice::record::Recorder;
use crate::voice::transcribe::Transcriber;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be the first plugin. A second copy would hook the same key and
        // type everything twice, so it opens the first copy's window instead.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_settings(app);
        }))
        .setup(|app| {
            let handle = app.handle().clone();
            let settings_path = app.path().app_config_dir()?.join("settings.json");
            let models_dir = app.path().app_data_dir()?.join("models");
            let settings = settings::load(&settings_path);
            let trigger = settings.trigger;
            let mode = settings.mode;
            let selected = settings.speech_model;
            let needs_download = !voice::model::installed(&models_dir, selected);
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            app.manage(AppState {
                settings: Mutex::new(settings),
                settings_path,
                models_dir,
                recorder: Recorder::default(),
                transcriber: Arc::new(Transcriber::default()),
                pill: Pill::default(),
                phase: Mutex::new(Phase::Idle),
                target: Mutex::new(None),
                context: Mutex::new(None),
                last_context: Mutex::new(None),
                download: Mutex::new(None),
                events: tx.clone(),
            });

            tray::build(&handle)?;

            let hotkey_tx = tx.clone();
            if let Err(msg) = hotkey::hook::start(
                trigger,
                mode,
                Box::new(move |action| {
                    let _ = hotkey_tx.send(Event::Hotkey(action));
                }),
            ) {
                crate::log_error!("{msg}");
                app.state::<AppState>().pill.set(
                    &handle,
                    PillKind::Message {
                        text: msg,
                        tone: Tone::Error,
                    },
                );
            }

            dictation::spawn_controller(handle.clone(), rx);

            if needs_download {
                tray::show_settings(&handle);
                if let Err(msg) = commands::start_download(&handle, selected) {
                    crate::log_error!("{msg}");
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "settings"
                && let tauri::WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                if let Err(e) = window.hide() {
                    crate::log_warn!("couldn't hide settings window: {e}");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::list_microphones,
            commands::model_status,
            commands::download_model,
            commands::cancel_download,
            commands::copy_text,
            commands::dismiss_pill,
            commands::get_pill_state,
            commands::get_last_context,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
