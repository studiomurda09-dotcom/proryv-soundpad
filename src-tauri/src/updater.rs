//! Обновление с GitHub Releases. Сеть — только через системный curl и только по https.
//! Скачанный установщик запускается, лишь если его SHA-256 совпал с тем, что отдаёт GitHub.

use crate::settings::data_dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command};

const API: &str = "https://api.github.com/repos/studiomurda09-dotcom/proryv-soundpad/releases/latest";
const DOWNLOAD: &str = "https://github.com/studiomurda09-dotcom/proryv-soundpad/releases/download/";
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub size: u64,
    #[serde(skip)]
    url: String,
    #[serde(skip)]
    sha256: String,
}

fn parse_version(s: &str) -> Option<[u32; 3]> {
    let mut it = s.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let v = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(v)
}

/// Обновление есть, только если версия новее и установщик с хешем лежит в релизах этого репозитория.
fn pick(json: &str, current: &str) -> Result<Option<Update>, String> {
    let r: Release = serde_json::from_str(json).map_err(|_| "GitHub ответил непонятно, попробуйте позже")?;
    let (Some(new), Some(cur)) = (parse_version(&r.tag_name), parse_version(current)) else { return Ok(None) };
    if new <= cur {
        return Ok(None);
    }
    let version = r.tag_name.trim_start_matches('v').to_string();
    let name = format!("ProryvSoundpad-Setup-{version}.exe");
    let a = r.assets.into_iter().find(|a| a.name == name).ok_or("В новом релизе нет установщика")?;
    let sha256 = a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default().to_lowercase();
    if a.browser_download_url != format!("{DOWNLOAD}{}/{name}", r.tag_name) || sha256.len() != 64 {
        return Err("Не удалось проверить подлинность обновления".into());
    }
    Ok(Some(Update { version, notes: r.body, size: a.size, url: a.browser_download_url, sha256 }))
}

fn curl() -> Command {
    // Полный путь: чтобы не подхватить чужой curl.exe из текущей папки или PATH.
    let root = env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    let mut c = Command::new(root.join(r"System32\curl.exe"));
    c.creation_flags(NO_WINDOW).args(["-q", "-sS", "-L", "--fail", "--proto", "=https", "--proto-redir", "=https", "-A", "ProryvSoundpad"]);
    c
}

pub fn check() -> Result<Option<Update>, String> {
    let out = curl().args(["--max-time", "15", API]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Не удалось связаться с GitHub".into());
    }
    pick(&String::from_utf8_lossy(&out.stdout), env!("CARGO_PKG_VERSION"))
}

fn updates_dir() -> PathBuf {
    data_dir().join("updates")
}

/// Старые установщики после обновления не нужны.
pub fn cleanup() {
    let _ = fs::remove_dir_all(updates_dir());
}

pub fn install() -> Result<(), String> {
    let up = check()?.ok_or("Установлена последняя версия")?;
    let path = download(&up)?;
    Command::new(&path).arg("--update").spawn().map_err(|e| e.to_string())?;
    Ok(())
}

fn download(up: &Update) -> Result<PathBuf, String> {
    fs::create_dir_all(updates_dir()).map_err(|e| e.to_string())?;
    let path = updates_dir().join(format!("ProryvSoundpad-Setup-{}.exe", up.version));
    let ok = curl()
        .args(["--max-time", "900", "--max-filesize", "104857600", "-o"])
        .arg(&path)
        .arg(&up.url)
        .status()
        .map_err(|e| e.to_string())?
        .success();
    let good = ok && fs::read(&path).is_ok_and(|b| format!("{:x}", Sha256::digest(&b)) == up.sha256);
    if !good {
        let _ = fs::remove_file(&path);
        return Err(if ok { "Файл обновления повреждён — установка отменена" } else { "Не удалось скачать обновление" }.into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str, url: &str, digest: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","body":"x","assets":[{{"name":"ProryvSoundpad-Setup-0.4.0.exe","browser_download_url":"{url}","digest":{digest},"size":5}}]}}"#)
    }

    #[test]
    fn only_newer_verified_releases_are_offered() {
        let url = format!("{DOWNLOAD}v0.4.0/ProryvSoundpad-Setup-0.4.0.exe");
        let sha = format!("\"sha256:{}\"", "a".repeat(64));
        assert_eq!(pick(&json("v0.4.0", &url, &sha), "0.3.0").unwrap().unwrap().version, "0.4.0");
        assert!(pick(&json("v0.4.0", &url, &sha), "0.4.0").unwrap().is_none());
        assert!(pick(&json("v0.4.0", &url, &sha), "0.10.0").unwrap().is_none());
        assert!(pick(&json("v0.4.0", &url, "null"), "0.3.0").is_err());
        assert!(pick(&json("v0.4.0", "https://evil.example/ProryvSoundpad-Setup-0.4.0.exe", &sha), "0.3.0").is_err());
        assert!(pick("{}", "0.3.0").is_err());
    }

    /// Нужен интернет: cargo test live -- --ignored
    #[test]
    #[ignore]
    fn live_release_downloads_and_matches_hash() {
        let out = curl().arg(API).output().unwrap();
        let up = pick(&String::from_utf8_lossy(&out.stdout), "0.0.1").unwrap().unwrap();
        let path = download(&up).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), up.size);
        assert!(download(&Update { sha256: "0".repeat(64), ..up }).is_err());
        assert!(!path.exists());
    }
}
