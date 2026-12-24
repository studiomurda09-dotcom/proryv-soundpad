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
    /// Громкость звуков у себя в наушниках и в микрофоне, дБ: 0 — как в файле.
    pub self_db: f32,
    pub mic_db: f32,
    /// Громкость голоса с настоящего микрофона, дБ.
    pub voice_db: f32,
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
            self_db: -6.0,
            mic_db: 0.0,
            voice_db: 0.0,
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

pub const DB_MIN: f32 = -30.0;
pub const DB_MAX: f32 = 12.0;

pub fn clamp_db(db: f32) -> f32 {
    if db.is_finite() { db.clamp(DB_MIN, DB_MAX) } else { 0.0 }
}

/// дБ → множитель громкости.
pub fn db_gain(db: f32) -> f32 {
    10f32.powf(clamp_db(db) / 20.0)
}

/// До 0.1.2 громкость была ползунком 0–100, громкость = (x/100)². Переводим в дБ с шагом 0,5.
fn percent_to_db(v: u64) -> f32 {
    let g = (v.min(100) as f32 / 100.0).powi(2).max(1e-6);
    clamp_db((20.0 * g.log10() * 2.0).round() / 2.0)
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Пишем через временный файл и держим копию прошлой целой версии: битый файл не потеряет данные.
pub fn write_json<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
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
        let mut s: Self = load_or_backup(&Self::path());
        if let Some(old) = read_json::<serde_json::Value>(&Self::path()).filter(|v| v.get("self_db").is_none()) {
            if let Some(v) = old.get("vol_self").and_then(|v| v.as_u64()) {
                s.self_db = percent_to_db(v);
            }
            if let Some(v) = old.get("vol_mic").and_then(|v| v.as_u64()) {
                s.mic_db = percent_to_db(v);
            }
        }
        s.self_db = clamp_db(s.self_db);
        s.mic_db = clamp_db(s.mic_db);
        s.voice_db = clamp_db(s.voice_db);
        s
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_json(&Self::path(), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_percent_volume_becomes_db() {
        assert_eq!(percent_to_db(100), 0.0);
        assert_eq!(percent_to_db(80), -4.0);
        assert_eq!(percent_to_db(60), -9.0);
        assert_eq!(percent_to_db(0), DB_MIN);
        assert!((db_gain(-6.0) - 0.501).abs() < 0.001);
        assert_eq!(db_gain(40.0), db_gain(DB_MAX));
    }
}
