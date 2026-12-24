mod audio;
mod cable;
mod decode;
mod library;
mod pack;
mod settings;
mod updater;

use audio::Audio;
use library::{AddReport, Edit, Folder, Library, Sound};
use serde::Serialize;
use settings::Settings;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::{path::PathBuf, str::FromStr, sync::Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

const APP_NAME: &str = "Proryv Soundpad";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Clone, Copy)]
enum Action {
    Play(u64),
    StopAll,
}

struct AppState {
    audio: Audio,
    lib: Mutex<Library>,
    settings: Mutex<Settings>,
    /// id сочетания → что делать.
    hotkeys: Mutex<HashMap<u32, Action>>,
    /// Сочетания, которые не удалось занять (их держит другая программа).
    failed: Mutex<Vec<String>>,
    /// Звуки, которые играют, пока держат клавишу, и клавишу сейчас держат.
    held: Mutex<HashSet<u64>>,
    /// Клавиши сняты на время записи нового сочетания.
    paused: AtomicBool,
    /// Файлы настроек и библиотеки пишет кто-то один.
    io: Mutex<()>,
}

// Главный поток рисует окно и ловит горячие клавиши, поэтому долгой работы в нём быть не должно:
// диск, сеть и устройства — только через `blocking`. А `lib` и `settings` держим под замком
// лишь на время правки в памяти: их ждёт и главный поток.

type St<'a> = State<'a, AppState>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/* ------------------------------------------------------------ горячие клавиши */

/// Только из главного потока (из других — `rehook`): плагин держит свой замок, пока ждёт главный поток.
fn register_hotkeys(app: &AppHandle) -> Vec<String> {
    let st = app.state::<AppState>();
    release_held(&st);
    st.paused.store(false, Relaxed);
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut wanted: Vec<(String, Action)> =
        lock(&st.lib).sounds.iter().filter(|s| !s.hotkey.is_empty()).map(|s| (s.hotkey.clone(), Action::Play(s.id))).collect();
    let stop = lock(&st.settings).stop_hotkey.clone();
    if !stop.is_empty() {
        wanted.push((stop, Action::StopAll));
    }
    let mut map = HashMap::new();
    let mut failed = Vec::new();
    for (key, action) in wanted {
        match Shortcut::from_str(&key) {
            Ok(sc) if !map.contains_key(&sc.id()) && gs.register(sc).is_ok() => {
                map.insert(sc.id(), action);
            }
            _ => failed.push(key),
        }
    }
    *lock(&st.hotkeys) = map;
    *lock(&st.failed) = failed.clone();
    failed
}

/// Выполняет в главном потоке и ждёт ответа. Нельзя вызывать, держа замок.
fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&AppHandle) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let a = app.clone();
    app.run_on_main_thread(move || drop(tx.send(f(&a)))).ok()?;
    rx.recv().ok()
}

fn rehook(app: &AppHandle) -> Vec<String> {
    on_main(app, register_hotkeys).unwrap_or_default()
}

/// Клавиши перерегистрируют — отпускания уже не услышим, поэтому такие звуки останавливаем.
fn release_held(st: &AppState) {
    let held = std::mem::take(&mut *lock(&st.held));
    held.into_iter().for_each(|id| st.audio.stop(id));
}

/// Запись сочетания прервалась (окно закрыли, спрятали, перезагрузили) — клавиши возвращаем.
fn resume_if_paused(app: &AppHandle) {
    if app.try_state::<AppState>().is_some_and(|st| st.paused.load(Relaxed)) {
        register_hotkeys(app);
    }
}

fn on_hotkey(app: &AppHandle, sc: &Shortcut, state: ShortcutState) {
    let st = app.state::<AppState>();
    let action = lock(&st.hotkeys).get(&sc.id()).copied();
    match (action, state) {
        (Some(Action::Play(id)), ShortcutState::Pressed) => {
            let Some(s) = lock(&st.lib).get(id).cloned() else { return };
            if s.hold {
                lock(&st.held).insert(id);
            }
            // Звук по кругу сам не закончится — второе нажатие его останавливает.
            play_sound(&st, &s, s.repeat && !s.hold);
        }
        (Some(Action::Play(id)), ShortcutState::Released) => {
            if lock(&st.held).remove(&id) {
                st.audio.stop(id);
            }
        }
        (Some(Action::StopAll), ShortcutState::Pressed) => st.audio.stop_all(),
        _ => {}
    }
}

fn play_sound(st: &AppState, s: &Sound, toggle: bool) {
    let path = lock(&st.lib).file_path(s);
    st.audio.play(audio::Play { id: s.id, path, trim: s.trim(), gain_db: s.gain_db, repeat: s.repeat, toggle, preview: false });
}

/// Звуки с клавишами держим наготове — чтобы играли сразу и в первый раз.
fn preload(st: &AppState) {
    let lib = lock(&st.lib);
    let want = lib.sounds.iter().filter(|s| !s.hotkey.is_empty()).map(|s| (s.id, lib.file_path(s), s.trim())).collect();
    drop(lib);
    st.audio.preload(want);
}

/* ------------------------------------------------------------ сохранение */

fn save_library(st: &AppState) -> Result<(), String> {
    let _io = lock(&st.io);
    let lib = lock(&st.lib).clone();
    lib.save()
}

/// Правка библиотеки: меняем в памяти, пишем на диск вне главного потока.
async fn change<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&mut Library) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    blocking(move || {
        let st = app.state::<AppState>();
        let r = f(&mut lock(&st.lib))?;
        save_library(&st)?;
        Ok(r)
    })
    .await?
}

/* ------------------------------------------------------------ команды: библиотека */

#[derive(Serialize)]
struct LibView {
    sounds: Vec<Sound>,
    folders: Vec<Folder>,
    failed: Vec<String>,
}

#[tauri::command]
fn get_library(st: St) -> LibView {
    let lib = lock(&st.lib).clone();
    LibView { sounds: lib.sounds, folders: lib.folders, failed: lock(&st.failed).clone() }
}

fn add_paths(app: &AppHandle, paths: Vec<PathBuf>, folder: u64) -> Result<AddReport, String> {
    let st = app.state::<AppState>();
    let dir = lock(&st.lib).sounds_dir();
    // Копирование может длиться долго — библиотека в это время свободна.
    let (sounds, skipped) = library::import_files(&dir, &paths, folder);
    let rep = AddReport { added: sounds.len(), skipped, ..Default::default() };
    {
        let mut lib = lock(&st.lib);
        for s in sounds {
            let id = s.id;
            lib.sounds.push(Sound { folder: 0, ..s });
            // Папку могли удалить, пока копировали, — тогда звук останется без папки.
            let _ = lib.set_folder(id, folder);
        }
    }
    save_library(&st)?;
    Ok(rep)
}

#[tauri::command]
async fn add_sounds(app: AppHandle, paths: Vec<String>, folder: u64) -> Result<AddReport, String> {
    blocking(move || add_paths(&app, paths.into_iter().map(PathBuf::from).collect(), folder)).await?
}

/// Подпись на языке интерфейса — для окон Windows и меню в трее.
fn label(app: &AppHandle, ru: &'static str, en: &'static str) -> &'static str {
    if english(&lock(&app.state::<AppState>().settings)) { en } else { ru }
}

#[tauri::command]
async fn pick_sounds(app: AppHandle, folder: u64) -> Result<AddReport, String> {
    blocking(move || {
        let files = app
            .dialog()
            .file()
            .add_filter(label(&app, "Звуки (mp3, wav, ogg)", "Sounds (mp3, wav, ogg)"), library::EXTENSIONS)
            .blocking_pick_files()
            .unwrap_or_default();
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
        if paths.is_empty() {
            return Ok(AddReport::default());
        }
        add_paths(&app, paths, folder)
    })
    .await?
}

/// Вся библиотека одним файлом. None — передумали, иначе число звуков.
#[tauri::command]
async fn export_library(app: AppHandle) -> Result<Option<usize>, String> {
    blocking(move || {
        let picked = app
            .dialog()
            .file()
            .add_filter(label(&app, "Библиотека Proryv Soundpad", "Proryv Soundpad library"), &["zip"])
            .set_file_name("Proryv Soundpad.zip")
            .blocking_save_file();
        let Some(dest) = picked.and_then(|f| f.into_path().ok()) else { return Ok(None) };
        let lib = lock(&app.state::<AppState>().lib).clone();
        pack::write(&lib, &dest).map(Some)
    })
    .await?
}

/// Добавляет звуки из файла экспорта к своим. Без `path` спрашивает файл; None — передумали.
#[tauri::command]
async fn import_library(app: AppHandle, path: Option<String>) -> Result<Option<AddReport>, String> {
    blocking(move || {
        let picked = path.map(PathBuf::from).or_else(|| {
            app.dialog()
                .file()
                .add_filter(label(&app, "Библиотека Proryv Soundpad", "Proryv Soundpad library"), &["zip"])
                .blocking_pick_file()
                .and_then(|f| f.into_path().ok())
        });
        let Some(src) = picked else { return Ok(None) };
        let st = app.state::<AppState>();
        let have = lock(&st.lib).clone();
        let incoming = pack::read(&src, &have)?;
        let stop = lock(&st.settings).stop_hotkey.clone();
        let rep = pack::merge(&mut lock(&st.lib), incoming, |lib, key| {
            Shortcut::from_str(key).is_ok() && !same_key(key, &stop) && !lib.sounds.iter().any(|s| same_key(key, &s.hotkey))
        });
        save_library(&st)?;
        rehook(&app);
        preload(&st);
        Ok(Some(rep))
    })
    .await?
}

#[tauri::command]
async fn edit_sound(app: AppHandle, id: u64, edit: Edit) -> Result<(), String> {
    change(app.clone(), move |lib| lib.edit(id, edit)).await?;
    preload(&app.state::<AppState>());
    Ok(())
}

#[tauri::command]
async fn move_sound(app: AppHandle, id: u64, target: u64, after: bool) -> Result<(), String> {
    change(app, move |lib| lib.move_sound(id, target, after)).await
}

#[tauri::command]
async fn set_sound_folder(app: AppHandle, id: u64, folder: u64) -> Result<(), String> {
    change(app, move |lib| lib.set_folder(id, folder)).await
}

/// `id` = 0 — новая папка. Возвращает её номер.
#[tauri::command]
async fn name_folder(app: AppHandle, id: u64, name: String) -> Result<u64, String> {
    change(app, move |lib| lib.name_folder(id, &name)).await
}

#[tauri::command]
async fn remove_folder(app: AppHandle, id: u64) -> Result<(), String> {
    change(app, move |lib| {
        lib.remove_folder(id);
        Ok(())
    })
    .await
}

/// Длина и форма звука — для окна обрезки.
#[tauri::command]
async fn sound_wave(app: AppHandle, id: u64) -> Result<decode::Wave, String> {
    blocking(move || {
        let path = {
            let st = app.state::<AppState>();
            let lib = lock(&st.lib);
            lib.get(id).map(|s| lib.file_path(s)).ok_or("Звук не найден")?
        };
        decode::wave(&path, 180)
    })
    .await?
}

/// Громкость отдельного звука в дБ.
#[tauri::command]
async fn set_sound_gain(app: AppHandle, id: u64, db: f32) -> Result<(), String> {
    let db = settings::clamp_db(db);
    app.state::<AppState>().audio.set_gain(id, db);
    change(app, move |lib| lib.get_mut(id).map(|s| s.gain_db = db)).await
}

#[tauri::command]
async fn remove_sound(app: AppHandle, id: u64) -> Result<(), String> {
    app.state::<AppState>().audio.forget(id);
    let file = change(app.clone(), move |lib| Ok(lib.remove(id))).await?;
    blocking(move || {
        if let Some(f) = file {
            let _ = std::fs::remove_file(f);
        }
        rehook(&app);
        preload(&app.state::<AppState>());
    })
    .await
}

fn same_key(a: &str, b: &str) -> bool {
    matches!((Shortcut::from_str(a), Shortcut::from_str(b)), (Ok(a), Ok(b)) if a.id() == b.id())
}

fn hotkey_taken(st: &AppState, key: &str, except: Option<u64>) -> bool {
    let stop = lock(&st.settings).stop_hotkey.clone();
    lock(&st.lib).sounds.iter().any(|s| Some(s.id) != except && same_key(key, &s.hotkey)) || (except.is_some() && same_key(key, &stop))
}

/// Пустая строка — убрать сочетание.
#[tauri::command]
async fn set_hotkey(app: AppHandle, id: u64, hotkey: String) -> Result<(), String> {
    blocking(move || {
        let st = app.state::<AppState>();
        if !hotkey.is_empty() {
            Shortcut::from_str(&hotkey).map_err(|_| "Такое сочетание Windows не поддерживает")?;
            if hotkey_taken(&st, &hotkey, Some(id)) {
                return Err("Это сочетание уже занято другим звуком".into());
            }
        }
        let old = std::mem::replace(&mut lock(&st.lib).get_mut(id)?.hotkey, hotkey.clone());
        let failed = rehook(&app);
        if !hotkey.is_empty() && failed.contains(&hotkey) {
            if let Ok(s) = lock(&st.lib).get_mut(id) {
                s.hotkey = old;
            }
            rehook(&app);
            return Err("Это сочетание уже занято другой программой".into());
        }
        preload(&st);
        save_library(&st)
    })
    .await?
}

/// Пока пользователь записывает новое сочетание, наши клавиши не должны его перехватывать.
/// Вернёт их `hotkeys_resume`, а если окно к тому времени закрыли или спрятали — `resume_if_paused`.
#[tauri::command]
fn hotkeys_pause(app: AppHandle, st: St) {
    if app.get_webview_window("main").is_none() {
        return;
    }
    release_held(&st);
    st.paused.store(true, Relaxed);
    let _ = app.global_shortcut().unregister_all();
}

#[tauri::command]
fn hotkeys_resume(app: AppHandle) -> Vec<String> {
    register_hotkeys(&app)
}

/* ------------------------------------------------------------ команды: звук */

#[tauri::command]
fn play(st: St, id: u64) {
    let sound = lock(&st.lib).get(id).cloned();
    if let Some(s) = sound {
        play_sound(&st, &s, false);
    }
}

/// Послушать обрезку до сохранения — только себе в наушники.
#[tauri::command]
fn preview(st: St, id: u64, start_ms: u64, end_ms: u64, repeat: bool) {
    let found = {
        let lib = lock(&st.lib);
        lib.get(id).map(|s| (lib.file_path(s), s.gain_db))
    };
    if let Some((path, gain_db)) = found {
        let trim = decode::Trim { start: start_ms, end: end_ms };
        st.audio.play(audio::Play { id, path, trim, gain_db, repeat, toggle: false, preview: true });
    }
}

#[tauri::command]
fn stop(st: St, id: u64) {
    st.audio.stop(id);
}

#[tauri::command]
fn stop_all(st: St) {
    st.audio.stop_all();
}

#[tauri::command]
fn playing(st: St) -> Vec<u64> {
    st.audio.playing()
}

#[tauri::command]
fn audio_status(st: St) -> audio::Status {
    st.audio.status()
}

/// Уровень голоса для индикатора: 1.0 — максимум, None — микрофон сейчас не идёт в кабель.
#[tauri::command]
fn mic_level(st: St) -> Option<f32> {
    st.audio.mic_level()
}

#[tauri::command]
fn rescan_audio(st: St) {
    st.audio.rescan();
}

#[tauri::command]
async fn devices() -> Result<audio::Devices, String> {
    blocking(audio::devices).await
}

#[tauri::command]
async fn cable_install(app: AppHandle) -> Result<(), String> {
    let a = app.clone();
    let r = blocking(move || cable::install(|s| drop(a.emit("cable-progress", s)))).await?;
    cable::cleanup();
    app.state::<AppState>().audio.rescan();
    r
}

/* ------------------------------------------------------------ команды: настройки */

#[tauri::command]
fn get_settings(st: St) -> Settings {
    lock(&st.settings).clone()
}

#[tauri::command]
fn default_settings() -> Settings {
    Settings::default()
}

#[tauri::command]
async fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    blocking(move || {
        let st = app.state::<AppState>();
        if !settings.stop_hotkey.is_empty() {
            Shortcut::from_str(&settings.stop_hotkey).map_err(|_| "Такое сочетание Windows не поддерживает")?;
            if hotkey_taken(&st, &settings.stop_hotkey, None) {
                return Err("Это сочетание уже занято другим звуком".into());
            }
        }
        let old = std::mem::replace(&mut *lock(&st.settings), settings.clone());
        st.audio.apply(&settings);
        if old.stop_hotkey != settings.stop_hotkey {
            rehook(&app);
        }
        if old.language != settings.language {
            on_main(&app, update_tray);
        }
        let _io = lock(&st.io);
        let now = lock(&st.settings).clone();
        now.save().map_err(|e| e.to_string())
    })
    .await?
}

/// Громкость меняется сразу, пока тянут ползунок; сохраняется вместе с остальными настройками.
#[tauri::command]
fn set_volume(st: St, self_db: f32, mic_db: f32, voice_db: f32) {
    let mut s = lock(&st.settings).clone();
    s.self_db = self_db;
    s.mic_db = mic_db;
    s.voice_db = voice_db;
    st.audio.apply(&s);
}

#[tauri::command]
fn autostart_get() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(APP_NAME))
        .is_ok()
}

#[tauri::command]
fn autostart_set(on: bool) -> Result<(), String> {
    let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(APP_NAME, &format!("\"{}\" --tray", exe.display())).map_err(|e| e.to_string())
    } else {
        match key.delete_value(APP_NAME) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

#[tauri::command]
async fn update_check() -> Result<Option<updater::Update>, String> {
    blocking(updater::check).await?
}

/// Скачивает, сверяет хеш и запускает установщик; он сам закроет и перезапустит программу.
#[tauri::command]
async fn update_install() -> Result<(), String> {
    blocking(updater::install).await?
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

fn apply_backdrop(window: &tauri::WebviewWindow, backdrop: &str) {
    use tauri::window::{Effect, EffectsBuilder};
    let effect = match backdrop {
        "mica" => Effect::Mica,
        "acrylic" => Effect::Acrylic,
        _ => {
            let _ = window.set_effects(None);
            return;
        }
    };
    let _ = window.set_effects(EffectsBuilder::new().effect(effect).build());
}

#[tauri::command]
fn set_backdrop(window: tauri::WebviewWindow, backdrop: String) {
    apply_backdrop(&window, &backdrop);
}

#[tauri::command]
async fn open_link(kind: String) -> Result<(), String> {
    let url = match kind.as_str() {
        "discord" => "https://discord.gg/SzRm7GNyU9",
        "vbcable" => "https://vb-audio.com/Cable/",
        "sound" => "ms-settings:sound",
        _ => return Err("неизвестная ссылка".into()),
    };
    std::process::Command::new("explorer").arg(url).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/* ------------------------------------------------------------ окно и трей */

/// Из обработчиков событий (трей, повторный запуск) окно создаём в отдельном потоке: WebView2 ждёт
/// сообщений главного потока, и создание прямо в обработчике может подвесить программу.
fn open_main_later(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || open_main(&app));
}

/// Окно создаётся заново при каждом открытии, а при закрытии уничтожается целиком:
/// в фоне остаются только звук и горячие клавиши, без браузерного движка — так почти нет расхода памяти.
fn open_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title(APP_NAME)
        .inner_size(1000.0, 680.0)
        .min_inner_size(780.0, 540.0)
        .center()
        .decorations(false)
        .transparent(true)
        .build();
    if let Ok(w) = built {
        let backdrop = lock(&app.state::<AppState>().settings).backdrop.clone();
        apply_backdrop(&w, &backdrop);
    }
}

fn english(s: &Settings) -> bool {
    match s.language.as_str() {
        "en" => true,
        "ru" => false,
        _ => {
            let loc: String = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .open_subkey(r"Control Panel\International")
                .and_then(|k| k.get_value("LocaleName"))
                .unwrap_or_default();
            !["ru", "be", "uk", "kk"].iter().any(|p| loc.to_lowercase().starts_with(p))
        }
    }
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let l = |ru, en| label(app, ru, en);
    Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", l("Открыть Proryv Soundpad", "Open Proryv Soundpad"), true, None::<&str>)?,
            &MenuItem::with_id(app, "stop", l("Остановить все звуки", "Stop all sounds"), true, None::<&str>)?,
            &MenuItem::with_id(app, "quit", l("Выход", "Quit"), true, None::<&str>)?,
        ],
    )
}

fn update_tray(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn make_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut b = TrayIconBuilder::with_id("main")
        .tooltip(APP_NAME)
        .menu(&tray_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => open_main_later(app),
            "stop" => app.state::<AppState>().audio.stop_all(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                open_main_later(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

pub fn run() {
    std::thread::spawn(updater::cleanup);
    std::thread::spawn(cable::cleanup);
    let app = tauri::Builder::default()
        // Второй запуск (ярлык, лаунчер) просто открывает уже работающую программу.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open_main_later(app)))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, sc, e| on_hotkey(app, sc, e.state))
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|w, e| {
            if matches!(e, WindowEvent::Focused(false) | WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed) {
                resume_if_paused(w.app_handle());
            }
        })
        .on_page_load(|w, _| resume_if_paused(w.app_handle()))
        .setup(|app| {
            let h = app.handle().clone();
            let settings = Settings::load();
            let audio = Audio::start(h.clone(), &settings);
            app.manage(AppState {
                audio,
                lib: Mutex::new(Library::load()),
                settings: Mutex::new(settings),
                hotkeys: Mutex::new(HashMap::new()),
                failed: Mutex::new(Vec::new()),
                held: Mutex::new(HashSet::new()),
                paused: AtomicBool::new(false),
                io: Mutex::new(()),
            });
            register_hotkeys(&h);
            preload(&h.state::<AppState>());
            make_tray(&h)?;
            if !std::env::args().any(|a| a == "--tray") {
                open_main(&h);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_library,
            add_sounds,
            pick_sounds,
            export_library,
            import_library,
            edit_sound,
            move_sound,
            set_sound_folder,
            name_folder,
            remove_folder,
            sound_wave,
            remove_sound,
            set_hotkey,
            hotkeys_pause,
            hotkeys_resume,
            play,
            preview,
            stop,
            stop_all,
            playing,
            audio_status,
            mic_level,
            devices,
            rescan_audio,
            cable_install,
            get_settings,
            default_settings,
            save_settings,
            set_volume,
            set_sound_gain,
            autostart_get,
            autostart_set,
            update_check,
            update_install,
            set_backdrop,
            open_link
        ])
        .build(tauri::generate_context!())
        .expect("error while building Proryv Soundpad");
    app.run(|app, e| {
        // Закрыли окно — программа остаётся в трее, если так задано в настройках.
        if let RunEvent::ExitRequested { code: None, api, .. } = e {
            if lock(&app.state::<AppState>().settings).close_to_tray {
                api.prevent_exit();
            }
        } else if let RunEvent::Exit = e {
            // Последнее сохранение успевает дописаться.
            drop(lock(&app.state::<AppState>().io));
        }
    });
}
