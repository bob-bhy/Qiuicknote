//! 法定节假日和调休上班日（日历上显示「休」「班」）。
//! 软件里带一份（仓库根目录的 holidays.json），每天再到 GitHub 取一次最新的存到本地，
//! 这样国务院每年 11 月公布下一年的安排后，只要改仓库里这个文件，不用发新版本。

use std::path::{Path, PathBuf};
use std::time::Duration;

const BUILTIN: &str = include_str!("../../holidays.json");
const URL: &str = "https://raw.githubusercontent.com/bob-bhy/Qiuicknote/main/holidays.json";

fn cache(dir: &Path) -> PathBuf {
    dir.join("holidays.json")
}

fn valid(text: &str) -> Option<(String, usize)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let off = v.get("off")?.as_object()?.len();
    v.get("work")?.as_object()?;
    let updated = v.get("updated").and_then(|u| u.as_str()).unwrap_or("").to_string();
    (off > 0).then_some((updated, off))
}

/// 本地存的和软件里带的，哪个新用哪个
pub fn load(dir: &Path) -> String {
    let saved = std::fs::read_to_string(cache(dir)).ok().filter(|t| valid(t).is_some());
    match saved {
        Some(s) if valid(&s).map(|v| v.0) >= valid(BUILTIN).map(|v| v.0) => s,
        _ => BUILTIN.to_string(),
    }
}

/// 到 GitHub 取最新的；内容对、而且比现在的新才存下来。返回是否有变化
pub async fn refresh(dir: &Path) -> Result<bool, String> {
    let c = reqwest::Client::builder()
        .user_agent("QuickNote-holidays")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = c.get(URL).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("返回 {}", resp.status()));
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let Some((updated, _)) = valid(&text) else { return Err("内容不对".into()) };
    let cur = load(dir);
    if cur == text || valid(&cur).map(|v| v.0).as_deref() > Some(updated.as_str()) {
        return Ok(false);
    }
    std::fs::write(cache(dir), &text).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_is_valid() {
        let (_, n) = valid(BUILTIN).unwrap();
        assert!(n > 50);
        let v: serde_json::Value = serde_json::from_str(BUILTIN).unwrap();
        assert_eq!(v["off"]["2027-02-05"], "春节");
        assert_eq!(v["work"]["2026-02-28"], "春节");
    }

    #[test]
    fn newer_cache_wins_older_ignored() {
        let dir = std::env::temp_dir().join(format!("qn-hol-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(cache(&dir), r#"{"updated":"2000-01-01","off":{"2000-01-01":"元旦"},"work":{}}"#).unwrap();
        assert_eq!(load(&dir), BUILTIN);
        let newer = r#"{"updated":"2999-01-01","off":{"2999-01-01":"元旦"},"work":{}}"#;
        std::fs::write(cache(&dir), newer).unwrap();
        assert_eq!(load(&dir), newer);
        std::fs::write(cache(&dir), "坏的").unwrap();
        assert_eq!(load(&dir), BUILTIN);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
