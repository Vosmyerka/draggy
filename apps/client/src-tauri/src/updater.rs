use serde::{Deserialize, Serialize};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub download_url: Option<String>,
    pub release_notes: String,
    pub html_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next().unwrap_or(clean);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => latest.trim_start_matches(['v', 'V']) != current.trim_start_matches(['v', 'V']),
    }
}

/// Normalize input like `https://github.com/user/DRAGGY.git` or `user/DRAGGY` -> `user/DRAGGY`.
pub fn normalize_repo(input: &str) -> Option<String> {
    let s = input.trim().trim_end_matches('/').trim_end_matches(".git");
    if s.is_empty() {
        return None;
    }
    let path = if let Some(idx) = s.find("github.com/") {
        &s[idx + "github.com/".len()..]
    } else {
        s
    };
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        Some(format!("{}/{}", parts[0], parts[1]))
    } else {
        None
    }
}

pub async fn check_github_release(repo_input: &str) -> Result<UpdateInfo, String> {
    let repo = normalize_repo(repo_input)
        .ok_or_else(|| "Укажите репозиторий GitHub в формате owner/repo (например, user/DRAGGY)".to_string())?;

    let url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let client = reqwest::Client::builder()
        .user_agent("DRAGGY-Updater/0.1")
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Ошибка запроса к GitHub API: {}", e))?;

    if resp.status().as_u16() == 404 {
        return Err(format!(
            "Релизы не найдены в {} (проверьте, что репозиторий публичный и создан хотя бы один Release)",
            repo
        ));
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub API вернул HTTP {}", resp.status()));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Ошибка разбора ответа GitHub: {}", e))?;

    let latest_version = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    let has_update = is_newer(&latest_version, CURRENT_VERSION);

    // Prefer DRAGGY.exe, fallback to any .exe asset (excluding server)
    let download_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("DRAGGY.exe"))
        .or_else(|| {
            release.assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(".exe") && !n.contains("server")
            })
        })
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_string(),
        latest_version,
        has_update,
        download_url,
        release_notes: release.body.unwrap_or_default(),
        html_url: release.html_url,
    })
}

/// Download the new DRAGGY.exe and spawn a Windows batch helper to replace the running executable and restart.
pub async fn download_and_schedule_replace(download_url: &str) -> Result<(), String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь к текущему exe: {}", e))?;
    let new_exe = current_exe.with_extension("exe.new");

    let client = reqwest::Client::builder()
        .user_agent("DRAGGY-Updater/0.1")
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка скачивания обновления: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Сервер вернул HTTP {} при скачивании", resp.status()));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Ошибка чтения файла обновления: {}", e))?;

    if bytes.len() < 500_000 || &bytes[0..2] != b"MZ" {
        return Err("Скачанный файл не является корректным Windows .exe".into());
    }

    std::fs::write(&new_exe, &bytes)
        .map_err(|e| format!("Не удалось сохранить временный файл обновления: {}", e))?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let script_path = std::env::temp_dir().join("draggy_self_update.cmd");
        let cur_str = current_exe.to_string_lossy();
        let new_str = new_exe.to_string_lossy();
        let script = format!(
            "@echo off\r\n\
             timeout /t 2 /nobreak >nul\r\n\
             move /y \"{}\" \"{}\" >nul\r\n\
             start \"\" \"{}\"\r\n\
             del \"%~f0\"\r\n",
            new_str, cur_str, cur_str
        );
        std::fs::write(&script_path, script)
            .map_err(|e| format!("Не удалось создать скрипт обновления: {}", e))?;

        std::process::Command::new("cmd")
            .args(["/C", &script_path.to_string_lossy()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Не удалось запустить скрипт обновления: {}", e))?;
    }

    Ok(())
}
