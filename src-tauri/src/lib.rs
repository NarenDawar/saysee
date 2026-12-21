mod log;

pub mod dictation;
pub mod download;
pub mod hotkey;
pub mod insert;
pub mod settings;
pub mod tray;
pub mod voice;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
