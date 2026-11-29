//! 自动更新：到 GitHub 上本仓库的最新正式版本里找安装包，下载、核对后安装。
//! 只从 github.com 上本仓库的发布页用 HTTPS 下载，并核对文件大小和 SHA-256。

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/bob-bhy/Qiuicknote/releases/latest";
/// GitHub 接口限流（同一个网络出口每小时 60 次）时改用发布页：它会跳转到最新版本的地址。
const LATEST_PAGE: &str = "https://github.com/bob-bhy/Qiuicknote/releases/latest";
const DOWNLOAD: &str = "https://github.com/bob-bhy/Qiuicknote/releases/download";
const UA: &str = "QuickNote-updater";

#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Clone)]
pub struct Found {
    pub version: String,
    pub notes: String,
    pub asset: Asset,
}

/// 当前系统用哪个安装包。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Os {
    Windows,
    Mac,
    Other,
}

pub fn this_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Other
    }
}

fn pick_asset(assets: &[Asset], os: Os) -> Option<Asset> {
    let ok = |a: &&Asset| {
        let n = a.name.to_lowercase();
        match os {
            Os::Windows => n.ends_with("-setup.exe") && n.contains("x64"),
            Os::Mac => n.ends_with(".dmg"),
            Os::Other => false,
        }
    };
    assets.iter().find(ok).cloned()
}

fn version_of(tag: &str) -> Option<semver::Version> {
    semver::Version::parse(tag.trim().trim_start_matches(['v', 'V'])).ok()
}

/// 从 GitHub 返回的发布信息里判断有没有比 current 新的版本。
fn find_in(json: &str, current: &str, os: Os) -> Result<Option<Found>, String> {
    let rel: Release = serde_json::from_str(json).map_err(|e| format!("发布信息格式不对：{e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(None);
    }
    let (Some(latest), Some(cur)) = (version_of(&rel.tag_name), version_of(current)) else {
        return Ok(None);
    };
    if latest <= cur {
        return Ok(None);
    }
    let Some(asset) = pick_asset(&rel.assets, os) else {
        return Ok(None);
    };
    Ok(Some(Found { version: latest.to_string(), notes: rel.body.unwrap_or_default().trim().to_string(), asset }))
}

fn client(secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(secs))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn check(current: &str) -> Result<Option<Found>, String> {
    let resp = client(30)?
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("连不上 GitHub：{e}"))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        // 还没有发布过正式版本
        return Ok(None);
    }
    if !resp.status().is_success() {
        let status = resp.status();
        return check_via_page(current).await.map_err(|e| format!("GitHub 返回错误 {status}；{e}"));
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    find_in(&text, current, this_os())
}

async fn check_via_page(current: &str) -> Result<Option<Found>, String> {
    let resp = client(30)?.get(LATEST_PAGE).send().await.map_err(|e| format!("连不上 GitHub：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("发布页返回错误 {}", resp.status()));
    }
    Ok(tag_from_url(resp.url().as_str()).and_then(|tag| found_from_tag(&tag, current, this_os())))
}

/// 发布页跳转后的地址形如 …/releases/tag/v0.2.1；还没有发布过时只跳到 …/releases。
fn tag_from_url(url: &str) -> Option<String> {
    let tag = url.split("/releases/tag/").nth(1)?.split(['?', '#', '/']).next()?;
    (!tag.is_empty()).then(|| tag.to_string())
}

/// 只知道版本号时，按打包时固定的文件名拼出下载地址。
fn found_from_tag(tag: &str, current: &str, os: Os) -> Option<Found> {
    let (latest, cur) = (version_of(tag)?, version_of(current)?);
    if latest <= cur {
        return None;
    }
    let name = match os {
        Os::Windows => format!("QuickNote_{latest}_x64-setup.exe"),
        Os::Mac => format!("QuickNote_{latest}_universal.dmg"),
        Os::Other => return None,
    };
    let asset = Asset { browser_download_url: format!("{DOWNLOAD}/{tag}/{name}"), name, size: 0, digest: None };
    Some(Found { version: latest.to_string(), notes: String::new(), asset })
}

fn verify(bytes: &[u8], asset: &Asset) -> Result<(), String> {
    if asset.size > 0 && bytes.len() as u64 != asset.size {
        return Err(format!("下载不完整（{} / {} 字节），请稍后再试", bytes.len(), asset.size));
    }
    if let Some(want) = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) {
        let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        if !got.eq_ignore_ascii_case(want) {
            return Err("下载的安装包校验不通过，已放弃安装".into());
        }
    }
    Ok(())
}

/// 下载安装包到临时目录，核对后返回文件路径。
pub async fn download(asset: &Asset) -> Result<PathBuf, String> {
    let resp = client(600)?
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("下载失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败：{}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("下载失败：{e}"))?;
    verify(&bytes, asset)?;
    let dir = std::env::temp_dir().join("quicknote-update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(es)?;
    let path = dir.join(&asset.name);
    std::fs::write(&path, &bytes).map_err(es)?;
    Ok(path)
}

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// 安装的结果。
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub enum Installed {
    /// 已经开始安装，软件需要马上退出（Windows 安装程序装完会自动重新打开；Mac 由脚本重新打开）。
    Restarting,
    /// 没法自动替换，已经打开了安装包，让用户自己拖进"应用程序"。
    OpenedPackage,
}

/// Windows：用安装程序的"被动模式"安装（只显示进度条、不用点下一步），装完自动重新打开软件。
#[cfg(windows)]
pub fn install(path: &Path) -> Result<Installed, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // 用 start 打开，交给系统处理（和双击安装包一样）
    std::process::Command::new("cmd")
        .raw_arg(format!("/C start \"\" \"{}\" /P /UPDATE /R", path.display()))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("打不开安装程序：{e}"))?;
    Ok(Installed::Restarting)
}

/// Mac：打开 dmg，把新的 QuickNote.app 换到旧的位置，再重新打开。
/// 换不了（比如没权限、软件直接从 dmg 里运行）就打开 dmg 让用户自己拖。
#[cfg(target_os = "macos")]
pub fn install(path: &Path) -> Result<Installed, String> {
    use std::process::Command;
    let replaced = (|| -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(es)?;
        let app = exe
            .ancestors()
            .nth(3)
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or("找不到软件所在的位置")?
            .to_path_buf();
        let mount = std::env::temp_dir().join("quicknote-update-mnt");
        let _ = Command::new("hdiutil").arg("detach").arg(&mount).arg("-force").output();
        let _ = std::fs::create_dir_all(&mount);
        let out = Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
            .arg(&mount)
            .arg(path)
            .output()
            .map_err(es)?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        let result = (|| -> Result<(), String> {
            let src = std::fs::read_dir(&mount)
                .map_err(es)?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .ok_or("安装包里没有找到软件")?;
            let parent = app.parent().ok_or("找不到软件所在的位置")?;
            let fresh = parent.join(".QuickNote-new.app");
            let old = parent.join(".QuickNote-old.app");
            let _ = std::fs::remove_dir_all(&fresh);
            let _ = std::fs::remove_dir_all(&old);
            let st = Command::new("ditto").arg(&src).arg(&fresh).status().map_err(es)?;
            if !st.success() {
                let _ = std::fs::remove_dir_all(&fresh);
                return Err("没有权限替换旧版本".into());
            }
            std::fs::rename(&app, &old).map_err(es)?;
            if let Err(e) = std::fs::rename(&fresh, &app) {
                let _ = std::fs::rename(&old, &app);
                return Err(e.to_string());
            }
            let _ = std::fs::remove_dir_all(&old);
            let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&app).status();
            Ok(())
        })();
        let _ = Command::new("hdiutil").arg("detach").arg(&mount).arg("-force").output();
        result.map(|_| app)
    })();
    match replaced {
        Ok(app) => {
            // 等旧的退出后再打开新的
            Command::new("sh")
                .arg("-c")
                .arg("sleep 2; open \"$0\"")
                .arg(&app)
                .spawn()
                .map_err(es)?;
            Ok(Installed::Restarting)
        }
        Err(e) => {
            eprintln!("自动替换失败：{e}");
            Command::new("open").arg(path).status().map_err(es)?;
            Ok(Installed::OpenedPackage)
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn install(_path: &Path) -> Result<Installed, String> {
    Err("这个系统不支持自动更新".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "tag_name": "v0.3.0", "name": "随手记 v0.3.0", "draft": false, "prerelease": false,
      "body": "修了一些问题",
      "assets": [
        {"name": "QuickNote_0.3.0_universal.dmg", "size": 3, "browser_download_url": "https://github.com/x/y/releases/download/v0.3.0/QuickNote_0.3.0_universal.dmg", "digest": "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
        {"name": "QuickNote_0.3.0_x64_en-US.msi", "size": 9, "browser_download_url": "https://github.com/x/y/releases/download/v0.3.0/QuickNote_0.3.0_x64_en-US.msi"},
        {"name": "QuickNote_0.3.0_x64-setup.exe", "size": 9, "browser_download_url": "https://github.com/x/y/releases/download/v0.3.0/QuickNote_0.3.0_x64-setup.exe", "digest": null}
      ]
    }"#;

    #[test]
    fn finds_newer_version_for_each_system() {
        let w = find_in(SAMPLE, "0.2.0", Os::Windows).unwrap().unwrap();
        assert_eq!(w.version, "0.3.0");
        assert_eq!(w.notes, "修了一些问题");
        assert_eq!(w.asset.name, "QuickNote_0.3.0_x64-setup.exe");
        let m = find_in(SAMPLE, "0.2.0", Os::Mac).unwrap().unwrap();
        assert_eq!(m.asset.name, "QuickNote_0.3.0_universal.dmg");
    }

    #[test]
    fn same_or_older_is_not_an_update() {
        assert!(find_in(SAMPLE, "0.3.0", Os::Windows).unwrap().is_none());
        assert!(find_in(SAMPLE, "0.10.0", Os::Windows).unwrap().is_none());
        assert!(find_in(SAMPLE, "0.2.9", Os::Other).unwrap().is_none());
        let pre = SAMPLE.replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(find_in(&pre, "0.2.0", Os::Windows).unwrap().is_none());
    }

    #[test]
    fn falls_back_to_release_page() {
        assert_eq!(tag_from_url("https://github.com/bob-bhy/Qiuicknote/releases/tag/v0.3.0").as_deref(), Some("v0.3.0"));
        assert_eq!(tag_from_url("https://github.com/bob-bhy/Qiuicknote/releases"), None);
        let f = found_from_tag("v0.3.0", "0.2.0", Os::Windows).unwrap();
        assert_eq!(
            f.asset.browser_download_url,
            "https://github.com/bob-bhy/Qiuicknote/releases/download/v0.3.0/QuickNote_0.3.0_x64-setup.exe"
        );
        let m = found_from_tag("v0.3.0", "0.2.0", Os::Mac).unwrap();
        assert_eq!(m.asset.name, "QuickNote_0.3.0_universal.dmg");
        assert!(found_from_tag("v0.2.0", "0.2.0", Os::Windows).is_none());
    }

    #[test]
    fn checks_size_and_hash() {
        let rel: Release = serde_json::from_str(SAMPLE).unwrap();
        let dmg = &rel.assets[0];
        assert!(verify(b"abc", dmg).is_ok());
        assert!(verify(b"abd", dmg).is_err());
        assert!(verify(b"ab", dmg).is_err());
        let exe = &rel.assets[2];
        assert!(verify(b"123456789", exe).is_ok());
    }
}
