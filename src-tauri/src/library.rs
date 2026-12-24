//! Библиотека звуков. Файлы копируются к себе, чтобы звук не пропал,
//! если пользователь удалит или переместит оригинал.
//!
//! Долгая работа (копирование, архив) отделена от самой библиотеки: `import_files` и `pack::read`
//! возвращают готовые звуки, а в список они попадают уже потом — чтобы никого не держать на замке.

use crate::decode::Trim;
use crate::settings::{clamp_db, data_dir, load_or_backup, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{fs, path::Path, path::PathBuf};

pub const EXTENSIONS: &[&str] = &["mp3", "wav", "ogg"];
pub const MAX_FILE: u64 = 50 * 1024 * 1024;
const MAX_NAME: usize = 80;
/// 0 — до папок и обрезки (версии 0.1.x), 1 — с 0.2.0.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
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
    /// Папка в библиотеке, 0 — без папки.
    #[serde(default)]
    pub folder: u64,
    /// Обрезка, мс от начала файла. Конец 0 — до конца. Сам файл не меняется.
    #[serde(default)]
    pub start_ms: u64,
    #[serde(default)]
    pub end_ms: u64,
    /// Играть по кругу, пока не остановят.
    #[serde(default)]
    pub repeat: bool,
    /// Играть, только пока держат клавишу.
    #[serde(default)]
    pub hold: bool,
}

impl Sound {
    pub fn trim(&self) -> Trim {
        Trim { start: self.start_ms, end: self.end_ms }
    }

    fn set_trim(&mut self, start: u64, end: u64) {
        // Меньше 50 мс не услышать; такая обрезка — ошибка, а не желание.
        let ok = end == 0 || end >= start + 50;
        (self.start_ms, self.end_ms) = if ok { (start, end) } else { (0, 0) };
    }
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub struct Folder {
    pub id: u64,
    pub name: String,
}

/// Порядок звуков и папок — порядок в списках.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Library {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub folders: Vec<Folder>,
    pub sounds: Vec<Sound>,
    #[serde(skip)]
    dir: PathBuf,
}

#[derive(Serialize, Default, Debug)]
pub struct AddReport {
    pub added: usize,
    /// Имена файлов, которые не подошли, и почему.
    pub skipped: Vec<(String, String)>,
    /// Импорт: уже были в библиотеке.
    pub same: usize,
    /// Импорт: клавиши, которые заняты и поэтому не перенесены.
    pub keys_lost: usize,
}

/// Что можно поменять в окне настроек звука.
#[derive(Deserialize)]
pub struct Edit {
    pub name: String,
    pub folder: u64,
    pub start_ms: u64,
    pub end_ms: u64,
    pub repeat: bool,
    pub hold: bool,
}

pub fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    if name.is_empty() { Err("Название не может быть пустым".into()) } else { Ok(name) }
}

/// Номера звуков и папок не повторяются, даже если добавлять из двух мест сразу.
static LAST_ID: AtomicU64 = AtomicU64::new(0);

pub fn next_id() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    LAST_ID.fetch_max(now, Relaxed);
    LAST_ID.fetch_add(1, Relaxed) + 1
}

impl Library {
    pub fn load() -> Self {
        Self::load_from(data_dir())
    }

    pub fn load_from(dir: PathBuf) -> Self {
        let path = dir.join("library.json");
        if path.exists() && read_json::<Self>(&path).is_none() {
            // Файл повреждён: дальше возьмём копию, но и сам файл не затираем.
            let _ = fs::copy(&path, dir.join("library.broken.json"));
        }
        let mut lib: Self = load_or_backup(&path);
        if lib.version < VERSION {
            if path.exists() {
                // Библиотека из 0.1.x — оставляем её копию на случай возврата к старой версии.
                let _ = fs::copy(&path, dir.join("library-0.1.json"));
            }
            lib.version = VERSION;
        }
        let known: Vec<u64> = lib.folders.iter().map(|f| f.id).collect();
        for s in &mut lib.sounds {
            if !known.contains(&s.folder) {
                s.folder = 0;
            }
        }
        let max = lib.sounds.iter().map(|s| s.id).chain(known).max().unwrap_or(0);
        LAST_ID.fetch_max(max, Relaxed);
        lib.dir = dir;
        lib
    }

    pub fn save(&self) -> Result<(), String> {
        write_json(&self.dir.join("library.json"), self).map_err(|e| e.to_string())
    }

    pub fn sounds_dir(&self) -> PathBuf {
        self.dir.join("sounds")
    }

    pub fn file_path(&self, s: &Sound) -> PathBuf {
        self.sounds_dir().join(&s.file)
    }

    pub fn get(&self, id: u64) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Result<&mut Sound, String> {
        self.sounds.iter_mut().find(|s| s.id == id).ok_or_else(|| "Звук не найден".into())
    }

    fn has_folder(&self, id: u64) -> bool {
        id == 0 || self.folders.iter().any(|f| f.id == id)
    }

    pub fn edit(&mut self, id: u64, e: Edit) -> Result<(), String> {
        let name = clean_name(&e.name)?;
        let folder = if self.has_folder(e.folder) { e.folder } else { 0 };
        let s = self.get_mut(id)?;
        (s.name, s.folder, s.repeat, s.hold) = (name, folder, e.repeat, e.hold);
        s.set_trim(e.start_ms, e.end_ms);
        Ok(())
    }

    /// Ставит звук перед звуком `target` или сразу после него.
    pub fn move_sound(&mut self, id: u64, target: u64, after: bool) -> Result<(), String> {
        let from = self.sounds.iter().position(|s| s.id == id).ok_or("Звук не найден")?;
        if id == target {
            return Ok(());
        }
        if self.get(target).is_none() {
            return Err("Звук не найден".into());
        }
        let s = self.sounds.remove(from);
        let to = self.sounds.iter().position(|s| s.id == target).unwrap_or(0);
        self.sounds.insert(to + after as usize, s);
        Ok(())
    }

    pub fn set_folder(&mut self, id: u64, folder: u64) -> Result<(), String> {
        if !self.has_folder(folder) {
            return Err("Папка не найдена".into());
        }
        self.get_mut(id)?.folder = folder;
        Ok(())
    }

    /// Новая папка (`id` = 0) или новое имя у существующей.
    pub fn name_folder(&mut self, id: u64, name: &str) -> Result<u64, String> {
        let name = clean_name(name)?;
        if self.folders.iter().any(|f| f.id != id && f.name.to_lowercase() == name.to_lowercase()) {
            return Err("Папка с таким названием уже есть".into());
        }
        if id == 0 {
            let id = next_id();
            self.folders.push(Folder { id, name });
            return Ok(id);
        }
        self.folders.iter_mut().find(|f| f.id == id).ok_or("Папка не найдена")?.name = name;
        Ok(id)
    }

    /// Звуки из удалённой папки остаются в библиотеке.
    pub fn remove_folder(&mut self, id: u64) {
        self.folders.retain(|f| f.id != id);
        self.sounds.iter_mut().filter(|s| s.folder == id).for_each(|s| s.folder = 0);
    }

    /// Убирает звук из списка и возвращает его файл — удалять его надо после сохранения.
    pub fn remove(&mut self, id: u64) -> Option<PathBuf> {
        let i = self.sounds.iter().position(|s| s.id == id)?;
        let s = self.sounds.remove(i);
        Some(self.file_path(&s))
    }
}

/// Копирует файлы в папку звуков. В библиотеку их добавляет вызывающий.
pub fn import_files(dir: &Path, paths: &[PathBuf], folder: u64) -> (Vec<Sound>, Vec<(String, String)>) {
    let (mut sounds, mut skipped) = (Vec::new(), Vec::new());
    let _ = fs::create_dir_all(dir);
    for p in paths {
        match import_one(dir, p, folder) {
            Ok(s) => sounds.push(s),
            Err(e) => skipped.push((p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), e)),
        }
    }
    (sounds, skipped)
}

fn import_one(dir: &Path, src: &Path, folder: u64) -> Result<Sound, String> {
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
    let id = next_id();
    let file = format!("{id}.{ext}");
    fs::copy(src, dir.join(&file)).map_err(|e| format!("Не удалось скопировать: {e}"))?;
    let name = src.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file.clone());
    Ok(Sound { id, name, file, folder, ..Default::default() })
}

/// Приводит звук из чужого файла к допустимым значениям.
pub fn sanitize(s: &mut Sound) {
    s.name = clean_name(&s.name).unwrap_or_else(|_| "?".into());
    s.gain_db = clamp_db(s.gain_db);
    s.set_trim(s.start_ms, s.end_ms);
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Пустая временная папка: настоящую библиотеку тесты не трогают.
    pub fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("proryv-soundpad-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn ids(l: &Library) -> Vec<u64> {
        l.sounds.iter().map(|s| s.id).collect()
    }

    pub fn lib(dir: PathBuf, n: u64) -> Library {
        let mut l = Library::load_from(dir);
        l.sounds = (1..=n).map(|id| Sound { id, name: format!("s{id}"), file: format!("{id}.wav"), ..Default::default() }).collect();
        l
    }

    const OLD: &str = r#"{ "sounds": [
        { "id": 1796852304802, "name": "Первый", "file": "1796852304802.mp3", "hotkey": "Ctrl+Alt+Digit1", "gain_db": 12.0 },
        { "id": 1796852339747, "name": "Второй", "file": "1796852339747.ogg" } ] }"#;

    #[test]
    fn library_from_0_1_opens_without_losses() {
        let d = temp("migrate");
        fs::write(d.join("library.json"), OLD).unwrap();
        let l = Library::load_from(d.clone());
        assert_eq!(l.sounds.len(), 2);
        let s = &l.sounds[0];
        assert_eq!((s.id, s.name.as_str(), s.file.as_str()), (1796852304802, "Первый", "1796852304802.mp3"));
        assert_eq!((s.hotkey.as_str(), s.gain_db), ("Ctrl+Alt+Digit1", 12.0));
        assert_eq!((s.folder, s.trim(), s.repeat, s.hold), (0, Trim::default(), false, false));
        // Сохранили дважды (копия .bak уже новая) — старая библиотека всё равно цела.
        l.save().unwrap();
        l.save().unwrap();
        assert_eq!(fs::read_to_string(d.join("library-0.1.json")).unwrap(), OLD);
        let again = Library::load_from(d.clone());
        assert_eq!((again.version, &again.sounds), (VERSION, &l.sounds));
        // Второй запуск копию старой библиотеки не перезаписывает.
        assert_eq!(fs::read_to_string(d.join("library-0.1.json")).unwrap(), OLD);
        assert!(next_id() > 1796852339747);
    }

    #[test]
    fn broken_library_is_kept_and_backup_is_used() {
        let d = temp("broken");
        fs::write(d.join("library.json"), "{ обрыв").unwrap();
        fs::write(d.join("library.bak"), OLD).unwrap();
        let l = Library::load_from(d.clone());
        assert_eq!(l.sounds.len(), 2);
        l.save().unwrap();
        assert_eq!(fs::read_to_string(d.join("library.broken.json")).unwrap(), "{ обрыв");
    }

    #[test]
    fn order_changes_and_survives_restart() {
        let d = temp("order");
        let mut l = lib(d.clone(), 4);
        l.move_sound(4, 1, false).unwrap();
        assert_eq!(ids(&l), [4, 1, 2, 3]);
        l.move_sound(4, 2, true).unwrap();
        assert_eq!(ids(&l), [1, 2, 4, 3]);
        l.move_sound(1, 3, true).unwrap();
        assert_eq!(ids(&l), [2, 4, 3, 1]);
        l.move_sound(2, 2, true).unwrap();
        assert!(l.move_sound(2, 99, true).is_err());
        assert!(l.move_sound(99, 2, true).is_err());
        assert_eq!(ids(&l), [2, 4, 3, 1]);
        l.save().unwrap();
        assert_eq!(ids(&Library::load_from(d)), [2, 4, 3, 1]);
    }

    #[test]
    fn folders_never_lose_sounds() {
        let d = temp("folders");
        let mut l = lib(d.clone(), 3);
        let f = l.name_folder(0, "  Мемы ").unwrap();
        assert!(l.name_folder(0, "мемы").is_err());
        assert!(l.name_folder(0, " ").is_err());
        l.set_folder(1, f).unwrap();
        assert!(l.set_folder(1, 12345).is_err());
        l.name_folder(f, "Смех").unwrap();
        l.save().unwrap();
        let mut l = Library::load_from(d.clone());
        assert_eq!((l.folders[0].name.as_str(), l.sounds[0].folder), ("Смех", f));
        l.remove_folder(f);
        assert_eq!((l.sounds.len(), l.sounds[0].folder), (3, 0));
        // Ссылка на несуществующую папку не прячет звук.
        l.sounds[2].folder = 777;
        l.save().unwrap();
        assert_eq!(Library::load_from(d).sounds[2].folder, 0);
    }

    #[test]
    fn edit_rejects_nonsense_trim() {
        let mut l = lib(temp("edit"), 1);
        let e = |start_ms, end_ms| Edit { name: "x".into(), folder: 5, start_ms, end_ms, repeat: true, hold: true };
        l.edit(1, e(500, 2000)).unwrap();
        assert_eq!((l.sounds[0].trim(), l.sounds[0].folder), (Trim { start: 500, end: 2000 }, 0));
        assert!(l.sounds[0].repeat && l.sounds[0].hold);
        l.edit(1, e(2000, 500)).unwrap();
        assert_eq!(l.sounds[0].trim(), Trim::default());
    }

    #[test]
    fn files_are_copied_and_bad_ones_reported() {
        let d = temp("add");
        crate::decode::tests::wav(&d.join("Гудок.wav"), 800, |i| i as i16);
        fs::write(d.join("x.txt"), "x").unwrap();
        fs::write(d.join("fake.mp3"), "not audio").unwrap();
        let (s, bad) = import_files(&d.join("sounds"), &[d.join("Гудок.wav"), d.join("x.txt"), d.join("fake.mp3"), d.join("нет.wav")], 7);
        assert_eq!((s.len(), bad.len()), (1, 3));
        assert_eq!((s[0].name.as_str(), s[0].folder), ("Гудок", 7));
        assert!(d.join("sounds").join(&s[0].file).is_file());
        assert_eq!(fs::read_dir(d.join("sounds")).unwrap().count(), 1);
    }
}
