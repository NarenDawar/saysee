//! Speech model catalog: pinned URLs, hashes and sizes.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SpeechModel {
    #[default]
    Small,
    Base,
}

#[derive(Clone, Copy, Debug)]
pub struct ModelInfo {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
    pub label: &'static str,
}

const SMALL: ModelInfo = ModelInfo {
    file: "ggml-small.en-q5_1.bin",
    url: concat!(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
        "ggml-small.en-q5_1.bin"
    ),
    sha256: "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30",
    size_bytes: 190_098_681,
    label: "Small",
};

const BASE: ModelInfo = ModelInfo {
    file: "ggml-base.en-q5_1.bin",
    url: concat!(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
        "ggml-base.en-q5_1.bin"
    ),
    sha256: "4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f",
    size_bytes: 59_721_011,
    label: "Base",
};

impl SpeechModel {
    pub const ALL: [SpeechModel; 2] = [SpeechModel::Small, SpeechModel::Base];

    pub fn info(self) -> &'static ModelInfo {
        match self {
            SpeechModel::Small => &SMALL,
            SpeechModel::Base => &BASE,
        }
    }
}

pub fn path(models_dir: &Path, m: SpeechModel) -> PathBuf {
    models_dir.join(m.info().file)
}

pub fn installed(models_dir: &Path, m: SpeechModel) -> bool {
    match std::fs::metadata(path(models_dir, m)) {
        Ok(meta) => meta.is_file() && meta.len() == m.info().size_bytes,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    const REPO_BASE: &str =
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/";

    #[test]
    fn path_ends_with_file_name() {
        for model in SpeechModel::ALL {
            let p = path(Path::new("models"), model);
            assert_eq!(
                p.file_name().and_then(|n| n.to_str()),
                Some(model.info().file)
            );
            assert_eq!(p.parent(), Some(Path::new("models")));
        }
    }

    #[test]
    fn catalog_urls_and_hashes_are_pinned() {
        for model in SpeechModel::ALL {
            let info = model.info();
            assert_eq!(info.url, format!("{REPO_BASE}{}", info.file));
            assert_eq!(info.sha256.len(), 64);
            assert!(info.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert_eq!(SpeechModel::Small.info().file, "ggml-small.en-q5_1.bin");
        assert_eq!(SpeechModel::Small.info().size_bytes, 190_098_681);
        assert_eq!(SpeechModel::Small.info().label, "Small");
        assert_eq!(SpeechModel::Base.info().file, "ggml-base.en-q5_1.bin");
        assert_eq!(SpeechModel::Base.info().size_bytes, 59_721_011);
        assert_eq!(SpeechModel::Base.info().label, "Base");
    }

    #[test]
    fn installed_false_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!installed(dir.path(), SpeechModel::Small));
    }

    #[test]
    fn installed_false_for_wrong_size() {
        let dir = tempfile::tempdir().unwrap();
        let p = path(dir.path(), SpeechModel::Small);
        let file = File::create(&p).unwrap();
        file.set_len(10).unwrap();
        assert!(!installed(dir.path(), SpeechModel::Small));
    }

    #[test]
    fn installed_true_for_right_size() {
        let dir = tempfile::tempdir().unwrap();
        let p = path(dir.path(), SpeechModel::Small);
        let file = File::create(&p).unwrap();
        file.set_len(SpeechModel::Small.info().size_bytes).unwrap();
        assert!(installed(dir.path(), SpeechModel::Small));
    }

    #[test]
    fn serde_names_are_camel_case() {
        assert_eq!(serde_json::to_string(&SpeechModel::Small).unwrap(), "\"small\"");
        assert_eq!(serde_json::to_string(&SpeechModel::Base).unwrap(), "\"base\"");
        assert_eq!(
            serde_json::from_str::<SpeechModel>("\"small\"").unwrap(),
            SpeechModel::Small
        );
        assert_eq!(SpeechModel::default(), SpeechModel::Small);
    }
}
