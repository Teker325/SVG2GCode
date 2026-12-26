//! Фоновая проверка новых версий SVG2GCode на GitHub Releases.

use std::time::Duration;

pub const GITHUB_REPO: &str = "Teker325/SVG2GCode";
pub const GITHUB_RELEASE_API: &str = "https://api.github.com/repos/Teker325/SVG2GCode/releases/latest";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/Teker325/SVG2GCode/releases/latest";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub update_available: bool,
    pub url: String,
}

impl UpdateInfo {
    pub fn none(current_version: &str) -> Self {
        Self {
            current: current_version.to_string(),
            latest: current_version.to_string(),
            update_available: false,
            url: GITHUB_RELEASES_URL.to_string(),
        }
    }
}

/// Извлечь числовые компоненты версии (`"v1.0.3"` -> `vec![1, 0, 3]`).
pub fn parse_version(text: &str) -> Vec<u32> {
    let trimmed = text.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return vec![0];
    }
    let head = trimmed.split('-').next().unwrap_or("");
    let mut nums: Vec<u32> = Vec::new();
    let mut cur = String::new();
    for ch in head.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(v) = cur.parse::<u32>() {
                nums.push(v);
            }
            cur.clear();
        }
    }
    if !cur.is_empty() {
        if let Ok(v) = cur.parse::<u32>() {
            nums.push(v);
        }
    }
    if nums.is_empty() {
        vec![0]
    } else {
        nums
    }
}

/// Вернуть `true`, если `latest` строго новее `current`.
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let mut a = parse_version(latest);
    let mut b = parse_version(current);
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// Разобрать JSON-ответ GitHub Releases API с проверкой безопасности ссылки.
pub fn parse_release_payload(payload: &str, current_version: &str) -> UpdateInfo {
    let mut info = UpdateInfo::none(current_version);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) else {
        return info;
    };
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if tag.is_empty() {
        return info;
    }
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    let raw_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or(GITHUB_RELEASES_URL)
        .trim();
    let safe_url = if raw_url.starts_with("https://github.com/") {
        raw_url.to_string()
    } else {
        GITHUB_RELEASES_URL.to_string()
    };
    info.update_available = is_newer_version(&latest, current_version);
    info.latest = latest;
    info.url = safe_url;
    info
}

/// Проверить последний релиз на GitHub. Никогда не паникует и не бросает ошибок.
pub fn check_for_update(current_version: &str, timeout_secs: f64) -> UpdateInfo {
    let info = UpdateInfo::none(current_version);
    if let Ok(flag) = std::env::var("SVG2GCODE_NO_UPDATE_CHECK") {
        let low = flag.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "1" | "true" | "yes") {
            return info;
        }
    }
    let dur = Duration::from_secs_f64(timeout_secs.max(0.5));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(dur)
        .timeout_read(dur)
        .timeout_write(dur)
        .build();
    let resp = agent
        .get(GITHUB_RELEASE_API)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", &format!("SVG2GCode/{current_version}"))
        .call();
    match resp {
        Ok(r) => match r.into_string() {
            Ok(body) => parse_release_payload(&body, current_version),
            Err(_) => info,
        },
        Err(_) => info,
    }
}
