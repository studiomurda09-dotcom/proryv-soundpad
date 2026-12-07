//! Установка VB-CABLE — виртуального кабеля от VB-Audio (donationware, vb-audio.com).
//!
//! Драйвер мы не вшиваем и не распространяем: по кнопке скачиваем официальный пакет
//! прямо с сайта VB-Audio, проверяем цифровую подпись их установщика и запускаем его
//! с правами администратора. Дальше пользователь жмёт «Install Driver» в их окне.

use crate::settings::data_dir;
use std::{env, fs, os::windows::process::CommandExt, path::Path, path::PathBuf, process::Command};

const PAGE: &str = "https://vb-audio.com/Cable/";
const DOWNLOAD: &str = "https://download.vb-audio.com/Download_CABLE/";
/// Пакет, который мы проверили. Если на сайте появится новее — возьмём его.
const KNOWN_PACK: u32 = 46;
/// Подпись установщика VB-Audio.
const SIGNER: &str = "BUREL VINCENT";
const NO_WINDOW: u32 = 0x0800_0000;

fn system32(exe: &str) -> PathBuf {
    let root = env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    root.join("System32").join(exe)
}

fn curl() -> Command {
    let mut c = Command::new(system32("curl.exe"));
    c.creation_flags(NO_WINDOW).args(["-q", "-sS", "-L", "--fail", "--proto", "=https", "--proto-redir", "=https", "-A", "ProryvSoundpad"]);
    c
}

fn powershell(script: &str) -> Command {
    let root = env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    let mut c = Command::new(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    c.creation_flags(NO_WINDOW).args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);
    c
}

fn ps_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

/// Самый свежий номер пакета со страницы VB-CABLE.
fn latest_pack(page: &str) -> Option<u32> {
    const KEY: &str = "VBCABLE_Driver_Pack";
    page.match_indices(KEY)
        .filter_map(|(i, _)| {
            let rest = &page[i + KEY.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            rest[digits.len()..].starts_with(".zip").then(|| digits.parse().ok()).flatten()
        })
        .max()
}

fn work_dir() -> PathBuf {
    data_dir().join("vbcable")
}

pub fn cleanup() {
    let _ = fs::remove_dir_all(work_dir());
}

/// `step` сообщает, что сейчас происходит: download / verify / setup.
pub fn install(step: impl Fn(&str)) -> Result<(), String> {
    step("download");
    let pack = curl()
        .args(["--max-time", "20", PAGE])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| latest_pack(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or(KNOWN_PACK)
        .max(KNOWN_PACK);
    let name = format!("VBCABLE_Driver_Pack{pack}.zip");
    let dir = work_dir();
    let _ = fs::remove_dir_all(&dir);
    let unpacked = dir.join("pack");
    fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    let zip = dir.join(&name);
    let ok = curl()
        .args(["--max-time", "300", "--max-filesize", "20971520", "-o"])
        .arg(&zip)
        .arg(format!("{DOWNLOAD}{name}"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return Err("Не удалось скачать VB-CABLE с vb-audio.com".into());
    }

    step("verify");
    let ok = Command::new(system32("tar.exe"))
        .creation_flags(NO_WINDOW)
        .arg("-xf")
        .arg(&zip)
        .arg("-C")
        .arg(&unpacked)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let setup = ["VBCABLE_Setup_x64.exe", "VBCABLE_Setup.exe"].iter().map(|n| unpacked.join(n)).find(|p| p.is_file());
    let Some(setup) = setup.filter(|_| ok) else {
        return Err("В скачанном пакете нет установщика VB-CABLE".into());
    };
    let check = format!(
        "$s = Get-AuthenticodeSignature -LiteralPath {}; if ($s.Status -eq 'Valid' -and $s.SignerCertificate.Subject -like '*{SIGNER}*') {{ 'OK' }}",
        ps_quote(&setup)
    );
    let signed = powershell(&check).output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "OK").unwrap_or(false);
    if !signed {
        return Err("Подпись установщика VB-CABLE не прошла проверку — запуск отменён".into());
    }

    step("setup");
    // Установщик драйвера требует права администратора — Windows спросит разрешение.
    let run = format!(
        "$ErrorActionPreference = 'Stop'; Start-Process -FilePath {} -WorkingDirectory {} -Verb RunAs -Wait",
        ps_quote(&setup),
        ps_quote(&unpacked)
    );
    let ok = powershell(&run).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        return Err("Установка отменена: Windows не получила разрешение администратора".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_pack_from_page() {
        let page = r#"<a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack43.zip">old</a>
            <a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip">new</a> VBCABLE_Driver_Pack45 text"#;
        assert_eq!(latest_pack(page), Some(46));
        assert_eq!(latest_pack("nothing"), None);
    }
}
