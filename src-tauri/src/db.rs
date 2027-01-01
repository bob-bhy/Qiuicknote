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
    /// 重复规则（见 repeat.rs），空字符串是不重复
    pub repeat: String,
    /// 子任务做完几个、一共几个；附件几个
    pub sub_done: i64,
    pub sub_total: i64,
    pub attach_count: i64,
    /// 优先级 high / mid / low（只给没做完的标），理由，来源 user / ai / rule
    pub prio: String,
    pub prio_why: String,
    pub prio_src: String,
    /// 0.23.0：在等谁回复（客户、其他部门、采购……），空的是没在等
    pub wait_on: String,
    /// 从什么时候开始等的
    pub wait_since: Option<String>,
    /// 跟进记录有几条
    pub follow_count: i64,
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
    // 0.9.0：子任务、附件
    conn.execute_batch(crate::detail::SCHEMA)?;
    // 0.23.0：跟进记录
    conn.execute_batch(crate::follow::SCHEMA)?;
    // 0.27.0：日历上自己加的事件、节日
    conn.execute_batch(crate::events::SCHEMA)?;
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
    if version < 5 {
        // 0.8.0：重复待办。spawned_id 是完成后排出来的下一次（撤销完成时删掉它）
        if conn.prepare("SELECT repeat_rule FROM items LIMIT 0").is_err() {
            conn.execute_batch(
                "ALTER TABLE items ADD COLUMN repeat_rule TEXT NOT NULL DEFAULT '';
                 ALTER TABLE items ADD COLUMN spawned_id INTEGER;",
            )?;
        }
        conn.execute_batch("PRAGMA user_version = 5;")?;
    }
    if version < 6 {
        // 0.18.0：用户自己设的优先级（high / mid / low，空的是让 AI / 规则判断）
        if conn.prepare("SELECT prio FROM items LIMIT 0").is_err() {
            conn.execute_batch("ALTER TABLE items ADD COLUMN prio TEXT NOT NULL DEFAULT '';")?;
        }
        conn.execute_batch("PRAGMA user_version = 6;")?;
    }
    if version < 7 {
        // 0.22.0：周计划里自动同步进来的行（1 = 同步建的，2 = 自己写的、同步时对上了某条待办）
        if conn.prepare("SELECT auto FROM plan_lines LIMIT 0").is_err() {
            conn.execute_batch("ALTER TABLE plan_lines ADD COLUMN auto INTEGER NOT NULL DEFAULT 0;")?;
        }
        conn.execute_batch("PRAGMA user_version = 7;")?;
    }
    if version < 8 {
        // 0.23.0：等回复（在等谁、从什么时候开始等）
        if conn.prepare("SELECT wait_on FROM items LIMIT 0").is_err() {
            conn.execute_batch(
                "ALTER TABLE items ADD COLUMN wait_on TEXT NOT NULL DEFAULT '';
                 ALTER TABLE items ADD COLUMN wait_since TEXT;",
            )?;
        }
        conn.execute_batch("PRAGMA user_version = 8;")?;
    }
    if version < 9 {
        // 0.25.0：0.23.0 以前记的待办，标题里还带着「本周五中午提醒我」这类话，清理一次。
        // 自己改过标题的、已经做完的不动；周计划里同步过来的行会跟着标题一起变。
        let now = chrono::Local::now().naive_local();
        let rows: Vec<(i64, String, String)> = conn
            .prepare("SELECT id, title, kind FROM items WHERE done = 0 AND title_edited = 0")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, title, kind) in rows {
            let t = if kind == "none" { crate::timeparse::strip_filler(&title) } else { crate::timeparse::clean_title(&title, now) };
            let t: String = t.chars().take(60).collect();
            if !t.is_empty() && t != title {
                conn.execute("UPDATE items SET title = ?2 WHERE id = ?1", rusqlite::params![id, t])?;
            }
        }
        conn.execute_batch("PRAGMA user_version = 9;")?;
    }
    if version < 10 {
        // 0.26.0：「等回复」并进「已跟进」。在等采购、财务、其他部门的标记改成「等内部」；日期、跟进记录都不动
        crate::follow::migrate_marks(conn)?;
        conn.execute_batch("PRAGMA user_version = 10;")?;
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
        repeat: r.get("repeat_rule")?,
        sub_done: 0,
        sub_total: 0,
        attach_count: 0,
        prio: String::new(),
        prio_why: String::new(),
        prio_src: String::new(),
        wait_on: r.get("wait_on")?,
        wait_since: r.get("wait_since")?,
        follow_count: 0,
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

pub fn set_category(conn: &Connection, id: i64, category: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET category = ?2 WHERE id = ?1", params![id, category])?;
    Ok(())
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<Item>> {
    let mut v: Vec<Item> = conn.query_row("SELECT * FROM items WHERE id = ?1", [id], from_row).optional()?.into_iter().collect();
    fill_counts(conn, &mut v)?;
    Ok(v.pop())
}

/// 补上子任务、附件的个数（列表上显示「2/5」「附件 3」）
fn fill_counts(conn: &Connection, items: &mut [Item]) -> rusqlite::Result<()> {
    let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
    let m = crate::detail::counts_for(conn, &ids)?;
    for it in items.iter_mut() {
        if let Some(&(d, t, a)) = m.get(&it.id) {
            (it.sub_done, it.sub_total, it.attach_count) = (d, t, a);
        }
    }
    let f = crate::follow::counts_for(conn, &ids)?;
    for it in items.iter_mut() {
        it.follow_count = f.get(&it.id).copied().unwrap_or(0);
    }
    // 没做完的标上优先级
    if items.iter().any(|i| !i.done) {
        let p = crate::advise::prio_map(conn, crate::now_local())?;
        for it in items.iter_mut().filter(|i| !i.done) {
            if let Some(x) = p.get(&it.id) {
                (it.prio, it.prio_why, it.prio_src) = (x.level.clone(), x.why.clone(), x.src.clone());
            }
        }
    }
    Ok(())
}

fn query(conn: &Connection, sql: &str, args: Vec<String>) -> rusqlite::Result<Vec<Item>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(params_from_iter(args), from_row)?;
    let mut v: Vec<Item> = rows.collect::<rusqlite::Result<_>>()?;
    fill_counts(conn, &mut v)?;
    Ok(v)
}

/// 改备注
pub fn set_note(conn: &Connection, id: i64, note: &str) -> rusqlite::Result<()> {
    let note: String = note.trim_end().chars().take(5000).collect();
    conn.execute("UPDATE items SET note = ?2 WHERE id = ?1", params![id, note])?;
    Ok(())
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

/// 桌面小窗的列表：今天要做的（同「今天」）、在小窗里记的（extra，没做完的不管哪天、有没有时间都显示），
/// 再加上今天做完的（打了勾的还留在小窗里，可以取消）。没做完的在前，做完的在后。
pub fn widget_list(conn: &Connection, extra: &[i64], now: NaiveDateTime) -> rusqlite::Result<Vec<Item>> {
    let day0 = now.date().and_hms_opt(0, 0, 0).unwrap();
    let tomorrow = fmt_dt(day0 + Duration::days(1));
    let ids = extra.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT * FROM items WHERE (done = 0 AND (pinned = 1 OR (kind != 'none' AND due_at < ?1) OR id IN ({ids})))
            OR (done = 1 AND done_at >= ?2)
         ORDER BY done ASC,
           CASE WHEN done = 0 THEN pinned ELSE 0 END DESC,
           CASE WHEN done = 0 THEN COALESCE(due_at, '9999') END ASC,
           CASE WHEN done = 0 THEN -id END ASC,
           done_at DESC
         LIMIT 300"
    );
    query(conn, &sql, vec![tomorrow, fmt_dt(day0)])
}

/// 主窗口的列表。view: today / upcoming / later / all / done / search
/// - today：今天到期的、已过期的，加上置顶的
/// - upcoming（未来）：明天及以后的待办按时间排，最后是还没定时间的（待安排）
/// - later（待安排）：没有时间的待办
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
        "next7" => {
            // 未来 7 天：已过期的 + 今天起 7 天内（今天到第 7 天的 24 点前）
            where_.push("done = 0 AND kind != 'none' AND due_at < ?".into());
            args.push(fmt_dt(day0 + Duration::days(7)));
            order = "due_at ASC, pinned DESC";
        }
        "upcoming" => {
            // 0.26.0：未来 = 明天及以后的 + 待安排（没定时间的排在最后）。今天的、过期的在「今天」
            where_.push("done = 0 AND (kind = 'none' OR due_at IS NULL OR due_at >= ?)".into());
            args.push(tomorrow);
            order = "CASE WHEN kind = 'none' OR due_at IS NULL THEN 1 ELSE 0 END, due_at ASC, pinned DESC, created_at DESC";
        }
        "week" => {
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
    /// 未来 7 天（含今天和已过期的）
    pub next7: i64,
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
        today: one("SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at < ?", vec![tomorrow.clone()])?,
        overdue: overdue_count(conn, now)?,
        // 未来：明天及以后有时间的（左栏的数字再加上待安排的）
        upcoming: one("SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at >= ?", vec![tomorrow.clone()])?,
        next7: one("SELECT COUNT(*) FROM items WHERE done = 0 AND kind != 'none' AND due_at < ?", vec![fmt_dt(day0 + Duration::days(7))])?,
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
        "UPDATE items SET title = CASE WHEN title_edited = 1 THEN title ELSE ?2 END, note = CASE WHEN TRIM(note) = '' THEN ?3 ELSE note END, category = ?4,
             kind = CASE WHEN last_fired_at IS NULL AND postponed = 0 THEN ?5 ELSE kind END,
             due_at = CASE WHEN last_fired_at IS NULL AND postponed = 0 THEN ?6 ELSE due_at END,
             next_remind_at = CASE WHEN last_fired_at IS NULL AND postponed = 0 AND done = 0 THEN ?7 ELSE next_remind_at END,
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
        conn.execute("DELETE FROM corrections WHERE id NOT IN (SELECT id FROM corrections ORDER BY id DESC LIMIT 50)", [])?;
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

/// 完成。重复的待办同时按规则排出下一次（新的一条），返回新的那条的 id。
pub fn complete(conn: &Connection, id: i64, now: NaiveDateTime) -> rusqlite::Result<Option<i64>> {
    let Some(it) = get(conn, id)? else { return Ok(None) };
    if it.done {
        return Ok(None);
    }
    conn.execute(
        "UPDATE items SET done = 1, done_at = ?2, alerting = 0, next_remind_at = NULL, needs_review = 0 WHERE id = ?1",
        params![id, fmt_dt(now)],
    )?;
    let rule = crate::repeat::Rule::parse(&it.repeat);
    let due = it.due_at.as_deref().and_then(crate::timeparse::parse_dt);
    let (Some(rule), Some(due)) = (rule, due) else { return Ok(None) };
    if it.kind == Kind::None {
        return Ok(None);
    }
    let next = rule.next_time(due, now);
    let plan = crate::timeparse::plan_for(it.kind, Some(next), now);
    conn.execute(
        "INSERT INTO items (raw, title, note, category, kind, due_at, next_remind_at, ai_status, title_edited, repeat_rule, created_at)
         SELECT raw, title, note, category, kind, ?2, ?3, CASE WHEN ai_status = 'user' THEN 'user' ELSE 'done' END, title_edited, repeat_rule, ?4
         FROM items WHERE id = ?1",
        params![id, opt(plan.due_at), opt(plan.next_remind_at), fmt_dt(now)],
    )?;
    let new_id = conn.last_insert_rowid();
    crate::detail::copy_subtasks(conn, id, new_id, now)?;
    conn.execute("UPDATE items SET spawned_id = ?2 WHERE id = ?1", params![id, new_id])?;
    Ok(Some(new_id))
}

/// 恢复成没完成。重复待办完成时排出来的下一次还没做的话一起删掉，免得出现两条。
pub fn reopen(conn: &Connection, id: i64, next: Option<NaiveDateTime>) -> rusqlite::Result<()> {
    let spawned: Option<i64> = conn
        .query_row("SELECT spawned_id FROM items WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .flatten();
    if let Some(s) = spawned {
        if conn.execute("DELETE FROM items WHERE id = ?1 AND done = 0", [s])? > 0 {
            conn.execute("DELETE FROM subtasks WHERE item_id = ?1", [s])?;
        }
    }
    conn.execute(
        "UPDATE items SET done = 0, done_at = NULL, next_remind_at = ?2, last_fired_at = NULL, spawned_id = NULL WHERE id = ?1",
        params![id, opt(next)],
    )?;
    Ok(())
}

/// 设置或取消重复（rule 空字符串是不重复；不认识的规则也当不重复）
pub fn set_repeat(conn: &Connection, id: i64, rule: &str) -> rusqlite::Result<()> {
    let r = crate::repeat::Rule::parse(rule).map(|r| r.as_string()).unwrap_or_default();
    conn.execute("UPDATE items SET repeat_rule = ?2 WHERE id = ?1", params![id, r])?;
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
    conn.execute("DELETE FROM subtasks WHERE item_id = ?1", [id])?;
    conn.execute("DELETE FROM follow_logs WHERE item_id = ?1", [id])?;
    Ok(())
}

/// 用户自己动过时间（稍后提醒、推到明天、已跟进、接受建议……）：还在等 AI 整理的就不再整理，免得把时间改回去
pub fn keep_user_time(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE items SET ai_status = 'user' WHERE id = ?1 AND ai_status IN ('pending', 'failed', 'nokey')", [id])?;
    Ok(())
}

pub fn snooze(conn: &Connection, id: i64, next: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE items SET alerting = 0, next_remind_at = ?2 WHERE id = ?1",
        params![id, fmt_dt(next)],
    )?;
    keep_user_time(conn, id)
}

/// 稍后再提醒到 when。when 在今天以后的：到点提醒的待办日期也改过去（今天的列表里就不显示了），
/// 截止的只是那时再提醒（截止时间比 when 还早的，截止时间也往后挪）。
pub fn snooze_until(conn: &Connection, id: i64, when: NaiveDateTime, now: NaiveDateTime) -> rusqlite::Result<()> {
    let Some(it) = get(conn, id)? else { return Ok(()) };
    if when.date() <= now.date() || it.kind == Kind::None {
        return snooze(conn, id, when);
    }
    let due = it.due_at.as_deref().and_then(crate::timeparse::parse_dt);
    let new_due = match (it.kind, due) {
        (Kind::Remind, _) => Some(when),
        (Kind::Deadline, Some(d)) if d < when => Some(when),
        (_, d) => d,
    };
    let pushed = matches!((due, new_due), (Some(o), Some(n)) if o.date() <= now.date() && n.date() > o.date());
    conn.execute(
        "UPDATE items SET alerting = 0, due_at = ?2, next_remind_at = ?3, needs_review = 0, postponed = postponed + ?4 WHERE id = ?1",
        params![id, opt(new_due), fmt_dt(when), pushed as i64],
    )?;
    keep_user_time(conn, id)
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
    keep_user_time(conn, id)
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
    fn cleans_time_words_from_old_titles() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let raw = "FR-NICO-261202-FT 本周五中午提醒我";
        let p = plan(&parse(raw, t0), t0);
        let a = insert(&c, raw, raw, &p, t0).unwrap();
        let b = insert(&c, raw, raw, &p, t0).unwrap();
        c.execute("UPDATE items SET title_edited = 1 WHERE id = ?1", [b]).unwrap();
        c.execute_batch("PRAGMA user_version = 8;").unwrap();
        init(&c).unwrap();
        assert_eq!(get(&c, a).unwrap().unwrap().title, "FR-NICO-261202-FT");
        assert_eq!(get(&c, b).unwrap().unwrap().title, raw); // 自己改过的不动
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
    fn widget_list_shows_added_and_done_today() {
        let c = mem();
        let t0 = parse_dt("2026-11-30 10:00").unwrap();
        let add = |raw: &str| {
            let p = plan(&parse(raw, t0), t0);
            insert(&c, raw, raw, &p, t0).unwrap()
        };
        let today = add("今天下午3点 GB-LC 报价");
        let none = add("墨西哥运费");
        c.execute("UPDATE items SET kind = 'none', due_at = NULL, next_remind_at = NULL WHERE id = ?1", [none]).unwrap();
        let later = add("下周三 IL-SLA 跟进");
        let done = add("今天下午4点 对账");
        complete(&c, done, t0).unwrap();
        let ids = |v: Vec<Item>| v.iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(widget_list(&c, &[], t0).unwrap()), vec![today, done]);
        // 小窗里记的：没写时间的、以后的也显示；没做完的在前，做完的在后
        let v = widget_list(&c, &[none, later], t0).unwrap();
        assert_eq!(ids(v), vec![today, later, none, done]);
        // 明天：昨天做完的就不显示了
        let t1 = parse_dt("2026-12-01 09:00").unwrap();
        assert_eq!(ids(widget_list(&c, &[none], t1).unwrap()), vec![today, none]);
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
        // 未来：明天及以后的，不限 7 天，按时间排；没定时间的（待安排）排在最后
        assert_eq!(up.iter().map(|i| i.raw.as_str()).collect::<Vec<_>>(), ["AE-HPC 下周三提醒我跟进一下", "1月5号续约", "提醒我 L-SLA-261126-FT 得发货了"]);
        let later = list(&c, "later", None, None, t0).unwrap();
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].raw, "提醒我 L-SLA-261126-FT 得发货了");
        let n = counts(&c, t0).unwrap();
        assert_eq!((n.today, n.overdue, n.upcoming, n.later), (1, 0, 2, 1));
        // 未来 7 天：11-29 起 7 天内（下周三 12-02 在内，1 月 5 号不在）
        let n7 = list(&c, "next7", None, None, t0).unwrap();
        assert_eq!(n7.iter().map(|i| i.raw.as_str()).collect::<Vec<_>>(), ["今天晚上8点发货", "AE-HPC 下周三提醒我跟进一下"]);
        assert_eq!(n.next7, 2);
    }

    #[test]
    fn ai_keeps_time_and_note_the_user_set() {
        let c = mem();
        let t = parse_dt("2026-11-30 10:00").unwrap();
        let p = plan(&parse("今天下午3点 GB-LC 报价", t), t);
        let ai = plan(&parse("今天下午3点 GB-LC 报价", t), t);
        // 还没整理就推到了明天：AI 不再改时间
        let a = insert(&c, "今天下午3点 GB-LC 报价", "GB-LC 报价", &p, t).unwrap();
        postpone_to_tomorrow(&c, a, t).unwrap();
        apply_ai(&c, a, "给 GB-LC 报价", "", "", &ai, false).unwrap();
        assert_eq!(get(&c, a).unwrap().unwrap().due_at.as_deref(), Some("2026-12-01 15:00:00"));
        // 已跟进到下周也一样
        let b = insert(&c, "今天下午3点 GB-LC 报价", "GB-LC 报价", &p, t).unwrap();
        crate::follow::follow_up(&c, b, parse_dt("2026-12-07 09:00").unwrap(), "", "", t).unwrap();
        apply_ai(&c, b, "给 GB-LC 报价", "", "", &ai, false).unwrap();
        assert_eq!(get(&c, b).unwrap().unwrap().due_at.as_deref(), Some("2026-12-07 09:00:00"));
        // 先写了备注：AI 整理标题，但不冲掉备注
        let d = insert(&c, "今天下午3点 GB-LC 报价", "GB-LC 报价", &p, t).unwrap();
        c.execute("UPDATE items SET note = '联系人 Kevin' WHERE id = ?1", [d]).unwrap();
        apply_ai(&c, d, "给 GB-LC 报价", "AI 写的", "", &ai, false).unwrap();
        let it = get(&c, d).unwrap().unwrap();
        assert_eq!((it.title.as_str(), it.note.as_str()), ("给 GB-LC 报价", "联系人 Kevin"));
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
    fn repeating_item_makes_next_one() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = parse("每月 5 号对账", t0);
        let pl = plan(&p, t0);
        let id = insert(&c, "每月 5 号对账", "对账", &pl, t0).unwrap();
        set_repeat(&c, id, p.repeat.as_deref().unwrap()).unwrap();
        assert_eq!(get(&c, id).unwrap().unwrap().repeat, "monthly:5");
        let t1 = parse_dt("2026-12-05 10:00").unwrap();
        let next = complete(&c, id, t1).unwrap().unwrap();
        let n = get(&c, next).unwrap().unwrap();
        assert_eq!(n.title, "对账");
        assert_eq!(n.due_at.as_deref(), Some("2027-01-05 09:00:00"));
        assert_eq!(n.repeat, "monthly:5");
        assert!(!n.done);
        assert!(get(&c, id).unwrap().unwrap().done);
        // 撤销完成：下一次那条删掉，不会有两条
        reopen(&c, id, None).unwrap();
        assert!(get(&c, next).unwrap().is_none());
        assert_eq!(list(&c, "all", None, None, t1).unwrap().len(), 1);
        // 取消重复后完成，不再排下一次
        set_repeat(&c, id, "").unwrap();
        assert_eq!(complete(&c, id, t1).unwrap(), None);
    }

    #[test]
    fn snooze_until_later_day_moves_reminders() {
        let c = mem();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let p = plan(&parse("今天下午五点发货", t0), t0);
        let id = insert(&c, "今天下午五点发货", "发货", &p, t0).unwrap();
        // 今天晚些时候：只是那时再提醒，日期不动
        snooze_until(&c, id, parse_dt("2026-11-29 18:00").unwrap(), t0).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!((it.due_at.as_deref(), it.next_remind_at.as_deref()), (Some("2026-11-29 17:00:00"), Some("2026-11-29 18:00:00")));
        // 下周一：日期也改过去，从今天的列表里拿掉
        snooze_until(&c, id, parse_dt("2026-11-30 09:00").unwrap(), t0).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!(it.due_at.as_deref(), Some("2026-11-30 09:00:00"));
        assert!(list(&c, "today", None, None, t0).unwrap().is_empty());
        // 截止在后面的：截止时间不动，只是那时再提醒
        let p = plan(&parse("周五前报价", t0), t0);
        let id = insert(&c, "周五前报价", "报价", &p, t0).unwrap();
        snooze_until(&c, id, parse_dt("2026-12-01 14:00").unwrap(), t0).unwrap();
        let it = get(&c, id).unwrap().unwrap();
        assert_eq!((it.due_at.as_deref(), it.next_remind_at.as_deref()), (Some("2026-12-04 18:00:00"), Some("2026-12-01 14:00:00")));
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
