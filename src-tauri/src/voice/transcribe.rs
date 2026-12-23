//! Turning recorded speech into text on this computer with whisper.cpp
//! (whisper-rs). The model is loaded on first use and dropped after
//! `IDLE_UNLOAD` with nothing asked of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use crate::voice::prompt::{MAX_TERMS, MAX_TOKENS, fit, is_echo};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// How long the model may sit unused before it is unloaded.
pub const IDLE_UNLOAD: Duration = Duration::from_secs(120);
/// Whisper's sample rate: 16 kHz mono.
pub const SAMPLE_RATE: u32 = 16_000;

/// How often the idle watcher looks.
const WATCH_EVERY: Duration = Duration::from_secs(15);
/// Shortest clip worth running the model on: 0.3 s.
const MIN_SAMPLES: usize = (SAMPLE_RATE as usize * 3) / 10;
/// Peak below this counts as silence.
const SILENCE_PEAK: f32 = 0.01;
/// Segments Whisper itself rates as more likely silence than speech are
/// dropped: on room noise it otherwise invents text such as "Thank you."
/// (often in a random language).
const NO_SPEECH_MAX: f32 = 0.6;

/// Whisper's encoder covers 30 s in 1,500 steps, so one step is 20 ms.
const SAMPLES_PER_STEP: usize = SAMPLE_RATE as usize / 50;
const FULL_AUDIO_CTX: usize = 1_500;
/// Steps kept after the end of the clip. On 14 test clips (1.5 to 24 s, half
/// of them noisy) 64 made no more word errors than the full window.
const AUDIO_CTX_MARGIN: usize = 64;

const MSG_LOAD_FAILED: &str =
    "Saysee couldn't open the speech model. Try downloading it again in Settings.";
const MSG_RUN_FAILED: &str = "Saysee couldn't turn that into text.";

/// What a transcription produced. Never derives `Debug`: it holds speech text.
#[derive(Clone, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    pub prompt_terms: usize,
}

struct Loaded {
    ctx: WhisperContext,
    path: PathBuf,
    last_used: Instant,
}

#[derive(Default)]
pub struct Transcriber {
    loaded: Mutex<Option<Loaded>>,
    watcher_running: AtomicBool,
}

impl Transcriber {
    /// 16 kHz mono f32 samples -> text. Loads the model from `model_path` if
    /// not loaded (or loaded from a different path).
    pub async fn transcribe(
        self: &Arc<Self>,
        model_path: PathBuf,
        samples: Vec<f32>,
        terms: Vec<String>,
    ) -> Result<Transcript, String> {
        if is_too_quiet(&samples) {
            return Ok(Transcript {
                text: String::new(),
                prompt_terms: 0,
            });
        }
        install_logging();
        let this = Arc::clone(self);
        let path = model_path.clone();
        let out = tokio::task::spawn_blocking(move || {
            this.transcribe_blocking(&path, &samples, &terms)
        })
            .await
            .map_err(|e| {
                crate::log_error!("speech transcription task failed: {e}");
                MSG_RUN_FAILED.to_string()
            })?;
        {
            let slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                self.ensure_watcher();
            }
        }
        out
    }

    /// Loads the model while the user is still speaking, so the first dictation
    /// after a pause doesn't wait for it. Failures surface in `transcribe`.
    pub async fn preload(self: &Arc<Self>, model_path: PathBuf) {
        install_logging();
        let this = Arc::clone(self);
        let loaded = tokio::task::spawn_blocking(move || {
            let mut slot = this.loaded.lock().unwrap_or_else(|e| e.into_inner());
            let result = load_into(&mut slot, &model_path);
            if let Some(loaded) = slot.as_mut() {
                loaded.last_used = Instant::now();
            }
            result.is_ok()
        })
        .await;
        if matches!(loaded, Ok(true)) {
            let slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                self.ensure_watcher();
            }
        }
    }

    /// Drops the loaded model now (app exit, delete all data).
    pub fn unload_now(&self) {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    fn transcribe_blocking(
        &self,
        model_path: &Path,
        samples: &[f32],
        terms: &[String],
    ) -> Result<Transcript, String> {
        let mut slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        load_into(&mut slot, model_path)?;
        let loaded = slot.as_mut().expect("loaded above");
        let mut prompt_tokens = Vec::new();
        let mut prompt_terms = 0usize;
        if !terms.is_empty() {
            let (prompt, n) = fit(terms, MAX_TERMS, MAX_TOKENS, |s| {
                loaded.ctx.tokenize(s, 512).ok().map(|t| t.len())
            });
            if n > 0
                && let Ok(tokens) = loaded.ctx.tokenize(&prompt, 512)
            {
                prompt_tokens = tokens;
                prompt_terms = n;
            }
        }
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("en"));
        params.set_translate(false);
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(8) as i32;
        params.set_n_threads(threads);
        params.set_no_timestamps(!spans_windows(samples.len()));
        params.set_audio_ctx(audio_ctx(samples.len()));
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        // `set_initial_prompt` leaks its string, so pass tokens instead.
        if !prompt_tokens.is_empty() {
            params.set_tokens(&prompt_tokens);
        }

        let run = (|| -> Result<(String, usize), whisper_rs::WhisperError> {
            let mut state = loaded.ctx.create_state()?;
            state.full(params, samples)?;
            let segments: Vec<String> = state
                .as_iter()
                .filter(|s| is_speech(s.no_speech_probability()))
                .map(|s| s.to_string())
                .collect();
            Ok((clean_text(&segments), prompt_terms))
        })();
        loaded.last_used = Instant::now();
        match run {
            Ok((text, n)) => {
                let text = if is_echo(&text, &terms[..n]) {
                    String::new()
                } else {
                    text
                };
                Ok(Transcript {
                    text,
                    prompt_terms: n,
                })
            }
            Err(e) => {
                crate::log_error!("speech transcription failed: {e:?}");
                Err(MSG_RUN_FAILED.to_string())
            }
        }
    }

    fn ensure_watcher(self: &Arc<Self>) {
        if self
            .watcher_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let this = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(WATCH_EVERY).await;
                if this.unload_if_idle() {
                    break;
                }
            }
        });
    }

    /// Drops the model after `IDLE_UNLOAD` unused. Returns true when nothing is
    /// loaded any more, so the watcher can end. The flag is cleared under the
    /// same lock `transcribe` takes to start a watcher, so no new load can
    /// slip between the check and the watcher ending.
    fn unload_if_idle(&self) -> bool {
        let mut slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        let done = match slot.as_ref() {
            None => true,
            Some(loaded) if loaded.last_used.elapsed() >= IDLE_UNLOAD => {
                *slot = None;
                true
            }
            Some(_) => false,
        };
        if done {
            self.watcher_running.store(false, Ordering::SeqCst);
        }
        done
    }
}

/// Loads the model unless this one is loaded already.
fn load_into(slot: &mut Option<Loaded>, model_path: &Path) -> Result<(), String> {
    crate::voice::cpu::check()?;
    if slot.as_ref().is_none_or(|l| l.path != model_path) {
        match WhisperContext::new_with_params(model_path, WhisperContextParameters::default()) {
            Ok(ctx) => {
                *slot = Some(Loaded {
                    ctx,
                    path: model_path.to_path_buf(),
                    last_used: Instant::now(),
                });
            }
            Err(e) => {
                crate::log_error!(
                    "could not load the speech model {}: {e:?}",
                    model_path.display()
                );
                return Err(MSG_LOAD_FAILED.to_string());
            }
        }
    }
    Ok(())
}

static LOGGING: Once = Once::new();

fn install_logging() {
    LOGGING.call_once(whisper_rs::install_logging_hooks);
}

/// How much of Whisper's 30 s window to encode. Encoding the silence it pads
/// short clips with is most of the work, so only the clip plus a margin is
/// covered. 0 means the full window.
fn audio_ctx(samples: usize) -> i32 {
    let steps = samples.div_ceil(SAMPLES_PER_STEP) + AUDIO_CTX_MARGIN;
    if steps >= FULL_AUDIO_CTX { 0 } else { steps as i32 }
}

/// Whether Whisper needs more than one 30 s window. Without timestamps it cuts
/// such clips at exactly 30 s, mid-word, and with a prompt it was seen to drop
/// the rest of the sentence. With them it resumes at a sentence edge.
fn spans_windows(samples: usize) -> bool {
    samples > SAMPLES_PER_STEP * FULL_AUDIO_CTX
}

/// Whether a clip is too short (under 0.3 s) or too quiet (peak under 0.01)
/// to be worth running through the model.
pub fn is_too_quiet(samples: &[f32]) -> bool {
    if samples.len() < MIN_SAMPLES {
        return true;
    }
    let peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
    peak < SILENCE_PEAK
}

/// Whether a segment with this no-speech probability is kept.
pub fn is_speech(no_speech_probability: f32) -> bool {
    no_speech_probability <= NO_SPEECH_MAX
}

/// Joins the segments into one line, dropping Whisper's bracketed
/// placeholders (`[BLANK_AUDIO]`, `(silence)`, `[Music]`) and extra spaces.
pub fn clean_text(segments: &[String]) -> String {
    let kept: Vec<&str> = segments
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !is_bracketed(s))
        .collect();
    kept.join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_bracketed(s: &str) -> bool {
    (s.starts_with('[') && s.ends_with(']')) || (s.starts_with('(') && s.ends_with(')'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_and_silent_clips_are_too_quiet() {
        assert!(is_too_quiet(&[]));
        // 0.2 s even when loud: under 0.3 s.
        assert!(is_too_quiet(&vec![0.5; 3200]));
        // 1 s of silence.
        assert!(is_too_quiet(&vec![0.0; 16_000]));
        // 1 s of quiet noise.
        assert!(is_too_quiet(&vec![0.005; 16_000]));
        // 1 s with a loud part.
        assert!(!is_too_quiet(&vec![0.5; 16_000]));
    }

    #[test]
    fn audio_ctx_covers_the_clip_plus_a_margin() {
        assert_eq!(audio_ctx(16_000), 50 + 64);
        // A partial step rounds up.
        assert_eq!(audio_ctx(16_001), 51 + 64);
        assert_eq!(audio_ctx(160_000), 500 + 64);
        // Near or past 30 s: the full window.
        assert_eq!(audio_ctx(16_000 * 29), 0);
        assert_eq!(audio_ctx(16_000 * 120), 0);
        assert_eq!(audio_ctx(usize::MAX), 0);
    }

    #[test]
    fn only_clips_over_30_seconds_span_windows() {
        assert!(!spans_windows(16_000 * 30));
        assert!(spans_windows(16_000 * 30 + 1));
    }

    #[test]
    fn likely_silence_segments_are_dropped() {
        assert!(is_speech(0.05));
        assert!(is_speech(0.6));
        assert!(!is_speech(0.61));
        assert!(!is_speech(0.95));
    }

    #[test]
    fn clean_text_drops_bracketed_placeholders_and_normalises_spaces() {
        let segments = [
            " Hello there.".to_string(),
            " [BLANK_AUDIO]".to_string(),
            "(wind)".to_string(),
            "  How   are you? ".to_string(),
        ];
        assert_eq!(clean_text(&segments), "Hello there. How are you?");
        assert_eq!(
            clean_text(&["[BLANK_AUDIO]".into(), "(silence)".into()]),
            ""
        );
        assert_eq!(clean_text(&[]), "");
    }

    #[tokio::test]
    #[ignore = "needs the downloaded speech model in NART_SPEECH_MODEL"]
    async fn transcribes_a_wav() {
        let model = PathBuf::from(
            std::env::var("NART_SPEECH_MODEL").expect("set NART_SPEECH_MODEL to the model path"),
        );
        let wav_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fox.wav");
        let bytes = std::fs::read(&wav_path).unwrap();
        let at = bytes
            .windows(4)
            .position(|w| w == b"data")
            .expect("a data chunk");
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let (pairs, _) = bytes[at + 8..at + 8 + len].as_chunks::<2>();
        let samples: Vec<f32> = pairs
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
            .collect();

        let transcriber = Arc::new(Transcriber::default());
        let transcript = transcriber
            .transcribe(model, samples, Vec::new())
            .await
            .expect("transcription works");
        assert!(
            transcript.text.to_lowercase().contains("quick brown fox"),
            "unexpected text: {:?}",
            transcript.text
        );
    }
}
