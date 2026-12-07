//! Настройки и данные программы: %LOCALAPPDATA%\ProryvSoundpad.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{env, fs, path::Path, path::PathBuf};

pub fn data_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("ProryvSoundpad")
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Наушники/колонки: имя устройства, "" — устройство Windows по умолчанию.
    pub out_device: String,
    /// Настоящий микрофон, "" — по умолчанию (CABLE Output никогда не берём).
    pub mic_device: String,
    /// Громкость звуков у себя в наушниках и в микрофоне, 0–100.
    pub vol_self: u32,
    pub vol_mic: u32,
    /// Пропускать свой голос в виртуальный микрофон.
    pub mic_passthrough: bool,
    /// Горячая клавиша «Остановить все».
    pub stop_hotkey: String,
    /// Крестик прячет окно в трей, а не закрывает программу.
    pub close_to_tray: bool,
    /// "ask" | "on" | "off": без согласия программа в интернет не ходит.
    pub check_updates: String,
    /// "system" | "ru" | "en"
    pub language: String,
    // Внешний вид — как в Proryv
    pub theme: String,
    pub accent: String,
    pub backdrop: String,
    pub bg_image: String,
    pub bg_dim: u32,
    pub animations: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            out_device: String::new(),
            mic_device: String::new(),
            vol_self: 60,
            vol_mic: 80,
            mic_passthrough: true,
            stop_hotkey: "Ctrl+Alt+Backspace".into(),
            close_to_tray: true,
            check_updates: "ask".into(),
            language: "system".into(),
            theme: "dark".into(),
            accent: "#ffffff".into(),
            backdrop: "none".into(),
            bg_image: String::new(),
            bg_dim: 60,
            animations: true,
        }
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Пишем через временный файл и держим копию прошлой целой версии: битый файл не потеряет данные.
pub fn write_json<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> std::io::Result<()> {
    fs::create_dir_all(data_dir())?;
    let json = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    if read_json::<T>(path).is_some() {
        let _ = fs::copy(path, path.with_extension("bak"));
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, json)?;
    fs::rename(&tmp, path)
}

pub fn load_or_backup<T: DeserializeOwned + Default>(path: &Path) -> T {
    read_json(path).or_else(|| read_json(&path.with_extension("bak"))).unwrap_or_default()
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }
    pub fn load() -> Self {
        load_or_backup(&Self::path())
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_json(&Self::path(), self)
    }
}
