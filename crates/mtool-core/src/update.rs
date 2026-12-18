//! 更新检查：查询 GitHub Releases 并与当前版本比较。

use serde::{Deserialize, Serialize};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_UPDATE_REPO: &str = "WWWee80/MTool-Translator";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    /// 最新版本号（已去掉前缀 v）
    pub latest: String,
    /// 当前版本号
    pub current: String,
    /// 是否存在新版本
    pub newer: bool,
    /// 发布页地址（浏览器打开）
    pub html_url: String,
    /// 发布说明摘要
    pub notes: String,
    /// 发布时间
    pub published_at: String,
}

/// 解析版本号为三段数字（忽略前缀 v / 后缀 -beta 等）。
pub fn parse_version(v: &str) -> (u64, u64, u64) {
    let core = v.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+', ' ']).next().unwrap_or("");
    let mut parts = core.split('.');
    let num = |p: Option<&str>| -> u64 {
        p.unwrap_or("0")
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    };
    (num(parts.next()), num(parts.next()), num(parts.next()))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

fn release_obj_to_info(obj: &serde_json::Value, current: &str) -> Option<UpdateInfo> {
    let raw_tag = obj
        .get("tag_name")
        .or_else(|| obj.get("name"))
        .and_then(|v| v.as_str())?
        .trim();
    if raw_tag.is_empty() {
        return None;
    }
    let latest = raw_tag.trim_start_matches(['v', 'V']).to_string();
    Some(UpdateInfo {
        newer: is_newer(&latest, current),
        latest,
        current: current.to_string(),
        html_url: obj.get("html_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        notes: obj
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(500)
            .collect(),
        published_at: obj
            .get("published_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(19)
            .collect(),
    })
}

/// 查询最新 Release（`releases?per_page=10`，取版本号最大的一个）。
pub async fn check_latest_release(repo: &str, current: &str) -> Result<UpdateInfo, String> {
    let repo = if repo.trim().is_empty() { DEFAULT_UPDATE_REPO } else { repo.trim() };
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=10");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(format!("MTool-Translator-Rust/{current}"))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("网络请求失败: {e}"))?;
    let status = resp.status();
    if status.as_u16() == 404 {
        return Err(format!("仓库不存在或尚未发布 Release（{repo}）"));
    }
    if !status.is_success() {
        return Err(format!("GitHub API 返回 HTTP {}（可能触发匿名请求限流，请稍后重试）", status.as_u16()));
    }
    let data: serde_json::Value = resp.json().await.map_err(|e| format!("解析响应失败: {e}"))?;
    let mut best: Option<UpdateInfo> = None;
    if let Some(arr) = data.as_array() {
        for obj in arr {
            if let Some(info) = release_obj_to_info(obj, current) {
                let take = match &best {
                    None => true,
                    Some(b) => parse_version(&info.latest) > parse_version(&b.latest),
                };
                if take {
                    best = Some(info);
                }
            }
        }
    } else if let Some(info) = release_obj_to_info(&data, current) {
        best = Some(info);
    }
    best.ok_or_else(|| "未找到可用的 Release 信息".to_string())
}

/// 用系统默认浏览器打开 URL（Windows 使用 cmd start）。
pub fn open_url(url: &str) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("URL 为空".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x0800_0000)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打开浏览器失败: {e}"))
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打开浏览器失败: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("v2.1.0", "2.0.0"));
        assert!(is_newer("2.10.0", "2.9.9"));
        assert!(!is_newer("2.0.0", "2.0.0"));
        assert!(!is_newer("v1.9.9", "2.0.0"));
        assert_eq!(parse_version("v2.3.4-beta"), (2, 3, 4));
    }
}