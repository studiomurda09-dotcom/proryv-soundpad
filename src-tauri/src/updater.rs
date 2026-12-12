//! Обновление с GitHub Releases. Сеть — только через системный curl и только по https.
//! Скачанный установщик запускается, лишь если его SHA-256 совпал с тем, что отдаёт GitHub.

use crate::settings::data_dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command};

const API: &str = "https://api.github.com/repos/studiomurda09-dotcom/proryv-soundpad/releases/latest";
const DOWNLOAD: &str = "https://github.com/studiomurda09-dotcom/proryv-soundpad/releases/download/";
const WEB: &str = "https://github.com/studiomurda09-dotcom/proryv-soundpad/releases/";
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
    let mut c = curl_raw();
    c.arg("-L");
    c
}

fn curl_raw() -> Command {
    // Полный путь: чтобы не подхватить чужой curl.exe из текущей папки или PATH.
    let root = env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    let mut c = Command::new(root.join(r"System32\curl.exe"));
    c.creation_flags(NO_WINDOW).args(["-q", "-sS", "--fail", "--proto", "=https", "--proto-redir", "=https", "-A", "ProryvSoundpad"]);
    c
}

pub fn check() -> Result<Option<Update>, String> {
    // API GitHub отвечает только на 60 запросов в час с одного IP: у кого общий IP (провайдер, VPN),
    // лимит быстро кончается. Тогда берём то же самое с обычных страниц релизов — у них лимита нет.
    let out = curl().args(["--max-time", "15", API]).output().map_err(|e| e.to_string())?;
    let json = match out.status.success() {
        true => String::from_utf8_lossy(&out.stdout).into_owned(),
        false => web_release_json().ok_or("Не удалось связаться с GitHub")?,
    };
    pick(&json, env!("CARGO_PKG_VERSION"))
}

/// Ответ в формате API, собранный со страниц github.com.
fn web_release_json() -> Option<String> {
    // /releases/latest отвечает редиректом на /releases/tag/<тег>.
    let out = curl_raw().args(["--max-time", "15", "-o", "NUL", "-w", "%{redirect_url}"]).arg(format!("{WEB}latest")).output().ok()?;
    let tag = String::from_utf8_lossy(&out.stdout).rsplit_once("/releases/tag/")?.1.trim().to_string();
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return None;
    }
    let html = curl().args(["--max-time", "15"]).arg(format!("{WEB}expanded_assets/{tag}")).output().ok()?;
    html.status.success().then(|| release_from_html(&tag, &String::from_utf8_lossy(&html.stdout)))
}

/// Со страницы expanded_assets: у каждого файла после ссылки …/releases/download/<тег>/<имя>"
/// идут его sha256:<hex> и размер («8.02 MB»).
fn release_from_html(tag: &str, html: &str) -> String {
    let assets: Vec<serde_json::Value> = html
        .split("/releases/download/")
        .skip(1)
        .filter_map(|chunk| {
            let name = chunk.split_once('"')?.0.strip_prefix(&format!("{tag}/"))?;
            let sha = chunk.split_once("sha256:").map(|(_, s)| s.chars().take_while(char::is_ascii_hexdigit).collect::<String>());
            let size = chunk.split(['>', '<']).find_map(|t| {
                let (num, unit) = t.trim().split_once(' ')?;
                let mul = match unit {
                    "Bytes" => 1.0,
                    "KB" => 1024.0,
                    "MB" => 1048576.0,
                    "GB" => 1073741824.0,
                    _ => return None,
                };
                Some((num.parse::<f64>().ok()? * mul) as u64)
            });
            Some(serde_json::json!({
                "name": name,
                "browser_download_url": format!("{DOWNLOAD}{tag}/{name}"),
                "digest": sha.map(|s| format!("sha256:{s}")),
                "size": size.unwrap_or(0),
            }))
        })
        .collect();
    serde_json::json!({ "tag_name": tag, "body": "", "assets": assets }).to_string()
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

    #[test]
    fn web_page_gives_same_release_as_api() {
        let html = format!(
            r#"<a href="/o/r/releases/download/v0.9.1/ProryvSoundpad-Setup-0.9.1.exe" rel="nofollow"><span>ProryvSoundpad-Setup-0.9.1.exe</span></a>
            <span class="Truncate-text">sha256:{}</span> <span>8.02 MB</span>
            <a href="/o/r/releases/download/v0.9.1/notes.txt">notes.txt</a>"#,
            "b".repeat(64)
        );
        let up = pick(&release_from_html("v0.9.1", &html), "0.1.0").unwrap().unwrap();
        assert_eq!(up.version, "0.9.1");
        assert_eq!(up.sha256, "b".repeat(64));
        assert_eq!(up.size, (8.02 * 1048576.0) as u64);
        assert!(pick(&release_from_html("v0.9.1", "<html></html>"), "0.1.0").is_err());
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
