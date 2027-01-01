//! 删除后可以撤销：删之前把这条待办（连同子任务、附件记录、周计划里的关联）原样记下来，
//! 附件文件先挪到 attachments-trash/ 里。点「撤销」时原样放回去。
//!
//! 只记最近几次删除（放在内存里），软件重开后就不能撤销了；挪走的附件文件下次启动时清掉。

use rusqlite::types::{Value, ValueRef};
use rusqlite::{params_from_iter, Connection};
use std::path::Path;
use std::sync::Mutex;

/// 一行数据：列名和值
type Row = Vec<(String, Value)>;

struct Snap {
    id: i64,
    item: Row,
    subtasks: Vec<Row>,
    attachments: Vec<Row>,
    logs: Vec<Row>,
    /// 周计划里指着这条待办的行
    plan_lines: Vec<i64>,
}

struct Batch {
    token: u64,
    snaps: Vec<Snap>,
}

static BATCHES: Mutex<Vec<Batch>> = Mutex::new(Vec::new());
static NEXT: Mutex<u64> = Mutex::new(1);
/// 最多留几次删除可以撤销
const KEEP: usize = 8;

fn rows(conn: &Connection, sql: &str, id: i64) -> rusqlite::Result<Vec<Row>> {
    let mut st = conn.prepare(sql)?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut q = st.query([id])?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        let mut row = Vec::with_capacity(names.len());
        for (i, n) in names.iter().enumerate() {
            let v = match r.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(x) => Value::Integer(x),
                ValueRef::Real(x) => Value::Real(x),
                ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(b) => Value::Blob(b.to_vec()),
            };
            row.push((n.clone(), v));
        }
        out.push(row);
    }
    Ok(out)
}

fn insert(conn: &Connection, table: &str, row: &Row) -> rusqlite::Result<()> {
    let cols: Vec<&str> = row.iter().map(|(n, _)| n.as_str()).collect();
    let marks = vec!["?"; cols.len()].join(", ");
    let sql = format!("INSERT OR REPLACE INTO {table} ({}) VALUES ({marks})", cols.join(", "));
    conn.execute(&sql, params_from_iter(row.iter().map(|(_, v)| v)))?;
    Ok(())
}

fn trash_dir(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("attachments-trash")
}

/// 删除这些待办，返回撤销用的编号（一条都没删时返回 0）
pub fn delete(conn: &Connection, data_dir: &Path, ids: &[i64]) -> rusqlite::Result<u64> {
    let att = data_dir.join("attachments");
    let mut snaps = Vec::new();
    let tx = conn.unchecked_transaction()?;
    for &id in ids {
        let item = rows(conn, "SELECT * FROM items WHERE id = ?1", id)?;
        let Some(item) = item.into_iter().next() else { continue };
        let subtasks = rows(conn, "SELECT * FROM subtasks WHERE item_id = ?1", id)?;
        let attachments = rows(conn, "SELECT * FROM attachments WHERE item_id = ?1", id)?;
        let logs = rows(conn, "SELECT * FROM follow_logs WHERE item_id = ?1", id)?;
        let plan_lines = {
            let mut st = conn.prepare("SELECT id FROM plan_lines WHERE item_id = ?1")?;
            let v = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
            v
        };
        conn.execute("DELETE FROM items WHERE id = ?1", [id])?;
        conn.execute("DELETE FROM subtasks WHERE item_id = ?1", [id])?;
        conn.execute("DELETE FROM attachments WHERE item_id = ?1", [id])?;
        conn.execute("DELETE FROM follow_logs WHERE item_id = ?1", [id])?;
        crate::plan::on_item_deleted(conn, id)?;
        snaps.push(Snap { id, item, subtasks, attachments, logs, plan_lines });
    }
    tx.commit()?;
    if snaps.is_empty() {
        return Ok(0);
    }
    // 附件文件先挪走，撤销时再挪回来
    let td = trash_dir(data_dir);
    for s in &snaps {
        let from = att.join(s.id.to_string());
        if from.exists() {
            let _ = std::fs::create_dir_all(&td);
            let to = td.join(s.id.to_string());
            let _ = std::fs::remove_dir_all(&to);
            if std::fs::rename(&from, &to).is_err() {
                let _ = std::fs::remove_dir_all(&from);
            }
        }
    }
    let token = {
        let mut n = NEXT.lock().unwrap();
        *n += 1;
        *n
    };
    let mut b = BATCHES.lock().unwrap();
    b.push(Batch { token, snaps });
    while b.len() > KEEP {
        let old = b.remove(0);
        for s in old.snaps {
            let _ = std::fs::remove_dir_all(td.join(s.id.to_string()));
        }
    }
    Ok(token)
}

/// 撤销一次删除。返回放回去了几条。
pub fn restore(conn: &Connection, data_dir: &Path, token: u64) -> Result<usize, String> {
    let batch = {
        let mut b = BATCHES.lock().unwrap();
        let i = b.iter().position(|x| x.token == token).ok_or("太久了，已经不能撤销")?;
        b.remove(i)
    };
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for s in &batch.snaps {
        insert(conn, "items", &s.item).map_err(|e| e.to_string())?;
        for r in &s.subtasks {
            insert(conn, "subtasks", r).map_err(|e| e.to_string())?;
        }
        for r in &s.attachments {
            insert(conn, "attachments", r).map_err(|e| e.to_string())?;
        }
        for r in &s.logs {
            insert(conn, "follow_logs", r).map_err(|e| e.to_string())?;
        }
        for l in &s.plan_lines {
            conn.execute("UPDATE plan_lines SET item_id = ?2 WHERE id = ?1 AND item_id IS NULL", [*l, s.id])
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    let td = trash_dir(data_dir);
    let att = data_dir.join("attachments");
    for s in &batch.snaps {
        let from = td.join(s.id.to_string());
        if from.exists() {
            let _ = std::fs::create_dir_all(&att);
            let _ = std::fs::rename(&from, att.join(s.id.to_string()));
        }
    }
    Ok(batch.snaps.len())
}

/// 启动时清掉上次挪走、没撤销的附件
pub fn purge(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(trash_dir(data_dir));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan};

    #[test]
    fn delete_then_restore_keeps_everything() {
        let dir = std::env::temp_dir().join(format!("qn-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("attachments")).unwrap();
        let c = Connection::open_in_memory().unwrap();
        crate::db::init(&c).unwrap();
        let t = parse_dt("2026-12-02 10:00").unwrap();
        let p = plan(&parse("GB-LC 报价", t), t);
        let a = crate::db::insert(&c, "GB-LC 报价", "GB-LC 报价", &p, t).unwrap();
        let b = crate::db::insert(&c, "IL-SLA 跟进", "IL-SLA 跟进", &p, t).unwrap();
        crate::detail::sub_add(&c, a, &["问交期".into()], None, t).unwrap();
        crate::detail::add_bytes(&c, &dir.join("attachments"), a, "报价.txt", b"hello", t).unwrap();
        c.execute("UPDATE items SET note = '备注', prio = 'high' WHERE id = ?1", [a]).unwrap();
        crate::follow::add(&c, a, "note", "客户确认了", t).unwrap();
        let tok = delete(&c, &dir, &[a, b]).unwrap();
        assert!(crate::follow::logs(&c, a).unwrap().is_empty());
        assert!(tok > 0);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        assert!(!dir.join("attachments").join(a.to_string()).exists());
        assert_eq!(restore(&c, &dir, tok).unwrap(), 2);
        let (note, prio): (String, String) =
            c.query_row("SELECT note, prio FROM items WHERE id = ?1", [a], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((note.as_str(), prio.as_str()), ("备注", "high"));
        assert_eq!(crate::detail::subtasks(&c, a).unwrap().len(), 1);
        assert_eq!(crate::follow::logs(&c, a).unwrap().len(), 1);
        assert!(dir.join("attachments").join(a.to_string()).exists());
        // 同一次不能撤销两遍
        assert!(restore(&c, &dir, tok).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
