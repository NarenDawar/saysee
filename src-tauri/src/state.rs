//! Shared application state managed by Tauri.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::context::{CaptureRx, ContextView};
use crate::dictation::{Event, Phase, Readiness};
use crate::insert::Target;
use crate::pill::Pill;
use crate::settings::Settings;
use crate::voice::model::{self, SpeechModel};
use crate::voice::record::Recorder;
use crate::voice::transcribe::Transcriber;

pub struct DownloadJob {
    pub model: SpeechModel,
    pub cancel: CancellationToken,
    pub downloaded: u64,
    pub total: u64,
}

pub struct AppState {
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub models_dir: PathBuf,
    pub recorder: Recorder,
    pub transcriber: Arc<Transcriber>,
    pub pill: Pill,
    pub phase: Mutex<Phase>,
    pub target: Mutex<Option<Target>>,
    pub context: Mutex<Option<CaptureRx>>,
    pub last_context: Mutex<Option<ContextView>>,
    pub download: Mutex<Option<DownloadJob>>,
    pub events: UnboundedSender<Event>,
}

impl AppState {
    pub fn readiness(&self) -> Readiness {
        let selected = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .speech_model;
        if model::installed(&self.models_dir, selected) {
            return Readiness::Ready;
        }
        let download = self.download.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = download.as_ref()
            && job.model == selected
        {
            let percent = if job.total == 0 {
                0
            } else {
                (job.downloaded.saturating_mul(100) / job.total).min(100) as u8
            };
            return Readiness::Downloading(percent);
        }
        Readiness::Missing
    }
}
