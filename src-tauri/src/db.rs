//! 本地 SQLite 存储。所有时间都是本机本地时间，格式 `YYYY-MM-DD HH:MM:SS`。

use crate::timeparse::{fmt_dt, Kind, Plan};
use chrono::{Duration, NaiveDateTime};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: i64,
    pub raw: String,
    pub title: String,
    pub note: String,
    pub category: String,
    pub kind: Kind,
    pub due_at: Option<String>,
    pub next_remind_at: Option<String>,
    pub needs_review: bool,
    /// pending 整理中 / done 已整理 / failed 失败待重试 / nokey 未设置 AI / user 用户改过
    pub ai_status: String,
    pub done: bool,
    pub done_at: Option<String>,
    pub alerting: bool,
    pub created_at: String,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    raw TEXT NOT NULL,
    title TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT 'remind',
    due_at TEXT,
    next_remind_at TEXT,
    needs_review INTEGER NOT NULL DEFAULT 0,
    ai_status TEXT NOT NULL DEFAULT 'pending',
    ai_attempts INTEGER NOT NULL DEFAULT 0,
    last_ai_at TEXT,
    done INTEGER NOT NULL DEFAULT 0,
    done_at TEXT,
    alerting INTEGER NOT NULL DEFAULT 0,
    last_fired_at TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_items_next ON items(done, next_remind_at);
CREATE TABLE IF NOT EXISTS corrections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    raw TEXT NOT NULL,
    result TEXT NOT NULL,
    created_at TEXT NOT NULL
);
";

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA journal_mode=WAL;")?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

fn opt(d: Option<NaiveDateTime>) -> Option<String> {
    d.map(fmt_dt)
}

fn from_row(r: &Row) -> rusqlite::Result<Item> {
    let kind: String = r.get("kind")?;
    Ok(Item {
        id: r.get("id")?,
        raw: r.get("raw")?,
        title: r.get("title")?,
        note: r.get("note")?,
        category: r.get("category")?,
        kind: Kind::parse(&kind),
        due_at: r.get("due_at")?,
        next_remind_at: r.get("next_remind_at")?,
        needs_review: r.get::<_, i64>("needs_review")? != 0,
        ai_status: r.get("ai_status")?,
        done: r.get::<_, i64>("done")? != 0,
        done_at: r.get("done_at")?,
        alerting: r.get::<_, i64>("alerting")? != 0,
        created_at: r.get("created_at")?,
    })
}

pub fn insert(conn: &Connection, raw: &str, title: &str, plan: &Plan, now: NaiveDateTime) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO items (raw, title, kind, due_at, next_remind_at, needs_review, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            raw,
            title,
            plan.kind.as_str(),
            opt(plan.due_at),
            opt(plan.next_remind_at),
            plan.defaulted as i64,
            fmt_dt(now)
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<Item>> {
    conn.query_row("SELECT * FROM items WHERE id = ?1", [id], from_row).optional()
}

fn query(conn: &Connection, sql: &str, args: Vec<String>) -> rusqlite::Result<Vec<Item>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(params_from_iter(args), from_row)?;
    rows.collect()
}

/// 主窗口的列表。view: today / week / later / all / done / search
pub fn list(
    conn: &Connection,
    view: &str,
    category: Option<&str>,
    q: Option<&str>,
    now: NaiveDateTime,
) -> rusqlite::Result<Vec<Item>> {
    let day0 = now.date().and_hms_opt(0, 0, 0).unwrap();
    let tomorrow = fmt_dt(day0 + Duration::days(1));
    let week_end = fmt_dt(day0 + Duration::days(7));
    let mut where_: Vec<String> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let order;
    match view {
        "today" => {
            where_.push("done = 0 AND kind != 'none' AND due_at < ?".into());
            args.push(tomorrow);
            order = "due_at ASC";
        }
        "week" => {
            where_.push("done = 0 AND kind != 'none' AND due_at < ?".into());
            args.push(week_end);
            order = "due_at ASC";
        }
        "later" => {
            where_.push("done = 0 AND (kind = 'none' OR due_at >= ?)".into());
            args.push(week_end);
            order = "COALESCE(due_at, '9999') ASC, created_at DESC";
        }
        "done" => {
            where_.push("done = 1".into());
            order = "done_at DESC";
        }
        "search" => {
            order = "done ASC, COALESCE(due_at, '9999') ASC";
        }
        _ => {
            where_.push("done = 0".into());
            order = "COALESCE(due_at, '9999') ASC, created_at DESC";
        }
    }
    if let Some(c) = category.filter(|c| !c.is_empty()) {
        where_.push("category = ?".into());
        args.push(c.to_string());
    }
    if let Some(q) = q.map(str::trim).filter(|q| !q.is_empty()) {
        where_.push("(title LIKE ? OR raw LIKE ? OR note LIKE ?)".into());
        let like = format!("%{q}%");
        args.extend([like.clone(), like.clone(), like]);
    }
    let w = if where_.is_empty() { "1".to_string() } else { where_.join(" AND ") };
    let sql = format!("SELECT * FROM items WHERE {w} ORDER BY {order} LIMIT 500");
    query(conn, &sql, args)
}

pub fn counts(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<(i64, i64)> {
    let day0 = now.date().and_hms_opt(0, 0, 0).unwrap();
    let tomorrow = fmt_dt(day0 + Duration::days(1));
    let today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at < ?1",
        [tomorrow],
        |r| r.get(0),
    )?;
    Ok((today, overdue_count(conn, now)?))
}

pub fn overdue_count(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at < ?1",
        [fmt_dt(now)],
        |r| r.get(0),
    )
}

pub fn mark_ai_attempt(conn: &Connection, id: i64, now: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET ai_attempts = ai_attempts + 1, last_ai_at = ?2 WHERE id = ?1",
        params![id, fmt_dt(now)],
    )?;
    Ok(())
}

pub fn set_ai_status(conn: &Connection, id: i64, status: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET ai_status = ?2 WHERE id = ?1", params![id, status])?;
    Ok(())
}

/// 写入 AI 整理结果。用户已经手动改过的不覆盖；已经弹过提醒的不改提醒时间。
pub fn apply_ai(
    conn: &Connection,
    id: i64,
    title: &str,
    note: &str,
    category: &str,
    plan: &Plan,
    needs_review: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET title = ?2, note = ?3, category = ?4, kind = ?5, due_at = ?6,
             next_remind_at = CASE WHEN last_fired_at IS NULL AND done = 0 THEN ?7 ELSE next_remind_at END,
             needs_review = ?8, ai_status = 'done'
         WHERE id = ?1 AND ai_status IN ('pending', 'failed', 'nokey')",
        params![
            id,
            title,
            note,
            category,
            plan.kind.as_str(),
            opt(plan.due_at),
            opt(plan.next_remind_at),
            needs_review as i64
        ],
    )?;
    Ok(())
}

/// 用户手动修改。修改记录会作为例子带给 AI，越用越准。
pub fn user_update(
    conn: &Connection,
    id: i64,
    title: &str,
    category: &str,
    plan: &Plan,
    now: NaiveDateTime,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET title = ?2, category = ?3, kind = ?4, due_at = ?5, next_remind_at = ?6,
             needs_review = 0, ai_status = 'user', alerting = 0, last_fired_at = NULL
         WHERE id = ?1",
        params![
            id,
            title,
            category,
            plan.kind.as_str(),
            opt(plan.due_at),
            if plan.next_remind_at.map(|n| n < now).unwrap_or(false) {
                // 改成了过去的时间：马上提醒
                Some(fmt_dt(now))
            } else {
                opt(plan.next_remind_at)
            }
        ],
    )?;
    if let Some(it) = get(conn, id)? {
        let result = serde_json::json!({
            "title": it.title,
            "category": it.category,
            "time_kind": it.kind.as_str(),
            "datetime": it.due_at,
            "recorded_at": it.created_at,
        });
        conn.execute(
            "INSERT INTO corrections (raw, result, created_at) VALUES (?1, ?2, ?3)",
            params![it.raw, result.to_string(), fmt_dt(now)],
        )?;
        conn.execute(
            "DELETE FROM corrections WHERE id NOT IN (SELECT id FROM corrections ORDER BY id DESC LIMIT 50)",
            [],
        )?;
    }
    Ok(())
}

pub fn recent_corrections(conn: &Connection, limit: i64) -> rusqlite::Result<Vec<(String, String)>> {
    let mut st = conn.prepare("SELECT raw, result FROM corrections ORDER BY id DESC LIMIT ?1")?;
    let rows = st.query_map([limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

pub fn complete(conn: &Connection, id: i64, now: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET done = 1, done_at = ?2, alerting = 0, next_remind_at = NULL, needs_review = 0 WHERE id = ?1",
        params![id, fmt_dt(now)],
    )?;
    Ok(())
}

pub fn reopen(conn: &Connection, id: i64, next: Option<NaiveDateTime>) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET done = 0, done_at = NULL, next_remind_at = ?2, last_fired_at = NULL WHERE id = ?1",
        params![id, opt(next)],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM items WHERE id = ?1", [id])?;
    Ok(())
}

pub fn snooze(conn: &Connection, id: i64, next: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET alerting = 0, next_remind_at = ?2 WHERE id = ?1",
        params![id, fmt_dt(next)],
    )?;
    Ok(())
}

/// 到点（或关机期间错过）需要弹出的提醒。
pub fn due_to_fire(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<Item>> {
    query(
        conn,
        "SELECT * FROM items WHERE done = 0 AND next_remind_at IS NOT NULL AND next_remind_at <= ? ORDER BY next_remind_at",
        vec![fmt_dt(now)],
    )
}

pub fn mark_fired(conn: &Connection, id: i64, next: NaiveDateTime, now: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET alerting = 1, last_fired_at = ?3, next_remind_at = ?2 WHERE id = ?1",
        params![id, fmt_dt(next), fmt_dt(now)],
    )?;
    Ok(())
}

pub fn alerting(conn: &Connection) -> rusqlite::Result<Vec<Item>> {
    query(
        conn,
        "SELECT * FROM items WHERE done = 0 AND alerting = 1 ORDER BY due_at",
        vec![],
    )
}

/// 需要（重新）交给 AI 整理的待办：失败的每 5 分钟重试，最多 6 次。
pub fn pending_ai(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT id FROM items WHERE ai_status IN ('pending', 'failed') AND ai_attempts < 6
           AND (last_ai_at IS NULL OR last_ai_at < ?1) ORDER BY id DESC LIMIT 3",
    )?;
    let rows = st.query_map([fmt_dt(now - Duration::minutes(5))], |r| r.get(0))?;
    rows.collect()
}

/// 设置好 AI 之后，之前没整理的重新排队。
pub fn requeue_ai(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET ai_status = 'pending', ai_attempts = 0, last_ai_at = NULL
         WHERE ai_status IN ('nokey', 'failed') AND done = 0",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        c
    }

    #[test]
    fn reminder_lifecycle() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("提醒我 L-SLA-261126-FT 得发货了", t0), t0);
        let id = insert(&c, "提醒我 L-SLA-261126-FT 得发货了", "L-SLA-261126-FT 发货", &p, t0).unwrap();

        assert!(due_to_fire(&c, t0).unwrap().is_empty());
        assert_eq!(list(&c, "today", None, None, t0).unwrap().len(), 1);

        let t1 = parse_dt("2026-11-29 17:00").unwrap();
        let due = due_to_fire(&c, t1).unwrap();
        assert_eq!(due.len(), 1);
        mark_fired(&c, id, parse_dt("2026-11-29 19:00").unwrap(), t1).unwrap();
        assert_eq!(alerting(&c).unwrap().len(), 1);
        assert_eq!(overdue_count(&c, t1 + Duration::minutes(1)).unwrap(), 1);

        // 没点完成：19:00 再次到期
        assert!(due_to_fire(&c, parse_dt("2026-11-29 18:00").unwrap()).unwrap().is_empty());
        assert_eq!(due_to_fire(&c, parse_dt("2026-11-29 19:00").unwrap()).unwrap().len(), 1);

        complete(&c, id, t1).unwrap();
        assert!(alerting(&c).unwrap().is_empty());
        assert!(due_to_fire(&c, parse_dt("2026-11-30 19:00").unwrap()).unwrap().is_empty());
        assert_eq!(list(&c, "done", None, None, t1).unwrap().len(), 1);
    }

    #[test]
    fn ai_does_not_override_user_edits() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("下周三报价", t0), t0);
        let id = insert(&c, "下周三报价", "下周三报价", &p, t0).unwrap();
        user_update(&c, id, "给 GB-LC 报价", "客户订单", &p, t0).unwrap();
        apply_ai(&c, id, "AI 标题", "", "其他", &p, false).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!(it.title, "给 GB-LC 报价");
        assert_eq!(recent_corrections(&c, 10).unwrap().len(), 1);
    }

    #[test]
    fn search_finds_order_numbers() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("研究一下", t0), t0);
        insert(&c, "L-SLA-261126-FT 想法", "L-SLA-261126-FT", &p, t0).unwrap();
        assert_eq!(list(&c, "search", None, Some("261126"), t0).unwrap().len(), 1);
        assert_eq!(list(&c, "later", None, None, t0).unwrap().len(), 1);
    }
}
