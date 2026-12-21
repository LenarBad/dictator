//! Manual update check against GitHub Releases.
//!
//! The app stays offline by design: this module is only reached from the
//! settings window when the user presses «Проверить обновления». It performs
//! one GET to the GitHub API, compares the newest desktop release tag
//! (`vX.Y.Z`, not the `android-v*` ones) with the running version, and opens
//! the release page in the browser on request. No auto-install, no telemetry.

use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

const RELEASES_URL: &str = "https://api.github.com/repos/LenarBad/dictator/releases?per_page=30";
/// Only URLs under this prefix can be opened, so the command can never be
/// abused to launch an arbitrary location.
const RELEASES_PREFIX: &str = "https://github.com/LenarBad/dictator/releases";

#[derive(Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub url: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Fetches the newest stable desktop release. Blocking: runs inside
/// `spawn_blocking`, never on the main thread.
fn fetch_latest_desktop(
    current: semver::Version,
) -> Result<Option<(semver::Version, String)>, String> {
    let agent = format!("Dictator/{}", env!("CARGO_PKG_VERSION"));
    let http = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(15))
        .build();
    let response = http
        .get(RELEASES_URL)
        .set("User-Agent", &agent)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|err| match err {
            ureq::Error::Status(403 | 429, _) => {
                "GitHub ограничил число запросов. Попробуйте позже".to_string()
            }
            ureq::Error::Status(code, _) => format!("GitHub вернул HTTP {code}"),
            other => format!("Нет связи с GitHub: {other}"),
        })?;
    let body = response
        .into_string()
        .map_err(|err| format!("Ответ GitHub не читается: {err}"))?;
    let releases: Vec<GhRelease> = serde_json::from_str(&body)
        .map_err(|err| format!("Ответ GitHub unexpected: {err}"))?;

    for release in &releases {
        if release.draft || release.prerelease {
            continue;
        }
        // Desktop tags are `vX.Y.Z`; Android sideloads use `android-vX.Y.Z`.
        let Some(tag_version) = release.tag_name.strip_prefix('v') else {
            continue;
        };
        let Ok(latest) = semver::Version::parse(tag_version) else {
            continue;
        };
        if latest <= current {
            continue;
        }
        return Ok(Some((latest, release.html_url.clone())));
    }
    Ok(None)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<UpdateInfo, String> {
    let current = app.package_info().version.clone();
    let fetch_current = current.clone();
    let found = tauri::async_runtime::spawn_blocking(move || fetch_latest_desktop(fetch_current))
        .await
        .map_err(|_| "Проверка прервана".to_string())??;
    Ok(match found {
        Some((latest, url)) => UpdateInfo {
            current: current.to_string(),
            latest: latest.to_string(),
            available: true,
            url,
        },
        None => UpdateInfo {
            current: current.to_string(),
            latest: current.to_string(),
            available: false,
            url: String::new(),
        },
    })
}

/// Opens the release page in the default browser. Restricted to the project's
/// own releases prefix to keep the command from becoming a generic launcher.
#[tauri::command]
pub fn open_release(url: String) -> Result<(), String> {
    if !is_release_url(&url) {
        return Err("Ссылка ведёт не на релизы Dictator".into());
    }
    let status = if cfg!(target_os = "macos") {
        Command::new("open").arg(&url).status()
    } else if cfg!(target_os = "windows") {
        // Empty title: `start` eats the first quoted argument as a window title.
        Command::new("cmd")
            .args(["/C", "start", "", &url])
            .status()
    } else {
        Command::new("xdg-open").arg(&url).status()
    };
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("Браузер завершился с ошибкой {status}")),
        Err(err) => Err(format!("Не удалось открыть браузер: {err}")),
    }
}

fn is_release_url(url: &str) -> bool {
    url.starts_with(RELEASES_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_project_release_urls_pass() {
        assert!(is_release_url("https://github.com/LenarBad/dictator/releases/latest"));
        assert!(is_release_url(
            "https://github.com/LenarBad/dictator/releases/tag/v0.7.2"
        ));
        assert!(!is_release_url("https://example.com/"));
        // Lookalike hosts must not pass: the prefix pins scheme + host + repo.
        assert!(!is_release_url("https://github.com.evil.com/LenarBad/dictator/releases"));
        assert!(!is_release_url("https://github.com/LenarBad/dictator"));
    }
}
