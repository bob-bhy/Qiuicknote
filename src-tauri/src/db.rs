//! 本地 SQLite 存储。所有时间都是本机本地时间，格式 `YYYY-MM-DD HH:MM:SS`。

use crate::timeparse::{fmt_dt, Kind, Plan};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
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
    pub pinned: bool,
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
    init(&conn)?;
    Ok(conn)
}

/// 建表并按版本升级旧数据库。
pub(crate) fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    // 0.4.0：周计划
    conn.execute_batch(crate::plan::SCHEMA)?;
    // 0.5.0：简报、拖延提醒用的键值表
    conn.execute_batch(crate::assist::SCHEMA)?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        // 0.2.0：置顶
        let has_pinned = conn
            .prepare("SELECT pinned FROM items LIMIT 0")
            .is_ok();
        if !has_pinned {
            conn.execute_batch("ALTER TABLE items ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;")?;
        }
        conn.execute_batch("PRAGMA user_version = 1;")?;
    }
    if version < 2 {
        // 0.3.0：用户点标题改过的，AI 整理时不再覆盖标题
        if conn.prepare("SELECT title_edited FROM items LIMIT 0").is_err() {
            conn.execute_batch("ALTER TABLE items ADD COLUMN title_edited INTEGER NOT NULL DEFAULT 0;")?;
        }
        conn.execute_batch("PRAGMA user_version = 2;")?;
    }
    if version < 3 {
        conn.execute_batch("PRAGMA user_version = 3;")?;
    }
    if version < 4 {
        // 0.5.0：记下每条待办往后推了几次（拖延提醒用）
        if conn.prepare("SELECT postponed FROM items LIMIT 0").is_err() {
            conn.execute_batch("ALTER TABLE items ADD COLUMN postponed INTEGER NOT NULL DEFAULT 0;")?;
        }
        conn.execute_batch("PRAGMA user_version = 4;")?;
    }
    Ok(())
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
        pinned: r.get::<_, i64>("pinned")? != 0,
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

/// 没完成的，加上 since 以后记过或完成过的（一句话改待办、随口问用）
pub fn recent(conn: &Connection, since: NaiveDateTime) -> rusqlite::Result<Vec<Item>> {
    let s = fmt_dt(since);
    query(
        conn,
        "SELECT * FROM items WHERE done = 0 OR created_at >= ? OR done_at >= ? ORDER BY id DESC LIMIT 3000",
        vec![s.clone(), s],
    )
}

/// 主窗口的列表。view: today / upcoming / later / all / done / search
/// - today：今天到期的、已过期的，加上置顶的
/// - upcoming（接下来）：所有有时间的待办，按时间排
/// - later（稍后处理）：没有时间的待办
pub fn list(
    conn: &Connection,
    view: &str,
    category: Option<&str>,
    q: Option<&str>,
    now: NaiveDateTime,
) -> rusqlite::Result<Vec<Item>> {
    let day0 = now.date().and_hms_opt(0, 0, 0).unwrap();
    let tomorrow = fmt_dt(day0 + Duration::days(1));
    let mut where_: Vec<String> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let order;
    match view {
        "today" => {
            // 置顶的事不管哪天都显示在今天最上面
            where_.push("done = 0 AND (pinned = 1 OR (kind != 'none' AND due_at < ?))".into());
            args.push(tomorrow);
            order = "pinned DESC, COALESCE(due_at, '9999') ASC";
        }
        "upcoming" | "week" => {
            where_.push("done = 0 AND kind != 'none' AND due_at IS NOT NULL".into());
            order = "due_at ASC, pinned DESC";
        }
        "later" => {
            where_.push("done = 0 AND (kind = 'none' OR due_at IS NULL)".into());
            order = "pinned DESC, created_at DESC";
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
            order = "pinned DESC, COALESCE(due_at, '9999') ASC, created_at DESC";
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

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Counts {
    /// 今天已经完成的条数
    pub done_today: i64,
    /// 本周计划：勾掉了几行、一共几行
    pub plan_done: i64,
    pub plan_total: i64,
    pub today: i64,
    pub overdue: i64,
    pub upcoming: i64,
    pub later: i64,
    /// 每个分类下没完成的条数
    pub categories: std::collections::BTreeMap<String, i64>,
}

pub fn counts(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Counts> {
    let day0 = now.date().and_hms_opt(0, 0, 0).unwrap();
    let tomorrow = fmt_dt(day0 + Duration::days(1));
    let one = |sql: &str, args: Vec<String>| -> rusqlite::Result<i64> {
        conn.query_row(sql, params_from_iter(args), |r| r.get(0))
    };
    let mut st = conn.prepare("SELECT category, COUNT(*) FROM items WHERE done = 0 AND category != '' GROUP BY category")?;
    let categories = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let (plan_done, plan_total) = crate::plan::counts(conn, &crate::plan::week_key(now.date()))?;
    Ok(Counts {
        plan_done,
        plan_total,
        done_today: one("SELECT COUNT(*) FROM items WHERE done = 1 AND done_at >= ?", vec![fmt_dt(day0)])?,
        today: one("SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at < ?", vec![tomorrow])?,
        overdue: overdue_count(conn, now)?,
        upcoming: one("SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at IS NOT NULL", vec![])?,
        later: one("SELECT COUNT(*) FROM items WHERE done = 0 AND (kind = 'none' OR due_at IS NULL)", vec![])?,
        categories,
    })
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
        "UPDATE items SET title = CASE WHEN title_edited = 1 THEN title ELSE ?2 END, note = ?3, category = ?4, kind = ?5, due_at = ?6,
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
    // 已经到了（或过了）那天，又把日期往后改，算往后推了一次；提前改时间不算
    let old_due = get(conn, id)?.and_then(|it| it.due_at).as_deref().and_then(crate::timeparse::parse_dt);
    if let (Some(o), Some(n)) = (old_due, plan.due_at) {
        if o.date() <= now.date() && n.date() > o.date() {
            conn.execute("UPDATE items SET postponed = postponed + 1 WHERE id = ?1", [id])?;
        }
    }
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

#[derive(Debug, Serialize, PartialEq)]
pub struct DayStat {
    pub date: String,
    pub created: i64,
    pub done: i64,
}

/// 「回顾」页的统计。
#[derive(Debug, Default, Serialize)]
pub struct Stats {
    /// 从 start 到今天每天记了几条、完成几条
    pub days: Vec<DayStat>,
    /// 连续记录天数：今天记了就算到今天，今天还没记就算到昨天
    pub streak: i64,
    pub recorded_today: bool,
    pub best_streak: i64,
    pub week_created: i64,
    pub week_done: i64,
    /// 最近 30 天完成的、有时间的待办里，按时完成的比例（没有数据时为空）
    pub on_time_rate: Option<f64>,
    pub total_created: i64,
    pub total_done: i64,
    /// 最近 30 天按分类记了几条，多的在前
    pub categories: Vec<(String, i64)>,
}

fn per_day(conn: &Connection, sql: &str) -> rusqlite::Result<std::collections::BTreeMap<NaiveDate, i64>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut m = std::collections::BTreeMap::new();
    for row in rows {
        let (d, n) = row?;
        if let Ok(d) = NaiveDate::parse_from_str(&d, "%Y-%m-%d") {
            m.insert(d, n);
        }
    }
    Ok(m)
}

pub fn stats(conn: &Connection, start: NaiveDate, now: NaiveDateTime) -> rusqlite::Result<Stats> {
    let today = now.date();
    let created = per_day(conn, "SELECT substr(created_at, 1, 10), COUNT(*) FROM items GROUP BY 1")?;
    let done = per_day(conn, "SELECT substr(done_at, 1, 10), COUNT(*) FROM items WHERE done = 1 AND done_at IS NOT NULL GROUP BY 1")?;
    let mut days = Vec::new();
    let mut d = start.min(today);
    while d <= today {
        days.push(DayStat {
            date: d.format("%Y-%m-%d").to_string(),
            created: created.get(&d).copied().unwrap_or(0),
            done: done.get(&d).copied().unwrap_or(0),
        });
        d += Duration::days(1);
    }
    let recorded_today = created.contains_key(&today);
    let mut streak = 0;
    let mut d = if recorded_today { today } else { today - Duration::days(1) };
    while created.contains_key(&d) {
        streak += 1;
        d -= Duration::days(1);
    }
    let (mut best, mut run, mut prev): (i64, i64, Option<NaiveDate>) = (0, 0, None);
    for &d in created.keys() {
        run = if prev == Some(d - Duration::days(1)) { run + 1 } else { 1 };
        best = best.max(run);
        prev = Some(d);
    }
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let week0 = fmt_dt(monday.and_hms_opt(0, 0, 0).unwrap());
    let month0 = fmt_dt((today - Duration::days(29)).and_hms_opt(0, 0, 0).unwrap());
    let one = |sql: &str, arg: &str| -> rusqlite::Result<i64> { conn.query_row(sql, [arg], |r| r.get(0)) };
    let (on_time, timed): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(CASE WHEN (kind = 'deadline' AND done_at <= due_at)
                              OR (kind != 'deadline' AND substr(done_at, 1, 10) <= substr(due_at, 1, 10)) THEN 1 ELSE 0 END), 0),
                COUNT(*)
         FROM items WHERE done = 1 AND kind != 'none' AND due_at IS NOT NULL AND done_at >= ?1",
        [&month0],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut st = conn.prepare(
        "SELECT category, COUNT(*) FROM items WHERE category != '' AND created_at >= ?1 GROUP BY category ORDER BY 2 DESC, 1",
    )?;
    let categories = st
        .query_map([&month0], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Stats {
        days,
        streak,
        recorded_today,
        best_streak: best,
        week_created: one("SELECT COUNT(*) FROM items WHERE created_at >= ?1", &week0)?,
        week_done: one("SELECT COUNT(*) FROM items WHERE done = 1 AND done_at >= ?1", &week0)?,
        on_time_rate: (timed > 0).then(|| on_time as f64 / timed as f64),
        total_created: one("SELECT COUNT(*) FROM items WHERE created_at >= ?1", "0000")?,
        total_done: one("SELECT COUNT(*) FROM items WHERE done = 1 AND done_at >= ?1", "0000")?,
        categories,
    })
}

/// 点标题直接改：只改标题，提醒时间不动。也记下来给 AI 当例子。
pub fn set_title(conn: &Connection, id: i64, title: &str, now: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET title = ?2, title_edited = 1 WHERE id = ?1", params![id, title])?;
    if let Some(it) = get(conn, id)? {
        let result = serde_json::json!({ "title": it.title, "recorded_at": it.created_at });
        conn.execute(
            "INSERT INTO corrections (raw, result, created_at) VALUES (?1, ?2, ?3)",
            params![it.raw, result.to_string(), fmt_dt(now)],
        )?;
    }
    Ok(())
}

/// 分类改名：已有待办跟着改。
pub fn rename_category(conn: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET category = ?2 WHERE category = ?1", params![old, new])?;
    Ok(())
}

/// 删除分类：这个分类下的待办变成未分类。
pub fn clear_category(conn: &Connection, name: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET category = '' WHERE category = ?1", params![name])?;
    Ok(())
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

pub fn set_pinned(conn: &Connection, id: i64, pinned: bool) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET pinned = ?2 WHERE id = ?1", params![id, pinned as i64])?;
    Ok(())
}

/// 日历：某段时间内（含已完成）的待办。start、end 是 YYYY-MM-DD，含 start 不含 end。
pub fn range(conn: &Connection, start: &str, end: &str) -> rusqlite::Result<Vec<Item>> {
    query(
        conn,
        "SELECT * FROM items WHERE kind != 'none' AND due_at >= ? AND due_at < ? ORDER BY due_at",
        vec![format!("{start} 00:00:00"), format!("{end} 00:00:00")],
    )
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

/// 推到明天：今天或已过期的待办，日期改到明天（时刻不变），明天 9:00 提醒。
/// 截止日在明天以后的不改截止日，只是明天再提醒。
pub fn postpone_to_tomorrow(conn: &Connection, id: i64, now: NaiveDateTime) -> rusqlite::Result<()> {
    let Some(it) = get(conn, id)? else { return Ok(()) };
    let tomorrow = now.date() + Duration::days(1);
    let remind = tomorrow.and_hms_opt(9, 0, 0).unwrap();
    let due = it.due_at.as_deref().and_then(crate::timeparse::parse_dt);
    let new_due = match due {
        Some(d) if d.date() < tomorrow && it.kind != Kind::None => Some(tomorrow.and_time(d.time())),
        other => other,
    };
    let next = match new_due {
        Some(d) if it.kind == Kind::Remind && d > remind => d,
        _ => remind,
    };
    conn.execute(
        "UPDATE items SET alerting = 0, due_at = ?2, next_remind_at = ?3, needs_review = 0, postponed = postponed + 1 WHERE id = ?1",
        params![id, opt(new_due), if it.kind == Kind::None { None } else { Some(fmt_dt(next)) }],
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
        init(&c).unwrap();
        c
    }

    #[test]
    fn upgrades_old_database() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap(); // 0.1.0 的表，没有 pinned
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("研究一下", t0), t0);
        let id = insert(&c, "研究一下", "研究一下", &p, t0).unwrap();
        init(&c).unwrap();
        init(&c).unwrap(); // 重复打开不出错
        assert!(!get(&c, id).unwrap().unwrap().pinned);
    }

    #[test]
    fn pinned_items_show_in_today() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let idea = plan(&parse("研究一下报价工具", t0), t0);
        let a = insert(&c, "研究一下报价工具", "研究报价工具", &idea, t0).unwrap();
        let p = plan(&parse("今天下午五点发货", t0), t0);
        insert(&c, "今天下午五点发货", "发货", &p, t0).unwrap();
        assert_eq!(list(&c, "today", None, None, t0).unwrap().len(), 1);
        set_pinned(&c, a, true).unwrap();
        let l = list(&c, "today", None, None, t0).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].id, a);
    }

    #[test]
    fn postpone_moves_today_items_to_tomorrow() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("提醒我 L-SLA-261126-FT 得发货了", t0), t0);
        let id = insert(&c, "提醒我 L-SLA-261126-FT 得发货了", "发货", &p, t0).unwrap();
        postpone_to_tomorrow(&c, id, t0).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!(it.due_at.as_deref(), Some("2026-11-30 17:00:00"));
        assert_eq!(it.next_remind_at.as_deref(), Some("2026-11-30 17:00:00"));
        assert!(list(&c, "today", None, None, t0).unwrap().is_empty());

        // 截止日在后面的：只是明天 9:00 再提醒，截止日不动
        let p = plan(&parse("周五前报价", t0), t0);
        let id = insert(&c, "周五前报价", "报价", &p, t0).unwrap();
        postpone_to_tomorrow(&c, id, t0).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!(it.due_at.as_deref(), Some("2026-12-04 18:00:00"));
        assert_eq!(it.next_remind_at.as_deref(), Some("2026-11-30 09:00:00"));
    }

    #[test]
    fn calendar_range() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        for raw in ["12月2号报价", "12月31号对账", "1月5号续约"] {
            let p = plan(&parse(raw, t0), t0);
            insert(&c, raw, raw, &p, t0).unwrap();
        }
        assert_eq!(range(&c, "2026-12-01", "2027-01-01").unwrap().len(), 2);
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

    #[test]
    fn upcoming_later_and_counts() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 17:39").unwrap();
        for raw in ["今天晚上8点发货", "AE-HPC 下周三提醒我跟进一下", "1月5号续约", "提醒我 L-SLA-261126-FT 得发货了"] {
            let p = crate::timeparse::plan_with(&parse(raw, t0), t0, false);
            insert(&c, raw, raw, &p, t0).unwrap();
        }
        let up = list(&c, "upcoming", None, None, t0).unwrap();
        // 接下来：所有有时间的，不限 7 天，按时间排
        assert_eq!(up.iter().map(|i| i.raw.as_str()).collect::<Vec<_>>(), ["今天晚上8点发货", "AE-HPC 下周三提醒我跟进一下", "1月5号续约"]);
        let later = list(&c, "later", None, None, t0).unwrap();
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].raw, "提醒我 L-SLA-261126-FT 得发货了");
        let n = counts(&c, t0).unwrap();
        assert_eq!((n.today, n.overdue, n.upcoming, n.later), (1, 0, 3, 1));
    }

    #[test]
    fn title_edit_survives_ai() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("下周三给 GB-LC 报价", t0), t0);
        let id = insert(&c, "下周三给 GB-LC 报价", "下周三给 GB-LC 报价", &p, t0).unwrap();
        set_title(&c, id, "GB-LC 报价", t0).unwrap();
        // AI 晚到：时间和分类照常写入，标题保持用户改的
        apply_ai(&c, id, "给 GB-LC 报价", "", "客户订单", &p, false).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!(it.title, "GB-LC 报价");
        assert_eq!(it.category, "客户订单");
        assert_eq!(it.ai_status, "done");
        assert_eq!(recent_corrections(&c, 10).unwrap().len(), 1);
    }

    #[test]
    fn category_rename_and_delete() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("下周三给 GB-LC 报价", t0), t0);
        let id = insert(&c, "x", "x", &p, t0).unwrap();
        c.execute("UPDATE items SET category = '客户订单' WHERE id = ?1", [id]).unwrap();
        rename_category(&c, "客户订单", "订单").unwrap();
        assert_eq!(get(&c, id).unwrap().unwrap().category, "订单");
        assert_eq!(counts(&c, t0).unwrap().categories.get("订单"), Some(&1));
        clear_category(&c, "订单").unwrap();
        assert_eq!(get(&c, id).unwrap().unwrap().category, "");
    }

    #[test]
    fn stats_streak_and_heatmap() {
        let c = mem();
        let p = plan(&parse("研究一下", parse_dt("2026-11-20 10:00").unwrap()), parse_dt("2026-11-20 10:00").unwrap());
        // 11-20、11-21 记过；11-25 到 11-28 连续 4 天；今天 11-29 还没记
        for d in ["2026-11-20", "2026-11-21", "2026-11-25", "2026-11-26", "2026-11-27", "2026-11-28", "2026-11-28"] {
            insert(&c, "x", "x", &p, parse_dt(&format!("{d} 10:00")).unwrap()).unwrap();
        }
        let now = parse_dt("2026-11-29 18:00").unwrap();
        let s = stats(&c, NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(), now).unwrap();
        assert_eq!(s.days.len(), 7);
        assert_eq!(s.days.last().unwrap(), &DayStat { date: "2026-11-29".into(), created: 0, done: 0 });
        assert_eq!(s.days[5].created, 2);
        assert!(!s.recorded_today);
        assert_eq!(s.streak, 4);
        assert_eq!(s.best_streak, 4);
        // 本周从 11-23 周一开始
        assert_eq!(s.week_created, 5);
        // 今天记一条：连续 5 天
        let id = insert(&c, "x", "x", &p, now).unwrap();
        complete(&c, id, now).unwrap();
        let s = stats(&c, NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(), now).unwrap();
        assert!(s.recorded_today);
        assert_eq!((s.streak, s.best_streak, s.week_done, s.total_created), (5, 5, 1, 8));
        assert_eq!(counts(&c, now).unwrap().done_today, 1);
    }

    #[test]
    fn stats_on_time_rate() {
        let c = mem();
        let t0 = parse_dt("2026-11-25 09:00").unwrap();
        let p = plan(&parse("周五前报价", t0), t0); // 截止 11-27 18:00
        let a = insert(&c, "a", "a", &p, t0).unwrap();
        let b = insert(&c, "b", "b", &p, t0).unwrap();
        complete(&c, a, parse_dt("2026-11-27 10:00").unwrap()).unwrap();
        complete(&c, b, parse_dt("2026-11-28 10:00").unwrap()).unwrap();
        let s = stats(&c, NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(), parse_dt("2026-11-29 10:00").unwrap()).unwrap();
        assert_eq!(s.on_time_rate, Some(0.5));
    }
}
