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

/// Доступ к устройствам звука по умолчанию: IMMDeviceEnumerator читает, IPolicyConfig
/// (им пользуется сама панель «Звук») назначает. Роли: 0 console, 1 multimedia, 2 communications.
const DEFAULTS_CS: &str = r#"
using System; using System.Runtime.InteropServices;
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice { void Activate(); void OpenPropertyStore(); void GetId([MarshalAs(UnmanagedType.LPWStr)] out string id); }
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator { void EnumAudioEndpoints(); IMMDevice GetDefaultAudioEndpoint(int flow, int role); }
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
[Guid("F8679F50-850A-41CF-9C72-430F290290C8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IPolicyConfig { void a(); void b(); void c(); void d(); void e(); void f(); void g(); void h(); void i(); void j();
  void SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string id, int role); }
[ComImport, Guid("870AF99C-171D-4F9E-AF0D-E63DF40C2BC9")] class PolicyConfigClient {}
public static class SoundDefaults {
  public static string Get(int flow, int role) {
    try { string id; ((IMMDeviceEnumerator)new MMDeviceEnumerator()).GetDefaultAudioEndpoint(flow, role).GetId(out id); return id; } catch { return ""; } }
  public static void Set(string id, int role) { ((IPolicyConfig)new PolicyConfigClient()).SetDefaultEndpoint(id, role); }
}
"#;

/// Текущие устройства по умолчанию: строки «поток роль id» (поток 0 — вывод, 1 — ввод).
fn save_defaults() -> String {
    let ps = format!(
        "Add-Type -TypeDefinition @'\n{DEFAULTS_CS}\n'@; foreach ($f in 0,1) {{ foreach ($r in 0,1,2) {{ $id = [SoundDefaults]::Get($f, $r); if ($id) {{ \"$f $r $id\" }} }} }}"
    );
    powershell(&ps).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Установщик VB-CABLE делает кабель устройством по умолчанию, и у человека пропадает весь звук.
/// Возвращаем прежние устройства; Windows переключает их не сразу, поэтому следим ~10 секунд.
fn restore_defaults(saved: &str) {
    let list: Vec<String> = saved
        .lines()
        .filter_map(|l| {
            let mut it = l.trim().splitn(3, ' ');
            let (f, r, id) = (it.next()?, it.next()?, it.next()?);
            (matches!(f, "0" | "1") && matches!(r, "0" | "1" | "2") && !id.contains('\'')).then(|| format!("@({f},{r},'{id}')"))
        })
        .collect();
    if list.is_empty() {
        return;
    }
    let ps = format!(
        "Add-Type -TypeDefinition @'\n{DEFAULTS_CS}\n'@; $list = @({}); for ($i = 0; $i -lt 20; $i++) {{ foreach ($d in $list) {{ if ([SoundDefaults]::Get($d[0], $d[1]) -ne $d[2]) {{ try {{ [SoundDefaults]::Set($d[2], $d[1]) }} catch {{}} }} }}; Start-Sleep -Milliseconds 500 }}",
        list.join(",")
    );
    let _ = powershell(&ps).status();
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
    let saved = save_defaults();
    // Установщик драйвера требует права администратора — Windows спросит разрешение.
    let run = format!(
        "$ErrorActionPreference = 'Stop'; Start-Process -FilePath {} -WorkingDirectory {} -Verb RunAs -Wait",
        ps_quote(&setup),
        ps_quote(&unpacked)
    );
    let ok = powershell(&run).status().map(|s| s.success()).unwrap_or(false);
    restore_defaults(&saved);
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
