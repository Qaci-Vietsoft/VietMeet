//! Environment options and the small settings file.
use std::path::PathBuf;

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct Config {
    /// `VIETMEET_API_URL`
    pub api_url: String,
    /// `VIETMEET_DATA_DIR` (or `FECO_APP_DATA_DIR`): use one per app instance.
    pub data_dir: PathBuf,
    /// Test option `VIETMEET_SYNTHETIC_MEDIA=1`: generated picture and tone, no devices.
    pub synthetic: bool,
    /// Screen development without a server (`VIETMEET_FAKE=1`).
    pub fake: bool,
    /// Prefill and test automation: `VIETMEET_NAME`, `VIETMEET_EMAIL`.
    pub name: Option<String>,
    pub email: Option<String>,
    /// `VIETMEET_MIC_OFF=1`: start with the microphone muted.
    pub mic_off: bool,
    /// `VIETMEET_THEME=light|dark`
    pub dark: Option<bool>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn flag(name: &str) -> bool {
    var(name).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub(crate) fn default_data_dir() -> PathBuf {
    let home = || PathBuf::from(var("HOME").unwrap_or_else(|| ".".into()));
    let base = if cfg!(target_os = "windows") {
        var("APPDATA").map(PathBuf::from).unwrap_or_else(home)
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else {
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".local/share"))
    };
    base.join("vietmeet")
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            api_url: var("VIETMEET_API_URL").unwrap_or_else(|| {
                option_env!("VIETMEET_PACKAGED_API_URL")
                    .unwrap_or("http://127.0.0.1:18080")
                    .into()
            }),
            data_dir: var("FECO_APP_DATA_DIR")
                .or_else(|| var("VIETMEET_DATA_DIR"))
                .map(PathBuf::from)
                .unwrap_or_else(default_data_dir),
            synthetic: flag("VIETMEET_SYNTHETIC_MEDIA"),
            fake: flag("VIETMEET_FAKE"),
            name: var("VIETMEET_NAME"),
            email: var("VIETMEET_EMAIL"),
            mic_off: flag("VIETMEET_MIC_OFF"),
            dark: var("VIETMEET_THEME").map(|v| v == "dark"),
        }
    }
}

/// `~/Videos/VietMeet` (`~/Movies/VietMeet` on macOS).
pub fn default_recording_folder() -> PathBuf {
    let home = var("USERPROFILE")
        .filter(|_| cfg!(target_os = "windows"))
        .or_else(|| var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| ".".into());
    let videos = if cfg!(target_os = "macos") {
        "Movies"
    } else {
        "Videos"
    };
    home.join(videos).join("VietMeet")
}

/// Choices remembered between runs. No tokens or messages are stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub name: String,
    pub email: String,
    pub dark: Option<bool>,
    pub mic_off: bool,
    pub camera_off: bool,
    pub camera: Option<String>,
    pub microphone: Option<String>,
    /// Where recordings go; the videos folder when unset.
    pub recording_folder: Option<String>,
    pub speaker: Option<String>,
    /// Noise suppression is on unless the user turned it off.
    pub noise_suppression_off: bool,
}

impl Settings {
    pub fn load(dir: &std::path::Path) -> Self {
        let value: Value = std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Self {
            name: text("name").unwrap_or_default(),
            email: text("email").unwrap_or_default(),
            dark: value["dark"].as_bool(),
            mic_off: value["mic_off"].as_bool().unwrap_or(false),
            camera_off: value["camera_off"].as_bool().unwrap_or(false),
            camera: text("camera"),
            microphone: text("microphone"),
            recording_folder: text("recording_folder"),
            speaker: text("speaker"),
            noise_suppression_off: value["noise_suppression_off"].as_bool().unwrap_or(false),
        }
    }

    pub fn save(&self, dir: &std::path::Path) {
        let value = json!({
            "name": self.name,
            "email": self.email,
            "dark": self.dark,
            "mic_off": self.mic_off,
            "camera_off": self.camera_off,
            "camera": self.camera,
            "microphone": self.microphone,
            "recording_folder": self.recording_folder,
            "speaker": self.speaker,
            "noise_suppression_off": self.noise_suppression_off,
        });
        let result = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(dir.join("settings.json"), value.to_string()));
        if let Err(e) = result {
            log::warn!("could not save settings: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = std::env::temp_dir().join(format!("vietmeet-settings-{}", std::process::id()));
        let settings = Settings {
            name: "Nguyễn Thị Ánh".into(),
            email: "anh@vietsoft.vn".into(),
            dark: Some(true),
            mic_off: true,
            noise_suppression_off: true,
            ..Default::default()
        };
        settings.save(&dir);
        assert_eq!(Settings::load(&dir), settings);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
