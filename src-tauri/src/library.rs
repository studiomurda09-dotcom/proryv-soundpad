//! Библиотека звуков. Файлы копируются к себе, чтобы звук не пропал,
//! если пользователь удалит или переместит оригинал.

use crate::settings::{data_dir, load_or_backup, write_json};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, path::PathBuf};

pub const EXTENSIONS: &[&str] = &["mp3", "wav", "ogg"];
const MAX_FILE: u64 = 50 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone)]
pub struct Sound {
    pub id: u64,
    pub name: String,
    /// Имя файла в папке sounds.
    pub file: String,
    #[serde(default)]
    pub hotkey: String,
    /// Громкость этого звука, дБ: 0 — как в файле.
    #[serde(default)]
    pub gain_db: f32,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Library {
    pub sounds: Vec<Sound>,
}

#[derive(Serialize, Default)]
pub struct AddReport {
    pub added: usize,
    /// Имена файлов, которые не подошли, и почему.
    pub skipped: Vec<(String, String)>,
}

pub fn sounds_dir() -> PathBuf {
    data_dir().join("sounds")
}

fn path() -> PathBuf {
    data_dir().join("library.json")
}

impl Library {
    pub fn load() -> Self {
        load_or_backup(&path())
    }

    pub fn save(&self) -> Result<(), String> {
        write_json(&path(), self).map_err(|e| e.to_string())
    }

    pub fn get(&self, id: u64) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.id == id)
    }

    pub fn file_path(s: &Sound) -> PathBuf {
        sounds_dir().join(&s.file)
    }

    pub fn add_files(&mut self, paths: &[PathBuf]) -> AddReport {
        let mut rep = AddReport::default();
        let _ = fs::create_dir_all(sounds_dir());
        let mut next = self.sounds.iter().map(|s| s.id).max().unwrap_or(0).max(now_ms());
        for p in paths {
            let shown = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match self.add_one(p, next + 1) {
                Ok(()) => {
                    next += 1;
                    rep.added += 1;
                }
                Err(e) => rep.skipped.push((shown, e)),
            }
        }
        rep
    }

    fn add_one(&mut self, src: &Path, id: u64) -> Result<(), String> {
        let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !EXTENSIONS.contains(&ext.as_str()) {
            return Err("Поддерживаются только mp3, wav и ogg".into());
        }
        let meta = fs::metadata(src).map_err(|_| "Файл не найден".to_string())?;
        if !meta.is_file() {
            return Err("Это папка, а не файл".into());
        }
        if meta.len() > MAX_FILE {
            return Err("Файл больше 50 МБ".into());
        }
        crate::decode::probe(src)?;
        let file = format!("{id}.{ext}");
        fs::copy(src, sounds_dir().join(&file)).map_err(|e| format!("Не удалось скопировать: {e}"))?;
        let name = src.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file.clone());
        self.sounds.push(Sound { id, name, file, hotkey: String::new(), gain_db: 0.0 });
        Ok(())
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.sounds.iter().position(|s| s.id == id) {
            let s = self.sounds.remove(i);
            let _ = fs::remove_file(Self::file_path(&s));
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
