//! 待办的详情：备注、子任务、附件（截图、文件）。
//!
//! 附件复制一份放在数据目录的 attachments/<待办 id>/ 下面，原文件删了也不影响。
//! 每天自动备份时，附件也同步一份到备份文件夹的「附件」里。

use crate::timeparse::fmt_dt;
use chrono::NaiveDateTime;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS subtasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL,
    text TEXT NOT NULL,
    done INTEGER NOT NULL DEFAULT 0,
    pos REAL NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_subtasks_item ON subtasks(item_id, pos);
CREATE TABLE IF NOT EXISTS attachments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    rel_path TEXT NOT NULL,
    size INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_attachments_item ON attachments(item_id);
";

/// 单个附件最大 200 MB
pub const MAX_SIZE: u64 = 200 * 1024 * 1024;
const MAX_TEXT: usize = 300;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Subtask {
    pub id: i64,
    pub item_id: i64,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Attachment {
    pub id: i64,
    pub item_id: i64,
    pub name: String,
    pub size: u64,
    /// 图片可以显示缩略图
    pub image: bool,
    pub created_at: String,
    /// 文件还在不在（换了电脑、手动删了的显示「找不到文件」）
    pub missing: bool,
}

pub fn is_image(name: &str) -> bool {
    let n = name.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| n.ends_with(e))
}

fn clean_text(t: &str) -> String {
    t.trim().chars().take(MAX_TEXT).collect()
}

// ---------- 子任务 ----------

pub fn subtasks(conn: &Connection, item_id: i64) -> rusqlite::Result<Vec<Subtask>> {
    let mut st = conn.prepare("SELECT id, item_id, text, done FROM subtasks WHERE item_id = ?1 ORDER BY pos, id")?;
    let rows = st.query_map([item_id], |r| {
        Ok(Subtask { id: r.get(0)?, item_id: r.get(1)?, text: r.get(2)?, done: r.get::<_, i64>(3)? != 0 })
    })?;
    rows.collect()
}

/// 加几个子任务（粘贴多行时一次加好几个）。after：插在哪一个后面，不给就加在最后。
pub fn sub_add(conn: &Connection, item_id: i64, texts: &[String], after: Option<i64>, now: NaiveDateTime) -> rusqlite::Result<Vec<i64>> {
    let texts: Vec<String> = texts.iter().map(|t| clean_text(t)).filter(|t| !t.is_empty()).collect();
    if texts.is_empty() {
        return Ok(vec![]);
    }
    let (lo, hi): (f64, Option<f64>) = match after.and_then(|a| {
        conn.query_row("SELECT pos FROM subtasks WHERE id = ?1 AND item_id = ?2", params![a, item_id], |r| r.get::<_, f64>(0))
            .optional()
            .ok()
            .flatten()
    }) {
        Some(p) => {
            let next: Option<f64> = conn
                .query_row("SELECT MIN(pos) FROM subtasks WHERE item_id = ?1 AND pos > ?2", params![item_id, p], |r| r.get(0))?;
            (p, next)
        }
        None => {
            let max: Option<f64> = conn.query_row("SELECT MAX(pos) FROM subtasks WHERE item_id = ?1", [item_id], |r| r.get(0))?;
            (max.unwrap_or(0.0), None)
        }
    };
    let n = texts.len() as f64;
    let step = match hi {
        Some(h) => (h - lo) / (n + 1.0),
        None => 1.0,
    };
    let mut ids = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        conn.execute(
            "INSERT INTO subtasks (item_id, text, pos, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, t, lo + step * (i as f64 + 1.0), fmt_dt(now)],
        )?;
        ids.push(conn.last_insert_rowid());
    }
    Ok(ids)
}

pub fn sub_set_done(conn: &Connection, id: i64, done: bool) -> rusqlite::Result<()> {
    conn.execute("UPDATE subtasks SET done = ?2 WHERE id = ?1", params![id, done as i64])?;
    Ok(())
}

pub fn sub_edit(conn: &Connection, id: i64, text: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE subtasks SET text = ?2 WHERE id = ?1", params![id, clean_text(text)])?;
    Ok(())
}

pub fn sub_delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM subtasks WHERE id = ?1", [id])?;
    Ok(())
}

/// 重复待办排出下一次时，子任务也带过去（都没勾）
pub fn copy_subtasks(conn: &Connection, from: i64, to: i64, now: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO subtasks (item_id, text, done, pos, created_at) SELECT ?2, text, 0, pos, ?3 FROM subtasks WHERE item_id = ?1",
        params![from, to, fmt_dt(now)],
    )?;
    Ok(())
}

/// 各条待办的子任务（做完几个，一共几个）、附件个数
pub fn counts_for(conn: &Connection, ids: &[i64]) -> rusqlite::Result<std::collections::HashMap<i64, (i64, i64, i64)>> {
    let mut m = std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(m);
    }
    let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let mut st = conn.prepare(&format!(
        "SELECT item_id, COALESCE(SUM(done), 0), COUNT(*) FROM subtasks WHERE item_id IN ({list}) GROUP BY item_id"
    ))?;
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
        let (id, d, t) = r?;
        m.insert(id, (d, t, 0));
    }
    let mut st = conn.prepare(&format!("SELECT item_id, COUNT(*) FROM attachments WHERE item_id IN ({list}) GROUP BY item_id"))?;
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (id, n) = r?;
        m.entry(id).or_insert((0, 0, 0)).2 = n;
    }
    Ok(m)
}

// ---------- 附件 ----------

fn from_row(r: &rusqlite::Row, root: &Path) -> rusqlite::Result<Attachment> {
    let name: String = r.get(2)?;
    let rel: String = r.get(3)?;
    Ok(Attachment {
        id: r.get(0)?,
        item_id: r.get(1)?,
        image: is_image(&name),
        name,
        size: r.get::<_, i64>(4)? as u64,
        created_at: r.get(5)?,
        missing: !root.join(rel).exists(),
    })
}

pub fn attachments(conn: &Connection, root: &Path, item_id: i64) -> rusqlite::Result<Vec<Attachment>> {
    let mut st = conn.prepare("SELECT id, item_id, name, rel_path, size, created_at FROM attachments WHERE item_id = ?1 ORDER BY id")?;
    let rows = st.query_map([item_id], |r| from_row(r, root))?;
    rows.collect()
}

/// 附件在磁盘上的位置
pub fn path_of(conn: &Connection, root: &Path, id: i64) -> rusqlite::Result<Option<(PathBuf, String)>> {
    conn.query_row("SELECT rel_path, name FROM attachments WHERE id = ?1", [id], |r| {
        Ok((root.join(r.get::<_, String>(0)?), r.get::<_, String>(1)?))
    })
    .optional()
}

/// 文件名里不能有的字符换掉；同名的加 (2)、(3)
fn unique_name(dir: &Path, name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c })
        .collect();
    let clean = if clean.trim().is_empty() { "附件".to_string() } else { clean.trim().to_string() };
    if !dir.join(&clean).exists() {
        return clean;
    }
    let (stem, ext) = match clean.rfind('.') {
        Some(i) if i > 0 => (&clean[..i], &clean[i..]),
        _ => (clean.as_str(), ""),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|c| !dir.join(c).exists())
        .unwrap()
}

/// 把一份内容存成某条待办的附件
pub fn add_bytes(conn: &Connection, root: &Path, item_id: i64, name: &str, data: &[u8], now: NaiveDateTime) -> Result<Attachment, String> {
    if data.len() as u64 > MAX_SIZE {
        return Err(format!("「{name}」太大了（最大 200 MB）"));
    }
    let dir = root.join(item_id.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| format!("保存附件失败：{e}"))?;
    let fname = unique_name(&dir, name);
    std::fs::write(dir.join(&fname), data).map_err(|e| format!("保存附件失败：{e}"))?;
    insert(conn, root, item_id, &fname, data.len() as u64, now)
}

/// 复制一个文件进来当附件
pub fn add_file(conn: &Connection, root: &Path, item_id: i64, src: &Path, now: NaiveDateTime) -> Result<Attachment, String> {
    let meta = std::fs::metadata(src).map_err(|_| format!("找不到文件：{}", src.display()))?;
    let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "附件".into());
    if meta.is_dir() {
        return Err(format!("「{name}」是文件夹，只能添加文件"));
    }
    if meta.len() > MAX_SIZE {
        return Err(format!("「{name}」太大了（最大 200 MB）"));
    }
    let dir = root.join(item_id.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| format!("保存附件失败：{e}"))?;
    let fname = unique_name(&dir, &name);
    std::fs::copy(src, dir.join(&fname)).map_err(|e| format!("复制「{name}」失败：{e}"))?;
    insert(conn, root, item_id, &fname, meta.len(), now)
}

fn insert(conn: &Connection, root: &Path, item_id: i64, fname: &str, size: u64, now: NaiveDateTime) -> Result<Attachment, String> {
    let rel = format!("{item_id}/{fname}");
    conn.execute(
        "INSERT INTO attachments (item_id, name, rel_path, size, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![item_id, fname, rel, size as i64, fmt_dt(now)],
    )
    .map_err(|e| e.to_string())?;
    let id = conn.last_insert_rowid();
    conn.query_row("SELECT id, item_id, name, rel_path, size, created_at FROM attachments WHERE id = ?1", [id], |r| from_row(r, root))
        .map_err(|e| e.to_string())
}

pub fn delete_attachment(conn: &Connection, root: &Path, id: i64) -> rusqlite::Result<()> {
    if let Some((p, _)) = path_of(conn, root, id)? {
        let _ = std::fs::remove_file(p);
    }
    conn.execute("DELETE FROM attachments WHERE id = ?1", [id])?;
    Ok(())
}

/// 删除待办时：子任务、附件（连文件）一起删
pub fn delete_for_item(conn: &Connection, root: &Path, item_id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM subtasks WHERE item_id = ?1", [item_id])?;
    conn.execute("DELETE FROM attachments WHERE item_id = ?1", [item_id])?;
    let _ = std::fs::remove_dir_all(root.join(item_id.to_string()));
    Ok(())
}

/// 把 from 文件夹里有、to 里没有（或大小不一样）的附件复制过去。返回复制了几个。
pub fn mirror(from: &Path, to: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(from) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        let target = to.join(e.file_name());
        if p.is_dir() {
            n += mirror(&p, &target);
        } else {
            let same = match (std::fs::metadata(&p), std::fs::metadata(&target)) {
                (Ok(a), Ok(b)) => a.len() == b.len(),
                _ => false,
            };
            if !same && std::fs::create_dir_all(to).is_ok() && std::fs::copy(&p, &target).is_ok() {
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init(&c).unwrap();
        c
    }

    #[test]
    fn subtasks_order_and_counts() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("下周三给 GB-LC 报价", t0), t0);
        let id = crate::db::insert(&c, "下周三给 GB-LC 报价", "给 GB-LC 报价", &p, t0).unwrap();
        let ids = sub_add(&c, id, &["问清楚数量".into(), "找 H3C 拿底价".into()], None, t0).unwrap();
        // 插在第一个后面
        sub_add(&c, id, &["确认交期".into(), "  ".into()], Some(ids[0]), t0).unwrap();
        let s = subtasks(&c, id).unwrap();
        assert_eq!(s.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["问清楚数量", "确认交期", "找 H3C 拿底价"]);
        sub_set_done(&c, s[0].id, true).unwrap();
        let it = crate::db::get(&c, id).unwrap().unwrap();
        assert_eq!((it.sub_done, it.sub_total, it.attach_count), (1, 3, 0));
        sub_edit(&c, s[2].id, "找 H3C 拿特价").unwrap();
        sub_delete(&c, s[1].id).unwrap();
        assert_eq!(subtasks(&c, id).unwrap().len(), 2);
    }

    #[test]
    fn attachments_saved_and_deleted() {
        let c = mem();
        let root = std::env::temp_dir().join(format!("qn-att-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("研究一下", t0), t0);
        let id = crate::db::insert(&c, "x", "x", &p, t0).unwrap();
        let a = add_bytes(&c, &root, id, "截图.png", b"png-data", t0).unwrap();
        assert!(a.image && !a.missing);
        let b = add_bytes(&c, &root, id, "截图.png", b"png-2", t0).unwrap();
        assert_eq!(b.name, "截图 (2).png");
        let src = root.join("报价单.xlsx");
        std::fs::write(&src, b"xlsx").unwrap();
        let f = add_file(&c, &root, id, &src, t0).unwrap();
        assert!(!f.image);
        assert_eq!(attachments(&c, &root, id).unwrap().len(), 3);
        assert_eq!(crate::db::get(&c, id).unwrap().unwrap().attach_count, 3);
        // 备份时同步到别的文件夹
        let mirror_to = root.join("mirror");
        assert_eq!(mirror(&root.join(id.to_string()), &mirror_to.join(id.to_string())), 3);
        assert_eq!(mirror(&root.join(id.to_string()), &mirror_to.join(id.to_string())), 0);
        delete_attachment(&c, &root, a.id).unwrap();
        assert!(!root.join(format!("{id}/截图.png")).exists());
        delete_for_item(&c, &root, id).unwrap();
        assert!(attachments(&c, &root, id).unwrap().is_empty());
        assert!(!root.join(id.to_string()).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn repeating_item_carries_subtasks() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let pr = parse("每月 5 号对账", t0);
        let id = crate::db::insert(&c, "每月 5 号对账", "对账", &plan(&pr, t0), t0).unwrap();
        crate::db::set_repeat(&c, id, pr.repeat.as_deref().unwrap()).unwrap();
        sub_add(&c, id, &["导出银行流水".into(), "核对应收".into()], None, t0).unwrap();
        sub_set_done(&c, subtasks(&c, id).unwrap()[0].id, true).unwrap();
        let next = crate::db::complete(&c, id, parse_dt("2026-12-05 10:00").unwrap()).unwrap().unwrap();
        let s = subtasks(&c, next).unwrap();
        assert_eq!(s.len(), 2);
        assert!(s.iter().all(|x| !x.done));
    }
}
