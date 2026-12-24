//! Библиотека одним файлом: обычный zip, внутри `library.json` и папка `sounds`.
//!
//! Архив может прийти от кого угодно, поэтому имена из него никогда не становятся путями на диске:
//! звук записывается под нашим номером, из имени берётся только расширение из короткого списка.

use crate::library::{next_id, sanitize, AddReport, Folder, Library, Sound, EXTENSIONS, MAX_FILE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Seek, Write};
use std::{fs, path::Path, path::PathBuf};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

const FORMAT: &str = "proryv-soundpad";
const NOT_OURS: &str = "Это не библиотека Proryv Soundpad";
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;
const MAX_SOUNDS: usize = 5000;
/// Сколько всего можно распаковать за один импорт — чтобы архив-бомба не заняла диск.
const MAX_TOTAL: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    #[serde(default)]
    folders: Vec<Folder>,
    sounds: Vec<Sound>,
}

/// Сколько звуков записано. Файл появляется под своим именем, только когда готов целиком.
pub fn write(lib: &Library, dest: &Path) -> Result<usize, String> {
    let tmp = dest.with_extension("zip.part");
    let r = write_to(lib, &tmp).and_then(|n| fs::rename(&tmp, dest).map(|_| n).map_err(|e| e.to_string()));
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

fn write_to(lib: &Library, path: &Path) -> Result<usize, String> {
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let mut z = ZipWriter::new(fs::File::create(path).map_err(|x| e(&x))?);
    // mp3 и ogg уже сжаты — второй раз их жать без толку.
    let opt = |deflate| SimpleFileOptions::default().compression_method(if deflate { CompressionMethod::Deflated } else { CompressionMethod::Stored });
    let mut sounds = Vec::new();
    for s in &lib.sounds {
        // Файла нет на диске — такой звук и не играет, переносить нечего.
        let Ok(mut f) = fs::File::open(lib.file_path(s)) else { continue };
        z.start_file(format!("sounds/{}", s.file), opt(s.file.ends_with(".wav"))).map_err(|x| e(&x))?;
        std::io::copy(&mut f, &mut z).map_err(|x| e(&x))?;
        sounds.push(s.clone());
    }
    let n = sounds.len();
    let m = Manifest { format: FORMAT.into(), folders: lib.folders.clone(), sounds };
    z.start_file("library.json", opt(true)).map_err(|x| e(&x))?;
    z.write_all(&serde_json::to_vec_pretty(&m).map_err(|x| e(&x))?).map_err(|x| e(&x))?;
    z.finish().map_err(|x| e(&x))?;
    Ok(n)
}

/// Прочитанный архив: файлы уже лежат в папке звуков, но в библиотеку ещё не добавлены.
#[derive(Debug, Default)]
pub struct Incoming {
    pub folders: Vec<Folder>,
    pub sounds: Vec<Sound>,
    pub skipped: Vec<(String, String)>,
    pub same: usize,
}

fn hash_file(p: &Path) -> Option<[u8; 32]> {
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(p).ok()?, &mut h).ok()?;
    Some(h.finalize().into())
}

/// Имя файла звука внутри архива: одно имя без папок и только с известным расширением.
fn safe_ext(file: &str) -> Option<&'static str> {
    if file.contains(['/', '\\', ':', '\0']) || file.contains("..") {
        return None;
    }
    let (stem, ext) = file.rsplit_once('.')?;
    let ext = ext.to_lowercase();
    EXTENSIONS.iter().copied().find(|e| *e == ext && !stem.is_empty())
}

/// `have` — снимок текущей библиотеки: точно такие же звуки второй раз не добавляем.
pub fn read(src: &Path, have: &Library) -> Result<Incoming, String> {
    let dir = have.sounds_dir();
    let file = fs::File::open(src).map_err(|_| "Файл не найден")?;
    let mut zip = ZipArchive::new(file).map_err(|_| NOT_OURS)?;
    let m: Manifest = {
        let f = zip.by_name("library.json").map_err(|_| NOT_OURS)?;
        let mut b = Vec::new();
        f.take(MAX_MANIFEST).read_to_end(&mut b).map_err(|_| NOT_OURS)?;
        serde_json::from_slice(&b).map_err(|_| NOT_OURS)?
    };
    if m.format != FORMAT || m.sounds.len() > MAX_SOUNDS {
        return Err(NOT_OURS.into());
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut old: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for s in &have.sounds {
        let p = have.file_path(s);
        if let Ok(meta) = fs::metadata(&p) {
            old.entry(meta.len()).or_default().push(p);
        }
    }
    let mut res = Incoming { folders: m.folders, ..Default::default() };
    let mut left = MAX_TOTAL;
    for mut s in m.sounds {
        sanitize(&mut s);
        match unpack(&mut zip, &s, &dir, &mut left) {
            Err(e) => res.skipped.push((s.name, e)),
            Ok((id, path)) => {
                let twins = fs::metadata(&path).ok().and_then(|m| old.get(&m.len()));
                let same = twins.is_some_and(|t| {
                    let h = hash_file(&path);
                    t.iter().any(|p| hash_file(p) == h)
                });
                if same {
                    let _ = fs::remove_file(&path);
                    res.same += 1;
                    continue;
                }
                s.id = id;
                s.file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                res.sounds.push(s);
            }
        }
    }
    Ok(res)
}

fn unpack<R: Read + Seek>(zip: &mut ZipArchive<R>, s: &Sound, dir: &Path, left: &mut u64) -> Result<(u64, PathBuf), String> {
    let ext = safe_ext(&s.file).ok_or("Недопустимое имя файла в архиве")?;
    let entry = zip.by_name(&format!("sounds/{}", s.file)).map_err(|_| "Файл не найден")?;
    let id = next_id();
    let path = dir.join(format!("{id}.{ext}"));
    let done = (|| {
        let mut out = fs::File::create(&path).map_err(|e| e.to_string())?;
        // Размеру, записанному в архиве, не верим — считаем то, что распаковалось.
        let n = std::io::copy(&mut entry.take(MAX_FILE.min(*left) + 1), &mut out).map_err(|_| "Архив повреждён")?;
        if n > MAX_FILE {
            return Err("Файл больше 50 МБ".to_string());
        }
        *left = left.checked_sub(n).ok_or("Архив слишком большой")?;
        crate::decode::probe(&path)
    })();
    if let Err(e) = done {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    Ok((id, path))
}

/// Добавляет прочитанное в библиотеку. `free` решает, свободно ли сочетание клавиш.
pub fn merge(lib: &mut Library, inc: Incoming, mut free: impl FnMut(&Library, &str) -> bool) -> AddReport {
    let mut rep = AddReport { added: inc.sounds.len(), skipped: inc.skipped, same: inc.same, keys_lost: 0 };
    // Папка с таким же именем уже есть — складываем туда.
    let mut map = HashMap::new();
    for f in inc.folders {
        if !inc.sounds.iter().any(|s| s.folder == f.id) || f.id == 0 {
            continue;
        }
        let same = crate::library::clean_name(&f.name)
            .ok()
            .and_then(|n| lib.folders.iter().find(|x| x.name.to_lowercase() == n.to_lowercase()).map(|x| x.id));
        if let Some(id) = same.or_else(|| lib.name_folder(0, &f.name).ok()) {
            map.insert(f.id, id);
        }
    }
    for mut s in inc.sounds {
        s.folder = map.get(&s.folder).copied().unwrap_or(0);
        if !s.hotkey.is_empty() && !free(lib, &s.hotkey) {
            s.hotkey.clear();
            rep.keys_lost += 1;
        }
        lib.sounds.push(s);
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::tests::wav;
    use crate::library::tests::temp;

    fn zip_with(path: &Path, manifest: &str, files: &[(&str, &[u8])]) {
        let mut z = ZipWriter::new(fs::File::create(path).unwrap());
        let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (n, b) in files {
            z.start_file(*n, o).unwrap();
            z.write_all(b).unwrap();
        }
        z.start_file("library.json", o).unwrap();
        z.write_all(manifest.as_bytes()).unwrap();
        z.finish().unwrap();
    }

    fn wav_bytes(d: &Path, level: i16) -> Vec<u8> {
        let p = d.join("tmp.wav");
        wav(&p, 800, |_| level);
        fs::read(p).unwrap()
    }

    fn count(d: &Path) -> usize {
        fs::read_dir(d).map(|r| r.count()).unwrap_or(0)
    }

    #[test]
    fn export_then_import_on_another_pc() {
        let a = temp("export");
        let mut la = Library::load_from(a.clone());
        wav(&a.join("one.wav"), 800, |i| i as i16);
        wav(&a.join("two.wav"), 900, |i| i as i16);
        let f = la.name_folder(0, "Мемы").unwrap();
        let (s, _) = crate::library::import_files(&la.sounds_dir(), &[a.join("one.wav"), a.join("two.wav")], f);
        la.sounds = s;
        la.sounds[0].hotkey = "F5".into();
        la.sounds[1].hotkey = "F6".into();
        (la.sounds[1].start_ms, la.sounds[1].end_ms, la.sounds[1].repeat, la.sounds[1].hold, la.sounds[1].gain_db) = (10, 90, true, true, -4.5);
        let file = a.join("lib.zip");
        assert_eq!(write(&la, &file).unwrap(), 2);

        let b = temp("import");
        let mut lb = Library::load_from(b.clone());
        let own = lb.name_folder(0, "мемы").unwrap();
        let inc = read(&file, &lb).unwrap();
        let rep = merge(&mut lb, inc, |_, k| k != "F5");
        assert_eq!((rep.added, rep.skipped.len(), rep.same, rep.keys_lost), (2, 0, 0, 1));
        assert_eq!(lb.folders.len(), 1);
        let (x, y) = (&lb.sounds[0], &lb.sounds[1]);
        assert_eq!((x.name.as_str(), x.hotkey.as_str(), x.folder), ("one", "", own));
        assert_eq!((y.hotkey.as_str(), y.start_ms, y.end_ms, y.repeat, y.hold, y.gain_db), ("F6", 10, 90, true, true, -4.5));
        assert_ne!(y.id, la.sounds[1].id);
        assert_eq!(fs::read(lb.file_path(y)).unwrap(), fs::read(a.join("two.wav")).unwrap());

        // Второй раз тот же файл ничего не удваивает и не оставляет мусора.
        let inc = read(&file, &lb).unwrap();
        assert_eq!((inc.same, inc.sounds.len()), (2, 0));
        assert_eq!(count(&lb.sounds_dir()), 2);
    }

    #[test]
    fn bad_paths_never_leave_library() {
        let d = temp("evil");
        let have = Library::load_from(d.join("data"));
        let good = wav_bytes(&d, 1000);
        let evil = ["../evil.wav", "..\\evil.wav", "..\\..\\evil.wav", "C:\\evil.wav", "C:evil.wav", "/evil.wav", "a/b.wav", "x.wav:ads.wav", "run.exe", "library.json", "", ".wav", "..wav"];
        let mut sounds: Vec<_> = evil.iter().map(|f| serde_json::json!({ "id": 1, "name": f, "file": f })).collect();
        sounds.push(serde_json::json!({ "id": 2, "name": "  ок\n ", "file": "CON.wav", "gain_db": 900.0, "start_ms": 500, "end_ms": 1, "folder": 42 }));
        let m = serde_json::json!({ "format": FORMAT, "folders": [{ "id": 42, "name": "../../x" }], "sounds": sounds }).to_string();
        let names: Vec<String> = evil.iter().map(|f| format!("sounds/{f}")).collect();
        let mut files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), good.as_slice())).collect();
        files.push(("sounds/CON.wav", &good));
        files.push(("../outside.wav", &good));
        let z = d.join("evil.zip");
        zip_with(&z, &m, &files);

        let before = count(&d);
        let mut have = have;
        let inc = read(&z, &have).unwrap();
        assert_eq!((inc.sounds.len(), inc.skipped.len()), (1, evil.len()));
        let rep = merge(&mut have, inc, |_, _| true);
        assert_eq!(rep.added, 1);
        let s = &have.sounds[0];
        assert_eq!(s.file, format!("{}.wav", s.id), "имя файла наше, не из архива");
        assert_eq!((s.name.as_str(), s.gain_db, s.start_ms, s.end_ms), ("ок", crate::settings::DB_MAX, 0, 0));
        // Папка — только подпись в списке, на диске её нет.
        assert_eq!(have.folders[0].name, "../../x");
        assert_eq!(count(&have.sounds_dir()), 1);
        assert_eq!(count(&d.join("data")), 1, "в папке данных только sounds");
        assert_eq!(count(&d), before + 1);
        assert!(!d.parent().unwrap().join("evil.wav").exists() && !d.parent().unwrap().join("outside.wav").exists());
    }

    #[test]
    fn foreign_and_damaged_archives_are_refused() {
        let d = temp("foreign");
        let have = Library::load_from(d.join("data"));
        let z = d.join("a.zip");
        fs::write(&z, "not a zip").unwrap();
        assert_eq!(read(&z, &have).unwrap_err(), NOT_OURS);
        zip_with(&z, r#"{ "sounds": [] }"#, &[]);
        assert_eq!(read(&z, &have).unwrap_err(), NOT_OURS);
        // Не звук под видом звука, звук без файла и слишком большой файл — пропускаем, мусора не остаётся.
        let m = serde_json::json!({ "format": FORMAT, "sounds": [
            { "id": 1, "name": "a", "file": "a.mp3" }, { "id": 2, "name": "b", "file": "b.wav" }, { "id": 3, "name": "c", "file": "c.wav" } ] });
        let huge = vec![0u8; MAX_FILE as usize + 10];
        zip_with(&z, &m.to_string(), &[("sounds/a.mp3", b"MZ not audio"), ("sounds/c.wav", &huge)]);
        let inc = read(&z, &have).unwrap();
        assert_eq!((inc.sounds.len(), inc.skipped.len()), (0, 3));
        assert_eq!(inc.skipped[2].1, "Файл больше 50 МБ");
        assert_eq!(count(&have.sounds_dir()), 0);
    }
}
