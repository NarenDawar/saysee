//! Tauri commands and model download orchestration.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::context::ContextView;
use crate::download;
use crate::hotkey;
use crate::insert;
use crate::pill::PillState;
use crate::settings::{self, Settings};
use crate::state::{AppState, DownloadJob};
use crate::voice::model::{self, SpeechModel};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub model: SpeechModel,
    pub label: String,
    pub size_bytes: u64,
    pub installed: bool,
    pub downloading: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProgress {
    pub model: SpeechModel,
    pub downloaded: u64,
    pub total: u64,
    pub state: &'static str,
    pub message: Option<String>,
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    settings: Settings,
    state: State<'_, AppState>,
) -> Result<Settings, String> {
    settings::save(&state.settings_path, &settings)?;
    {
        let mut current = state.settings.lock().unwrap_or_else(|e| e.into_inner());
        *current = settings.clone();
    }
    hotkey::hook::configure(settings.trigger, settings.mode);
    if !settings.screen_reading {
        publish_context(&app, None);
    }
    Ok(settings)
}

#[tauri::command]
pub fn get_last_context(state: State<'_, AppState>) -> Option<ContextView> {
    state
        .last_context
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn publish_context(app: &AppHandle, view: Option<ContextView>) {
    let state = app.state::<AppState>();
    let enabled = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .screen_reading;
    // Screen reading may have been turned off while this dictation was still
    // transcribing; its terms must not come back after being cleared.
    let view = view.filter(|v| enabled || v.terms.is_empty());
    {
        *state
            .last_context
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = view.clone();
    }
    let _ = app.emit_to("settings", "context://last", &view);
}

#[tauri::command]
pub async fn list_microphones() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(crate::voice::record::list_devices)
        .await
        .map_err(|e| {
            crate::log_error!("list microphones task failed: {e}");
            "Saysee couldn't list the microphones.".to_string()
        })
}

#[tauri::command]
pub fn model_status(state: State<'_, AppState>) -> Vec<ModelStatus> {
    let models_dir = state.models_dir.clone();
    let downloading_model = {
        let download = state.download.lock().unwrap_or_else(|e| e.into_inner());
        download.as_ref().map(|job| job.model)
    };
    SpeechModel::ALL
        .iter()
        .map(|&model| {
            let info = model.info();
            ModelStatus {
                model,
                label: info.label.to_string(),
                size_bytes: info.size_bytes,
                installed: model::installed(&models_dir, model),
                downloading: downloading_model == Some(model),
            }
        })
        .collect()
}

#[tauri::command]
pub fn download_model(app: AppHandle, model: SpeechModel) -> Result<(), String> {
    start_download(&app, model)
}

#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>) -> Result<(), String> {
    let cancel = {
        let download = state.download.lock().unwrap_or_else(|e| e.into_inner());
        download.as_ref().map(|job| job.cancel.clone())
    };
    if let Some(token) = cancel {
        token.cancel();
    }
    Ok(())
}

#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    insert::win::copy_text(&text)
}

#[tauri::command]
pub fn dismiss_pill(app: AppHandle, seq: u64) -> Result<(), String> {
    app.state::<AppState>().pill.dismiss(&app, seq);
    Ok(())
}

#[tauri::command]
pub fn get_pill_state(state: State<'_, AppState>) -> PillState {
    state.pill.current()
}

pub fn start_download(app: &AppHandle, model: SpeechModel) -> Result<(), String> {
    let state = app.state::<AppState>();
    if model::installed(&state.models_dir, model) {
        return Ok(());
    }

    let token = {
        let mut slot = state.download.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = slot.as_ref() {
            if job.model == model {
                return Ok(());
            }
            return Err("Saysee is already downloading a model.".to_string());
        }
        let token = CancellationToken::new();
        *slot = Some(DownloadJob {
            model,
            cancel: token.clone(),
            downloaded: 0,
            total: model.info().size_bytes,
        });
        token
    };

    let client = match reqwest::Client::builder().build() {
        Ok(client) => client,
        Err(e) => {
            crate::log_error!("download client failed: {e}");
            let mut slot = state.download.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|job| job.model == model) {
                *slot = None;
            }
            return Err("Saysee couldn't start the download.".to_string());
        }
    };

    let models_dir = state.models_dir.clone();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let info = model.info();
        let path = model::path(&models_dir, model);
        let size = info.size_bytes;
        let progress_handle = handle.clone();
        let result = download::download_verified(
            &client,
            info.url,
            &path,
            info.sha256,
            size,
            token,
            move |progress| {
                let state = progress_handle.state::<AppState>();
                {
                    let mut slot = state.download.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = slot.as_mut() {
                        job.downloaded = progress.downloaded;
                        job.total = progress.total;
                    }
                }
                let _ = progress_handle.emit(
                    "model://progress",
                    &ModelProgress {
                        model,
                        downloaded: progress.downloaded,
                        total: progress.total,
                        state: "running",
                        message: None,
                    },
                );
            },
        )
        .await;

        let state = handle.state::<AppState>();
        let (last_downloaded, last_total) = {
            let mut slot = state.download.lock().unwrap_or_else(|e| e.into_inner());
            match slot.take() {
                Some(job) if job.model == model => (job.downloaded, job.total),
                Some(other) => {
                    *slot = Some(other);
                    (0, size)
                }
                None => (0, size),
            }
        };
        let (downloaded, total, state_name, message) = match result {
            Ok(()) => (size, size, "done", None),
            Err(e) if e == download::CANCELLED => (last_downloaded, last_total, "cancelled", None),
            Err(e) => (last_downloaded, last_total, "failed", Some(e)),
        };
        let _ = handle.emit(
            "model://progress",
            &ModelProgress {
                model,
                downloaded,
                total,
                state: state_name,
                message,
            },
        );
    });

    Ok(())
}
