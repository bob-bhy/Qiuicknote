//! 数据备份、恢复、导出。
//!
//! - 每天第一次检查时自动备份一份（SQLite 的 VACUUM INTO，得到一个完整的、可以单独打开的数据库文件），
//!   默认放在数据目录下的 backups 文件夹，也可以在设置里换到网盘同步的文件夹。保留最近 30 份。
//! - 恢复前先把现在的数据备份一份（「恢复前」），恢复错了还能恢复回来。
//! - 分类、周计划栏目在设置文件里，备份时一起记进备份文件，恢复时补回来（API Key 不放进备份）。

use crate::db;
use crate::timeparse::fmt_dt;
use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::{params, Connection, OpenFlags};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const KEEP: usize = 30;
const PREFIX: &str = "随手记备份-";

#[derive(Debug, Clone, Serialize)]
pub struct BackupInfo {
    pub name: String,
    pub path: String,
    /// 备份的时间 YYYY-MM-DD HH:MM:SS（文件名里没有时就用文件修改时间）
    pub at: String,
    /// auto 每天自动 / manual 手动 / before 恢复前自动备份
    pub kind: String,
    pub size: u64,
    /// 备份里有几条待办、几条没完成
    pub items: i64,
    pub open: i64,
}

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub categories: Vec<String>,
    pub plan_sections: Vec<String>,
}

/// 文件名：随手记备份-2026-11-29.db（每天自动）/ 随手记备份-2026-11-29-153012-手动.db / …-恢复前.db
fn file_name(now: NaiveDateTime, kind: &str) -> String {
    match kind {
        "auto" => format!("{PREFIX}{}.db", now.format("%Y-%m-%d")),
        "before" => format!("{PREFIX}{}-恢复前.db", now.format("%Y-%m-%d-%H%M%S")),
        _ => format!("{PREFIX}{}-手动.db", now.format("%Y-%m-%d-%H%M%S")),
    }
}

/// 把现在的数据完整地写到 path（不能已经存在）。snapshot 一起写进备份文件。
pub fn write(conn: &Connection, path: &Path, snap: &Snapshot) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("建不了备份文件夹：{e}"))?;
    }
    let tmp = path.with_extension("db.tmp");
    let _ = std::fs::remove_file(&tmp);
    conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy()]).map_err(|e| format!("备份失败：{e}"))?;
    {
        let b = Connection::open(&tmp).map_err(|e| e.to_string())?;
        b.execute(
            "INSERT INTO kv (key, value) VALUES ('backup-snapshot', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [serde_json::to_string(snap).unwrap_or_default()],
        )
        .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("备份失败：{e}"))?;
    Ok(())
}

/// 今天还没自动备份过就备份一份，并删掉多出来的旧的自动备份。返回新备份的路径。
pub fn daily(conn: &Connection, dir: &Path, now: NaiveDateTime, snap: &Snapshot) -> Result<Option<PathBuf>, String> {
    let path = dir.join(file_name(now, "auto"));
    if path.exists() {
        return Ok(None);
    }
    write(conn, &path, snap)?;
    prune(dir, KEEP);
    Ok(Some(path))
}

pub fn manual(conn: &Connection, dir: &Path, now: NaiveDateTime, kind: &str, snap: &Snapshot) -> Result<PathBuf, String> {
    let path = dir.join(file_name(now, kind));
    write(conn, &path, snap)?;
    // 「恢复前」的只留最近 10 份
    if kind == "before" {
        prune_kind(dir, "before", 10);
    }
    Ok(path)
}

fn kind_of(name: &str) -> &'static str {
    if name.ends_with("-恢复前.db") {
        "before"
    } else if name.ends_with("-手动.db") {
        "manual"
    } else {
        "auto"
    }
}

fn backup_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(PREFIX) && n.ends_with(".db"))
                .unwrap_or(false)
        })
        .collect();
    // 文件名里有日期，倒着排就是新的在前
    v.sort();
    v.reverse();
    v
}

fn prune_kind(dir: &Path, kind: &str, keep: usize) {
    let files: Vec<PathBuf> = backup_files(dir)
        .into_iter()
        .filter(|p| kind_of(&p.file_name().unwrap().to_string_lossy()) == kind)
        .collect();
    for p in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(p);
    }
}

/// 自动备份只留最近 keep 份（手动的、恢复前的不删）
pub fn prune(dir: &Path, keep: usize) {
    prune_kind(dir, "auto", keep);
}

fn at_of(name: &str, path: &Path) -> String {
    let s = name.trim_start_matches(PREFIX);
    if let Ok(d) = NaiveDateTime::parse_from_str(s.get(..17).unwrap_or(""), "%Y-%m-%d-%H%M%S") {
        return fmt_dt(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(s.get(..10).unwrap_or(""), "%Y-%m-%d") {
        // 每天的自动备份：用文件的修改时间（同一天）
        if let Some(m) = std::fs::metadata(path).ok().and_then(|m| m.modified().ok()) {
            let local: chrono::DateTime<chrono::Local> = m.into();
            let naive = local.naive_local();
            if naive.date() == d {
                return fmt_dt(naive.with_nanosecond_zero());
            }
        }
        return fmt_dt(d.and_hms_opt(0, 0, 0).unwrap());
    }
    String::new()
}

trait NoNanos {
    fn with_nanosecond_zero(self) -> NaiveDateTime;
}
impl NoNanos for NaiveDateTime {
    fn with_nanosecond_zero(self) -> NaiveDateTime {
        use chrono::Timelike;
        self.with_nanosecond(0).unwrap_or(self)
    }
}

/// 打开一个备份文件看看里面有什么（顺便检查是不是随手记的数据）
pub fn inspect(path: &Path) -> Result<BackupInfo, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|_| "打不开这个文件".to_string())?;
    let (items, open): (i64, i64) = c
        .query_row("SELECT COUNT(*), COALESCE(SUM(CASE WHEN done = 0 THEN 1 ELSE 0 END), 0) FROM items", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|_| "这不是随手记的数据文件".to_string())?;
    Ok(BackupInfo {
        kind: if name.starts_with(PREFIX) { kind_of(&name).to_string() } else { "file".into() },
        at: at_of(&name, path),
        size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        path: path.to_string_lossy().to_string(),
        name,
        items,
        open,
    })
}

/// 文件夹里的备份，新的在前
pub fn list(dir: &Path) -> Vec<BackupInfo> {
    let mut v: Vec<BackupInfo> = backup_files(dir).iter().filter_map(|p| inspect(p).ok()).collect();
    v.sort_by(|a, b| b.at.cmp(&a.at).then(b.name.cmp(&a.name)));
    v
}

/// 用备份文件替换现在的数据（调用前先备份一份现在的）。返回备份里记下的分类和周计划栏目。
pub fn restore(conn: &mut Connection, src: &Path) -> Result<Option<Snapshot>, String> {
    inspect(src)?;
    conn.restore(rusqlite::MAIN_DB, src, None::<fn(rusqlite::backup::Progress)>)
        .map_err(|e| format!("恢复失败：{e}"))?;
    // 旧版本的备份：补上新版本的表和字段
    db::init(conn).map_err(|e| format!("恢复失败：{e}"))?;
    let snap = crate::assist::kv_get(conn, "backup-snapshot")
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<Snapshot>(&v).ok());
    let _ = conn.execute("DELETE FROM kv WHERE key = 'backup-snapshot'", params![]);
    Ok(snap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan};

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("qn-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn daily_backup_and_restore() {
        let dir = tmpdir("a");
        let mut c = db::open(&dir.join("quicknote.db")).unwrap();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("下周三给 GB-LC 报价", t0), t0);
        db::insert(&c, "下周三给 GB-LC 报价", "GB-LC 报价", &p, t0).unwrap();
        let snap = Snapshot { categories: vec!["客户订单".into()], plan_sections: vec!["待发货".into()] };
        let bdir = dir.join("backups");
        let made = daily(&c, &bdir, t0, &snap).unwrap().unwrap();
        // 同一天不重复备份
        assert!(daily(&c, &bdir, t0, &snap).unwrap().is_none());
        let l = list(&bdir);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].items, l[0].open, l[0].kind.as_str()), (1, 1, "auto"));

        // 误删了：从备份恢复回来
        db::delete(&c, 1).unwrap();
        db::insert(&c, "后来记的", "后来记的", &p, t0).unwrap();
        let before = manual(&c, &bdir, t0, "before", &snap).unwrap();
        let got = restore(&mut c, &made).unwrap().unwrap();
        assert_eq!(got.categories, vec!["客户订单".to_string()]);
        let all = db::list(&c, "all", None, None, t0).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "GB-LC 报价");
        // 恢复前的那份也能恢复回去
        restore(&mut c, &before).unwrap();
        assert_eq!(db::list(&c, "all", None, None, t0).unwrap()[0].title, "后来记的");
        assert_eq!(list(&bdir).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_last_30_auto_backups() {
        let dir = tmpdir("b");
        let c = db::open(&dir.join("quicknote.db")).unwrap();
        let bdir = dir.join("backups");
        let snap = Snapshot::default();
        let t0 = parse_dt("2026-10-01 09:00").unwrap();
        for i in 0..33 {
            daily(&c, &bdir, t0 + chrono::Duration::days(i), &snap).unwrap();
        }
        manual(&c, &bdir, t0, "manual", &snap).unwrap();
        let l = list(&bdir);
        assert_eq!(l.iter().filter(|b| b.kind == "auto").count(), 30);
        assert_eq!(l.iter().filter(|b| b.kind == "manual").count(), 1);
        // 最新的在前
        assert!(l[0].name.contains("2026-11-02"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_other_files() {
        let dir = tmpdir("c");
        let f = dir.join("x.db");
        std::fs::write(&f, "not a database").unwrap();
        assert!(inspect(&f).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
