mod audio;
mod cable;
mod decode;
mod library;
mod settings;
mod updater;

use audio::Audio;
use library::{AddReport, Library, Sound};
use serde::Serialize;
use settings::Settings;
use std::{collections::HashMap, path::PathBuf, str::FromStr, sync::Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder};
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
}

type St<'a> = State<'a, AppState>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/* ------------------------------------------------------------ горячие клавиши */

fn register_hotkeys(app: &AppHandle) -> Vec<String> {
    let st = app.state::<AppState>();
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

fn on_hotkey(app: &AppHandle, sc: &Shortcut) {
    let st = app.state::<AppState>();
    let action = lock(&st.hotkeys).get(&sc.id()).copied();
    match action {
        Some(Action::Play(id)) => play_sound(&st, id),
        Some(Action::StopAll) => st.audio.stop_all(),
        None => {}
    }
}

fn play_sound(st: &AppState, id: u64) {
    let found = lock(&st.lib).get(id).map(|s| (Library::file_path(s), s.gain_db));
    if let Some((p, db)) = found {
        st.audio.play(id, p, db);
    }
}

/* ------------------------------------------------------------ команды: библиотека */

#[derive(Serialize)]
struct LibView {
    sounds: Vec<Sound>,
    failed: Vec<String>,
}

#[tauri::command]
fn get_library(st: St) -> LibView {
    LibView { sounds: lock(&st.lib).sounds.clone(), failed: lock(&st.failed).clone() }
}

fn add_paths(app: &AppHandle, paths: Vec<PathBuf>) -> Result<AddReport, String> {
    let st = app.state::<AppState>();
    let mut lib = lock(&st.lib);
    let rep = lib.add_files(&paths);
    lib.save()?;
    Ok(rep)
}

#[tauri::command]
async fn add_sounds(app: AppHandle, paths: Vec<String>) -> Result<AddReport, String> {
    blocking(move || add_paths(&app, paths.into_iter().map(PathBuf::from).collect())).await?
}

#[tauri::command]
async fn pick_sounds(app: AppHandle) -> Result<AddReport, String> {
    blocking(move || {
        let files = app
            .dialog()
            .file()
            .add_filter("Звуки (mp3, wav, ogg)", library::EXTENSIONS)
            .blocking_pick_files()
            .unwrap_or_default();
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
        if paths.is_empty() {
            return Ok(AddReport::default());
        }
        add_paths(&app, paths)
    })
    .await?
}

#[tauri::command]
fn rename_sound(st: St, id: u64, name: String) -> Result<(), String> {
    let name = name.trim().chars().take(80).collect::<String>();
    if name.is_empty() {
        return Err("Название не может быть пустым".into());
    }
    let mut lib = lock(&st.lib);
    let s = lib.sounds.iter_mut().find(|s| s.id == id).ok_or("Звук не найден")?;
    s.name = name;
    lib.save()
}

/// Громкость отдельного звука в дБ.
#[tauri::command]
fn set_sound_gain(st: St, id: u64, db: f32) -> Result<(), String> {
    let db = settings::clamp_db(db);
    let mut lib = lock(&st.lib);
    lib.sounds.iter_mut().find(|s| s.id == id).ok_or("Звук не найден")?.gain_db = db;
    st.audio.set_gain(id, db);
    lib.save()
}

#[tauri::command]
fn remove_sound(app: AppHandle, st: St, id: u64) -> Result<(), String> {
    st.audio.forget(id);
    {
        let mut lib = lock(&st.lib);
        lib.remove(id);
        lib.save()?;
    }
    register_hotkeys(&app);
    Ok(())
}

fn hotkey_taken(st: &AppState, key: &str, except: Option<u64>) -> bool {
    let Ok(want) = Shortcut::from_str(key) else { return false };
    let same = |k: &str| Shortcut::from_str(k).is_ok_and(|s| s.id() == want.id());
    lock(&st.lib).sounds.iter().any(|s| Some(s.id) != except && same(&s.hotkey))
        || (except.is_some() && same(&lock(&st.settings).stop_hotkey))
}

/// Пустая строка — убрать сочетание.
#[tauri::command]
fn set_hotkey(app: AppHandle, st: St, id: u64, hotkey: String) -> Result<(), String> {
    if !hotkey.is_empty() {
        Shortcut::from_str(&hotkey).map_err(|_| "Такое сочетание Windows не поддерживает")?;
        if hotkey_taken(&st, &hotkey, Some(id)) {
            return Err("Это сочетание уже занято другим звуком".into());
        }
    }
    let old = {
        let mut lib = lock(&st.lib);
        let s = lib.sounds.iter_mut().find(|s| s.id == id).ok_or("Звук не найден")?;
        std::mem::replace(&mut s.hotkey, hotkey.clone())
    };
    let failed = register_hotkeys(&app);
    if !hotkey.is_empty() && failed.contains(&hotkey) {
        if let Some(s) = lock(&st.lib).sounds.iter_mut().find(|s| s.id == id) {
            s.hotkey = old;
        }
        register_hotkeys(&app);
        return Err("Это сочетание уже занято другой программой".into());
    }
    lock(&st.lib).save()
}

/// Пока пользователь записывает новое сочетание, наши клавиши не должны его перехватывать.
#[tauri::command]
fn hotkeys_pause(app: AppHandle) {
    let _ = app.global_shortcut().unregister_all();
}

#[tauri::command]
fn hotkeys_resume(app: AppHandle) -> Vec<String> {
    register_hotkeys(&app)
}

/* ------------------------------------------------------------ команды: звук */

#[tauri::command]
fn play(st: St, id: u64) {
    play_sound(&st, id);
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
fn save_settings(app: AppHandle, st: St, settings: Settings) -> Result<(), String> {
    if !settings.stop_hotkey.is_empty() {
        Shortcut::from_str(&settings.stop_hotkey).map_err(|_| "Такое сочетание Windows не поддерживает")?;
        if hotkey_taken(&st, &settings.stop_hotkey, None) {
            return Err("Это сочетание уже занято другим звуком".into());
        }
    }
    let old = std::mem::replace(&mut *lock(&st.settings), settings.clone());
    st.audio.apply(&settings);
    if old.stop_hotkey != settings.stop_hotkey {
        register_hotkeys(&app);
    }
    if old.language != settings.language {
        update_tray(&app);
    }
    settings.save().map_err(|e| e.to_string())
}

/// Громкость меняется сразу, пока тянут ползунок; сохраняется вместе с остальными настройками.
#[tauri::command]
fn set_volume(st: St, self_db: f32, mic_db: f32) {
    let mut s = lock(&st.settings).clone();
    s.self_db = self_db;
    s.mic_db = mic_db;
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
fn open_link(kind: String) -> Result<(), String> {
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
    let en = english(&lock(&app.state::<AppState>().settings));
    let l = |ru: &'static str, e: &'static str| if en { e } else { ru };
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
            "open" => open_main(app),
            "stop" => app.state::<AppState>().audio.stop_all(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                open_main(tray.app_handle());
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
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open_main(app)))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, sc, e| {
                    if e.state == ShortcutState::Pressed {
                        on_hotkey(app, sc);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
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
            });
            register_hotkeys(&h);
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
            rename_sound,
            remove_sound,
            set_hotkey,
            hotkeys_pause,
            hotkeys_resume,
            play,
            stop,
            stop_all,
            playing,
            audio_status,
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
        }
    });
}
