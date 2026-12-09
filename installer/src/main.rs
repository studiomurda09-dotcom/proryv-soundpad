#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Установщик Proryv Soundpad в стиле линейки Proryv.
//! Ставит программу для текущего пользователя — без прав администратора.

use serde::Serialize;
use std::{
    env, fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::Duration,
};
use tauri::{AppHandle, Emitter};

static PAYLOAD: &[u8] = include_bytes!(env!("PAYLOAD_PATH"));
const APP_NAME: &str = "Proryv Soundpad";
const EXE_NAME: &str = "Proryv Soundpad.exe";
const UNINSTALL_EXE: &str = "uninstall.exe";
const REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ProryvSoundpad";
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize, Clone)]
struct Progress {
    step: usize,
    pct: u32,
    sub: String,
}

fn emit(app: &AppHandle, step: usize, pct: u32, sub: impl Into<String>) {
    let _ = app.emit("progress", Progress { step, pct, sub: sub.into() });
}

fn hidden(cmd: &str) -> Command {
    let mut c = Command::new(cmd);
    c.creation_flags(NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

fn install_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Programs")
        .join(APP_NAME)
}

fn ps_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

fn start_menu_lnk() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{APP_NAME}.lnk")))
}

/// Ярлыки через WScript.Shell — работает на любой Windows без сторонних библиотек.
fn make_shortcuts(exe: &Path, desktop: bool) -> Result<(), String> {
    let dir = exe.parent().unwrap();
    let mut script = String::new();
    let mut targets = Vec::new();
    if let Some(sm) = start_menu_lnk() {
        targets.push(ps_quote(&sm));
    }
    if desktop {
        targets.push(format!("(Join-Path ([Environment]::GetFolderPath('Desktop')) '{APP_NAME}.lnk')"));
    }
    // WScript.Shell не умеет сохранять ярлык в путь с кириллицей (например, «OneDrive\Рабочий стол»),
    // поэтому сохраняем во временный файл с латинским именем и переносим средствами PowerShell.
    script.push_str("$ErrorActionPreference = 'Stop'; $w = New-Object -ComObject WScript.Shell; ");
    for (i, t) in targets.iter().enumerate() {
        script.push_str(&format!(
            "$tmp = Join-Path $env:TEMP 'proryv-soundpad-{i}.lnk'; $s = $w.CreateShortcut($tmp); $s.TargetPath = {}; $s.WorkingDirectory = {}; $s.IconLocation = {}; $s.Save(); Move-Item -LiteralPath $tmp -Destination {t} -Force; ",
            ps_quote(exe),
            ps_quote(dir),
            ps_quote(exe)
        ));
    }
    let ok = hidden("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .status()
        .map_err(|e| e.to_string())?
        .success();
    if ok { Ok(()) } else { Err("не удалось создать ярлыки".into()) }
}

fn remove_shortcuts() {
    if let Some(sm) = start_menu_lnk() {
        let _ = fs::remove_file(sm);
    }
    let _ = hidden("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("Remove-Item -LiteralPath (Join-Path ([Environment]::GetFolderPath('Desktop')) '{APP_NAME}.lnk') -ErrorAction SilentlyContinue"),
        ])
        .status();
}

fn reg_set(name: &str, kind: &str, value: &str) {
    let _ = hidden("reg").args(["add", REG_KEY, "/v", name, "/t", kind, "/d", value, "/f"]).status();
}

fn close_running_app() {
    let _ = hidden("taskkill").args(["/IM", EXE_NAME, "/F"]).status();
    sleep(Duration::from_millis(400));
}

/* ------------------------------------------------------------------ команды */

#[derive(Serialize)]
struct Info {
    mode: &'static str,
    dir: String,
    version: &'static str,
    installed: bool,
    /// Запущен самой программой для обновления: ставим сразу, без вопросов.
    auto: bool,
}

/// Режим удаления — только если нас запустили как uninstall.exe из папки программы.
/// Так случайный запуск с --uninstall из «Загрузок» ничего не сотрёт.
fn uninstall_dir() -> Option<PathBuf> {
    if !env::args().any(|a| a == "--uninstall") {
        return None;
    }
    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let is_uninstaller = exe.file_name()?.to_string_lossy().eq_ignore_ascii_case(UNINSTALL_EXE);
    (is_uninstaller && dir.join(EXE_NAME).exists()).then_some(dir)
}

#[tauri::command]
fn info() -> Info {
    match uninstall_dir() {
        Some(d) => Info { mode: "uninstall", dir: d.display().to_string(), version: env!("CARGO_PKG_VERSION"), installed: true, auto: false },
        None => {
            let d = install_dir();
            Info {
                mode: "install",
                installed: d.join(EXE_NAME).exists(),
                dir: d.display().to_string(),
                version: env!("CARGO_PKG_VERSION"),
                auto: env::args().any(|a| a == "--update"),
            }
        }
    }
}

#[tauri::command]
async fn install(app: AppHandle, desktop: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = install_dir();
        let exe = dir.join(EXE_NAME);

        // 1. Подготовка
        emit(&app, 0, 2, "Закрываем запущенную копию…");
        close_running_app();
        fs::create_dir_all(&dir).map_err(|e| format!("Не удалось создать папку: {e}"))?;
        emit(&app, 0, 8, dir.display().to_string());
        sleep(Duration::from_millis(350));

        // 2. Распаковка — пишем встроенный exe кусками, чтобы показывать прогресс
        if PAYLOAD.is_empty() {
            return Err("Установщик собран без программы внутри (нет PAYLOAD).".into());
        }
        let tmp = dir.join(format!("{EXE_NAME}.new"));
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let total = PAYLOAD.len();
        for (i, chunk) in PAYLOAD.chunks(256 * 1024).enumerate() {
            f.write_all(chunk).map_err(|e| e.to_string())?;
            let done = ((i + 1) * 256 * 1024).min(total);
            let pct = 10 + (done as u64 * 65 / total as u64) as u32;
            emit(&app, 1, pct, format!("{:.1} / {:.1} МБ", done as f64 / 1048576.0, total as f64 / 1048576.0));
            sleep(Duration::from_millis(12));
        }
        drop(f);
        fs::rename(&tmp, &exe).map_err(|e| format!("Не удалось заменить файл: {e}"))?;
        if let Ok(me) = env::current_exe() {
            let _ = fs::copy(me, dir.join(UNINSTALL_EXE));
        }

        // 3. Ярлыки
        emit(&app, 2, 80, "Меню «Пуск»".to_string() + if desktop { " и рабочий стол" } else { "" });
        // Ярлыки — не повод срывать установку: программа уже на месте.
        let shortcuts_ok = make_shortcuts(&exe, desktop).is_ok();
        sleep(Duration::from_millis(250));

        // 4. Финальный штрих — запись в «Установленные приложения»
        emit(&app, 3, 92, "Регистрируем в «Установленных приложениях»");
        let uninstall = format!("\"{}\" --uninstall", dir.join(UNINSTALL_EXE).display());
        reg_set("DisplayName", "REG_SZ", APP_NAME);
        reg_set("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION"));
        reg_set("Publisher", "REG_SZ", "Proryv");
        reg_set("DisplayIcon", "REG_SZ", &exe.display().to_string());
        reg_set("InstallLocation", "REG_SZ", &dir.display().to_string());
        reg_set("UninstallString", "REG_SZ", &uninstall);
        reg_set("EstimatedSize", "REG_DWORD", &(total / 1024).to_string());
        reg_set("NoModify", "REG_DWORD", "1");
        reg_set("NoRepair", "REG_DWORD", "1");
        sleep(Duration::from_millis(300));
        emit(&app, 4, 100, "Готово");
        Ok(if shortcuts_ok { String::new() } else { "Программа установлена, но ярлыки создать не удалось — найдите её через поиск Windows.".into() })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn uninstall(app: AppHandle, wipe_data: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = uninstall_dir().ok_or("Удаление можно запустить только из папки программы")?;
        emit(&app, 0, 5, "Закрываем Proryv Soundpad…");
        close_running_app();

        emit(&app, 1, 30, "Удаляем файлы программы");
        fs::remove_file(dir.join(EXE_NAME)).map_err(|e| format!("Не удалось удалить программу: {e}"))?;
        if wipe_data {
            if let Some(l) = env::var_os("LOCALAPPDATA") {
                let _ = fs::remove_dir_all(PathBuf::from(l).join("ProryvSoundpad"));
            }
        }
        sleep(Duration::from_millis(300));

        emit(&app, 2, 70, "Убираем ярлыки");
        remove_shortcuts();

        emit(&app, 3, 90, "Убираем запись из «Установленных приложений»");
        let _ = hidden("reg").args(["delete", REG_KEY, "/f"]).status();
        // Автозапуск программа включает сама — убираем и его.
        let _ = hidden("reg").args(["delete", RUN_KEY, "/v", APP_NAME, "/f"]).status();
        sleep(Duration::from_millis(300));
        emit(&app, 4, 100, "Готово");
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// После удаления сам uninstall.exe ещё запущен — папку стираем отложенно, когда он закроется.
#[tauri::command]
fn finish(app: AppHandle, launch: bool) {
    if let Some(dir) = uninstall_dir() {
        let _ = hidden("cmd")
            .args(["/C", &format!("ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", dir.display())])
            .spawn();
    } else if launch {
        let _ = Command::new(install_dir().join(EXE_NAME)).spawn();
    }
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![info, install, uninstall, finish])
        .run(tauri::generate_context!())
        .expect("error while running installer");
}
