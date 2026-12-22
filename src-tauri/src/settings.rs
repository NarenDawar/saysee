//! Settings file: JSON in the app config directory.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hotkey::{Mode, Trigger};
use crate::voice::model::SpeechModel;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub trigger: Trigger,
    pub mode: Mode,
    pub microphone: String,
    pub speech_model: SpeechModel,
    pub type_processes: Vec<String>,
    pub screen_reading: bool,
    pub blocked_apps: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            trigger: Trigger::default(),
            mode: Mode::default(),
            microphone: String::new(),
            speech_model: SpeechModel::default(),
            type_processes: Vec::new(),
            screen_reading: true,
            blocked_apps: vec![
                "1Password.exe".to_string(),
                "Bitwarden.exe".to_string(),
                "KeePass.exe".to_string(),
                "KeePassXC.exe".to_string(),
            ],
        }
    }
}

pub fn load(path: &Path) -> Settings {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => {
            crate::log_warn!("could not read settings file: {e}");
            return Settings::default();
        }
    };
    match serde_json::from_str(&text) {
        Ok(settings) => settings,
        Err(e) => {
            crate::log_warn!("could not parse settings file: {e}");
            Settings::default()
        }
    }
}

pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    const FAILED: &str = "Saysee couldn't save its settings.";
    let fail = || FAILED.to_string();

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            crate::log_error!("could not create settings directory: {e}");
            fail()
        })?;
    }

    let json = serde_json::to_string_pretty(s).map_err(|e| {
        crate::log_error!("could not serialize settings: {e}");
        fail()
    })?;

    let mut tmp_name = path.as_os_str().to_os_string();
    tmp_name.push(".tmp");
    let tmp = PathBuf::from(tmp_name);

    fs::write(&tmp, json).map_err(|e| {
        crate::log_error!("could not write settings: {e}");
        fail()
    })?;

    fs::rename(&tmp, path).map_err(|e| {
        crate::log_error!("could not replace settings: {e}");
        let _ = fs::remove_file(&tmp);
        fail()
    })?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_loads_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(load(&path), Settings::default());
    }

    #[test]
    fn corrupt_file_loads_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(load(&path), Settings::default());
    }

    #[test]
    fn partial_json_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"mode":"toggle"}"#).unwrap();
        let settings = load(&path);
        assert_eq!(settings.mode, Mode::Toggle);
        assert_eq!(settings.trigger, Trigger::RightCtrl);
        assert_eq!(settings.microphone, "");
        assert_eq!(settings.speech_model, SpeechModel::Small);
        assert!(settings.type_processes.is_empty());
        assert!(settings.screen_reading);
        assert_eq!(
            settings.blocked_apps,
            [
                "1Password.exe",
                "Bitwarden.exe",
                "KeePass.exe",
                "KeePassXC.exe"
            ]
        );
    }

    #[test]
    fn loads_m1_settings_with_new_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{"trigger":"rightAlt","mode":"toggle","microphone":"USB Mic","speechModel":"base","typeProcesses":["a.exe"]}"#,
        )
        .unwrap();
        let settings = load(&path);
        assert_eq!(settings.trigger, Trigger::RightAlt);
        assert_eq!(settings.mode, Mode::Toggle);
        assert_eq!(settings.microphone, "USB Mic");
        assert_eq!(settings.speech_model, SpeechModel::Base);
        assert_eq!(settings.type_processes, ["a.exe"]);
        assert!(settings.screen_reading);
        assert_eq!(
            settings.blocked_apps,
            [
                "1Password.exe",
                "Bitwarden.exe",
                "KeePass.exe",
                "KeePassXC.exe"
            ]
        );
    }

    #[test]
    fn empty_blocked_apps_stays_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"blockedApps":[]}"#).unwrap();
        let settings = load(&path);
        assert!(settings.blocked_apps.is_empty());
        assert!(settings.screen_reading);
    }

    #[test]
    fn save_then_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.json");
        let settings = Settings {
            trigger: Trigger::RightAlt,
            mode: Mode::Toggle,
            microphone: "USB Mic".to_string(),
            speech_model: SpeechModel::Base,
            type_processes: vec!["WindowsTerminal.exe".to_string()],
            screen_reading: false,
            blocked_apps: vec!["Custom.exe".to_string()],
        };
        save(&path, &settings).unwrap();
        assert_eq!(load(&path), settings);
        assert!(!path.with_file_name("settings.json.tmp").exists());
    }

    #[test]
    fn json_fields_are_camel_case() {
        let settings = Settings {
            type_processes: vec!["a.exe".to_string()],
            blocked_apps: vec!["b.exe".to_string()],
            ..Settings::default()
        };
        let value = serde_json::to_value(&settings).unwrap();
        assert!(value.get("speechModel").is_some());
        assert!(value.get("typeProcesses").is_some());
        assert!(value.get("screenReading").is_some());
        assert!(value.get("blockedApps").is_some());
        assert!(value.get("speech_model").is_none());
        assert!(value.get("type_processes").is_none());
        assert!(value.get("screen_reading").is_none());
        assert!(value.get("blocked_apps").is_none());
    }
}
