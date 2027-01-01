//! 周计划：每周一张表（照 Excel「本周工作台」），几个栏目，每栏若干行，做完划掉。
//! 周一用这周一的日期（YYYY-MM-DD）表示是哪一周。

use crate::db;
use crate::timeparse::{fmt_dt, parse_dt, plan_for, quiet, Kind};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS plan_lines (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    week TEXT NOT NULL,
    section TEXT NOT NULL,
    text TEXT NOT NULL,
    pos REAL NOT NULL,
    done INTEGER NOT NULL DEFAULT 0,
    done_at TEXT,
    carried_from INTEGER,
    carry_count INTEGER NOT NULL DEFAULT 0,
    item_id INTEGER,
    deleted INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_plan_week ON plan_lines(week, deleted);
CREATE TABLE IF NOT EXISTS plan_weeks (
    week TEXT PRIMARY KEY,
    carried INTEGER NOT NULL DEFAULT 0,
    start_prompt TEXT,
    end_prompt TEXT
);
";

const MAX_LEN: usize = 200;

pub fn monday(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

pub fn week_key(d: NaiveDate) -> String {
    monday(d).format("%Y-%m-%d").to_string()
}

/// 把任意日期字符串规范成那一周的周一
pub fn parse_week(s: &str) -> Option<String> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok().map(week_key)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Line {
    pub id: i64,
    pub section: String,
    pub text: String,
    pub done: bool,
    pub done_at: Option<String>,
    /// 从上一周没做完带过来的；carry_count 是已经带了几周
    pub carried: bool,
    pub carry_count: i64,
    /// 这一行设的提醒（对应一条待办）
    pub item_id: Option<i64>,
    pub remind_at: Option<String>,
    /// 没做完、已经带到下一周了（翻看往周时用）
    pub moved: bool,
    /// 从「待发货」这类分类的待办自动同步进来的（1），或自己写的、同步时对上了某条待办（2）
    pub auto: i64,
}

#[derive(Debug, Serialize)]
pub struct Week {
    pub week: String,
    pub current: bool,
    pub sections: Vec<String>,
    pub lines: Vec<Line>,
    /// 这周有几行是从上周带过来的
    pub carried: i64,
}

fn clean(text: &str) -> String {
    text.trim().chars().take(MAX_LEN).collect()
}

fn lines_of(conn: &Connection, week: &str) -> rusqlite::Result<Vec<Line>> {
    let mut st = conn.prepare(
        "SELECT l.id, l.section, l.text, l.done, l.done_at, l.carried_from, l.carry_count, l.item_id,
                CASE WHEN i.done = 0 AND i.kind != 'none' THEN i.due_at END AS remind_at,
                EXISTS (SELECT 1 FROM plan_lines c WHERE c.carried_from = l.id AND c.deleted = 0) AS moved,
                l.auto
         FROM plan_lines l LEFT JOIN items i ON i.id = l.item_id
         WHERE l.week = ?1 AND l.deleted = 0 ORDER BY l.pos, l.id",
    )?;
    let rows = st.query_map([week], |r| {
        Ok(Line {
            id: r.get(0)?,
            section: r.get(1)?,
            text: r.get(2)?,
            done: r.get::<_, i64>(3)? != 0,
            done_at: r.get(4)?,
            carried: r.get::<_, Option<i64>>(5)?.is_some(),
            carry_count: r.get(6)?,
            item_id: r.get(7)?,
            remind_at: r.get(8)?,
            moved: r.get::<_, i64>(9)? != 0,
            auto: r.get(10)?,
        })
    })?;
    rows.collect()
}

/// 某一周的计划。栏目用设置里的那一套，再加上这一周里还有内容、但已经从设置里删掉的旧栏目。
pub fn week(conn: &Connection, week: &str, sections: &[String], now: NaiveDateTime) -> rusqlite::Result<Week> {
    let lines = lines_of(conn, week)?;
    let mut secs: Vec<String> = sections.to_vec();
    for l in &lines {
        if !secs.contains(&l.section) {
            secs.push(l.section.clone());
        }
    }
    let carried = lines.iter().filter(|l| l.carried).count() as i64;
    Ok(Week { week: week.to_string(), current: week == week_key(now.date()), sections: secs, lines, carried })
}

#[derive(Debug, Serialize, PartialEq)]
pub struct WeekSum {
    pub week: String,
    pub done: i64,
    pub total: i64,
    /// 这一周每一栏的前几行，列表里给个大概
    pub preview: Vec<String>,
}

/// 有内容的每一周（新的在前），最多 260 周（5 年）
pub fn history(conn: &Connection) -> rusqlite::Result<Vec<WeekSum>> {
    let mut st = conn.prepare(
        "SELECT week, COALESCE(SUM(done), 0), COUNT(*) FROM plan_lines WHERE deleted = 0
         GROUP BY week ORDER BY week DESC LIMIT 260",
    )?;
    let mut list: Vec<WeekSum> = st
        .query_map([], |r| Ok(WeekSum { week: r.get(0)?, done: r.get(1)?, total: r.get(2)?, preview: vec![] }))?
        .collect::<rusqlite::Result<_>>()?;
    let mut pv = conn.prepare("SELECT text FROM plan_lines WHERE week = ?1 AND deleted = 0 ORDER BY pos, id LIMIT 3")?;
    for w in &mut list {
        w.preview = pv.query_map([&w.week], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    }
    Ok(list)
}

pub fn counts(conn: &Connection, week: &str) -> rusqlite::Result<(i64, i64)> {
    conn.query_row(
        "SELECT COALESCE(SUM(done), 0), COUNT(*) FROM plan_lines WHERE week = ?1 AND deleted = 0",
        [week],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

fn next_pos(conn: &Connection, week: &str, section: &str) -> rusqlite::Result<f64> {
    conn.query_row(
        "SELECT COALESCE(MAX(pos), 0) + 1 FROM plan_lines WHERE week = ?1 AND section = ?2",
        params![week, section],
        |r| r.get(0),
    )
}

fn week_row(conn: &Connection, week: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT OR IGNORE INTO plan_weeks (week) VALUES (?1)", [week])?;
    Ok(())
}

/// 新的一周：把最近一周没做完的行带过来（每周只带一次）。返回带过来几行。
pub fn ensure_carry(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<i64> {
    let cur = week_key(now.date());
    let carried: Option<i64> =
        conn.query_row("SELECT carried FROM plan_weeks WHERE week = ?1", [&cur], |r| r.get(0)).optional()?;
    if carried == Some(1) {
        return Ok(0);
    }
    week_row(conn, &cur)?;
    let prev: Option<String> = conn.query_row(
        "SELECT MAX(week) FROM plan_lines WHERE week < ?1 AND deleted = 0",
        [&cur],
        |r| r.get(0),
    )?;
    let mut n = 0;
    if let Some(prev) = prev {
        let mut st = conn.prepare(
            "SELECT id, section, text, carry_count, item_id, auto FROM plan_lines
             WHERE week = ?1 AND deleted = 0 AND done = 0 ORDER BY pos, id",
        )?;
        let old: Vec<(i64, String, String, i64, Option<i64>, i64)> = st
            .query_map([&prev], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, section, text, count, item_id, auto) in old {
            // 这周已经提前写了同样的一行就不重复带
            let exists: i64 = conn.query_row(
                "SELECT COUNT(*) FROM plan_lines WHERE week = ?1 AND section = ?2 AND text = ?3 AND deleted = 0",
                params![cur, section, text],
                |r| r.get(0),
            )?;
            if exists > 0 {
                continue;
            }
            let pos = next_pos(conn, &cur, &section)?;
            conn.execute(
                "INSERT INTO plan_lines (week, section, text, pos, carried_from, carry_count, item_id, auto, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![cur, section, text, pos, id, count + 1, item_id, auto, fmt_dt(now)],
            )?;
            // 提醒跟着最新的那一行走
            conn.execute("UPDATE plan_lines SET item_id = NULL WHERE id = ?1", [id])?;
            n += 1;
        }
    }
    conn.execute("UPDATE plan_weeks SET carried = 1 WHERE week = ?1", [&cur])?;
    Ok(n)
}

/// 加几行。after 给了就插在那一行后面，否则加在栏目最后。返回新行的 id。
pub fn add(
    conn: &Connection,
    week: &str,
    section: &str,
    texts: &[String],
    after: Option<i64>,
    now: NaiveDateTime,
) -> rusqlite::Result<Vec<i64>> {
    let texts: Vec<String> = texts.iter().map(|t| clean(t)).filter(|t| !t.is_empty()).collect();
    if texts.is_empty() {
        return Ok(vec![]);
    }
    let after_pos: Option<f64> = match after {
        Some(id) => conn
            .query_row("SELECT pos FROM plan_lines WHERE id = ?1 AND week = ?2 AND section = ?3", params![id, week, section], |r| r.get(0))
            .optional()?,
        None => None,
    };
    let (start, step) = match after_pos {
        Some(a) => {
            let b: Option<f64> = conn.query_row(
                "SELECT MIN(pos) FROM plan_lines WHERE week = ?1 AND section = ?2 AND pos > ?3",
                params![week, section, a],
                |r| r.get(0),
            )?;
            let b = b.unwrap_or(a + texts.len() as f64 + 1.0);
            (a, (b - a) / (texts.len() as f64 + 1.0))
        }
        None => (next_pos(conn, week, section)? - 1.0, 1.0),
    };
    let mut ids = Vec::new();
    for (k, t) in texts.iter().enumerate() {
        conn.execute(
            "INSERT INTO plan_lines (week, section, text, pos, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![week, section, t, start + step * (k as f64 + 1.0), fmt_dt(now)],
        )?;
        ids.push(conn.last_insert_rowid());
    }
    Ok(ids)
}

fn item_of(conn: &Connection, id: i64) -> rusqlite::Result<Option<i64>> {
    Ok(conn.query_row("SELECT item_id FROM plan_lines WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten())
}

/// 改字。设了提醒的，提醒的标题跟着改。
/// 拖动调整顺序：放到 section 栏里 before 这一行的前面（None 放到这一栏最后）
pub fn move_line(conn: &Connection, id: i64, section: &str, before: Option<i64>) -> rusqlite::Result<()> {
    let week: String = conn.query_row("SELECT week FROM plan_lines WHERE id = ?1", [id], |r| r.get(0))?;
    let bpos: Option<f64> = match before.filter(|b| *b != id) {
        Some(b) => conn
            .query_row("SELECT pos FROM plan_lines WHERE id = ?1 AND week = ?2 AND section = ?3", params![b, week, section], |r| r.get(0))
            .optional()?,
        None => None,
    };
    let pos = match bpos {
        Some(bp) => {
            let prev: Option<f64> = conn.query_row(
                "SELECT MAX(pos) FROM plan_lines WHERE week = ?1 AND section = ?2 AND pos < ?3 AND id != ?4",
                params![week, section, bp, id],
                |r| r.get(0),
            )?;
            (prev.unwrap_or(bp - 1.0) + bp) / 2.0
        }
        None => next_pos(conn, &week, section)?,
    };
    conn.execute("UPDATE plan_lines SET section = ?2, pos = ?3 WHERE id = ?1", params![id, section, pos])?;
    Ok(())
}

pub fn edit(conn: &Connection, id: i64, text: &str) -> rusqlite::Result<()> {
    let t = clean(text);
    conn.execute("UPDATE plan_lines SET text = ?2 WHERE id = ?1", params![id, t])?;
    if let Some(item) = item_of(conn, id)? {
        conn.execute("UPDATE items SET title = ?2, title_edited = 1 WHERE id = ?1", params![item, t])?;
    }
    Ok(())
}

/// 打勾 / 取消打勾。打勾时：带到后面几周的同一行也一起勾掉，设的提醒也算完成。
pub fn set_done(conn: &Connection, id: i64, done: bool, now: NaiveDateTime) -> rusqlite::Result<()> {
    let t = fmt_dt(now);
    if done {
        conn.execute(
            "WITH RECURSIVE d(id) AS (SELECT ?1 UNION ALL SELECT p.id FROM plan_lines p JOIN d ON p.carried_from = d.id)
             UPDATE plan_lines SET done = 1, done_at = ?2 WHERE id IN (SELECT id FROM d) AND done = 0",
            params![id, t],
        )?;
        let mut st = conn.prepare(
            "WITH RECURSIVE d(id) AS (SELECT ?1 UNION ALL SELECT p.id FROM plan_lines p JOIN d ON p.carried_from = d.id)
             SELECT item_id FROM plan_lines WHERE id IN (SELECT id FROM d) AND item_id IS NOT NULL",
        )?;
        let items: Vec<i64> = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        for item in items {
            if db::get(conn, item)?.map(|i| !i.done).unwrap_or(false) {
                db::complete(conn, item, now)?;
            }
        }
    } else {
        conn.execute("UPDATE plan_lines SET done = 0, done_at = NULL WHERE id = ?1", [id])?;
        if let Some(item) = item_of(conn, id)? {
            if let Some(it) = db::get(conn, item)? {
                if it.done {
                    let p = plan_for(it.kind, it.due_at.as_deref().and_then(parse_dt), now);
                    db::reopen(conn, item, p.next_remind_at.map(|n| n.max(now)))?;
                }
            }
        }
    }
    Ok(())
}

fn auto_of(conn: &Connection, id: i64) -> rusqlite::Result<i64> {
    Ok(conn.query_row("SELECT auto FROM plan_lines WHERE id = ?1", [id], |r| r.get(0)).optional()?.unwrap_or(0))
}

/// 删除（可以撤销）。设的提醒还没完成的一起删掉。
/// 同步进来的行只从计划里拿掉，待办本身不动（还记着是哪条，这周不会再同步进来）。
pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    if auto_of(conn, id)? == 0 {
        clear_remind(conn, id)?;
    }
    conn.execute("UPDATE plan_lines SET deleted = 1 WHERE id = ?1", [id])?;
    Ok(())
}

pub fn restore(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE plan_lines SET deleted = 0 WHERE id = ?1", [id])?;
    Ok(())
}

/// 给这一行设提醒：建一条待办（标题就是这一行的字），到点和别的待办一样弹出来。
pub fn set_remind(conn: &Connection, id: i64, due: NaiveDateTime, now: NaiveDateTime) -> rusqlite::Result<i64> {
    let (text, item): (String, Option<i64>) =
        conn.query_row("SELECT text, item_id FROM plan_lines WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let p = plan_for(Kind::Remind, Some(due), now);
    let existing = match item {
        Some(i) => db::get(conn, i)?.filter(|it| !it.done),
        None => None,
    };
    let item_id = match existing {
        Some(it) => {
            db::user_update(conn, it.id, &text, &it.category, &p, now)?;
            it.id
        }
        None => {
            let new_id = db::insert(conn, &text, &text, &p, now)?;
            // 不用再交给 AI 整理
            db::user_update(conn, new_id, &text, "", &p, now)?;
            new_id
        }
    };
    conn.execute("UPDATE plan_lines SET item_id = ?2 WHERE id = ?1", params![id, item_id])?;
    Ok(item_id)
}

/// 取消这一行的提醒：还没完成的那条待办删掉。（同步进来的行是用户自己的待办，不删）
pub fn clear_remind(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    if auto_of(conn, id)? != 0 {
        return Ok(());
    }
    if let Some(item) = item_of(conn, id)? {
        if db::get(conn, item)?.map(|i| !i.done).unwrap_or(false) {
            db::delete(conn, item)?;
        }
    }
    conn.execute("UPDATE plan_lines SET item_id = NULL WHERE id = ?1", [id])?;
    Ok(())
}

// ---------- 待办那边变了，计划这边跟着变 ----------

pub fn on_item_done(conn: &Connection, item: i64, now: NaiveDateTime) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE plan_lines SET done = 1, done_at = ?2 WHERE item_id = ?1 AND done = 0",
        params![item, fmt_dt(now)],
    )?;
    Ok(())
}

pub fn on_item_reopen(conn: &Connection, item: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE plan_lines SET done = 0, done_at = NULL WHERE item_id = ?1", [item])?;
    Ok(())
}

pub fn on_item_deleted(conn: &Connection, item: i64) -> rusqlite::Result<()> {
    // 同步建的、还没做完的行跟着拿掉（撤销删除后下次同步会再加回来）
    conn.execute("DELETE FROM plan_lines WHERE item_id = ?1 AND auto = 1 AND done = 0", [item])?;
    conn.execute("UPDATE plan_lines SET item_id = NULL WHERE item_id = ?1", [item])?;
    Ok(())
}

// ---------- 分类里的待办自动同步进本周计划 ----------

fn norm(s: &str) -> String {
    s.replace("本周", "").replace("客户", "").chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// 分类对应哪一栏：去掉「本周」「客户」和空格后名字一样就算（「待付款」↔「待付款客户」、「待发货」↔「本周待发货」）
pub fn section_for(category: &str, sections: &[String]) -> Option<String> {
    let c = norm(category);
    if c.is_empty() {
        return None;
    }
    sections.iter().find(|s| norm(s) == c).cloned()
}

/// 把分类能对上某一栏的待办同步进本周计划：
/// 这周（周一到周日）有日期的、以前没做完拖到现在的、以前的日期但这周做完的。
/// 已经有一行对着这条待办就只同步字和完成状态；栏目里有一样字的行就对上它；否则加一行。
/// 同步建的行，待办不再符合（改了分类、挪到别的周）又还没做完的，拿掉。返回有没有变化。
/// categories：设置里的分类（同步的行被拖到了别的、不对应分类的栏目，就留在那里）
pub fn sync(conn: &Connection, sections: &[String], categories: &[String], now: NaiveDateTime) -> rusqlite::Result<bool> {
    let mon = monday(now.date());
    let week = week_key(mon);
    let start = format!("{} 00:00:00", mon.format("%Y-%m-%d"));
    let end = format!("{} 00:00:00", (mon + Duration::days(7)).format("%Y-%m-%d"));
    let mut st = conn.prepare(
        "SELECT id, title, category, done, done_at FROM items
         WHERE category != '' AND kind != 'none' AND due_at IS NOT NULL AND due_at < ?2
           AND (due_at >= ?1 OR done = 0 OR done_at >= ?1)
         ORDER BY due_at, id",
    )?;
    let items: Vec<(i64, String, String, bool, Option<String>)> = st
        .query_map(params![start, end], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = false;
    let mut want = std::collections::HashSet::new();
    for (item, title, cat, done, done_at) in items {
        let Some(sec) = section_for(&cat, sections) else { continue };
        want.insert(item);
        let line: Option<(i64, String, String, bool, bool, i64)> = conn
            .query_row(
                "SELECT id, section, text, done, deleted, auto FROM plan_lines WHERE week = ?1 AND item_id = ?2
                 ORDER BY deleted, id LIMIT 1",
                params![week, item],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0, r.get::<_, i64>(4)? != 0, r.get(5)?)),
            )
            .optional()?;
        let done_t = done_at.clone().unwrap_or_else(|| fmt_dt(now));
        match line {
            // 自己从计划里删掉的，这周不再加回来
            Some((_, _, _, _, true, _)) => {}
            Some((id, lsec, text, ldone, false, auto)) => {
                if auto == 1 && text != title {
                    conn.execute("UPDATE plan_lines SET text = ?2 WHERE id = ?1", params![id, clean(&title)])?;
                    changed = true;
                }
                let lsec_is_cat = categories.iter().any(|c| section_for(c, std::slice::from_ref(&lsec)).is_some());
                if auto == 1 && lsec != sec && lsec_is_cat {
                    let pos = next_pos(conn, &week, &sec)?;
                    conn.execute("UPDATE plan_lines SET section = ?2, pos = ?3 WHERE id = ?1", params![id, sec, pos])?;
                    changed = true;
                }
                if ldone != done {
                    if done {
                        conn.execute("UPDATE plan_lines SET done = 1, done_at = ?2 WHERE id = ?1", params![id, done_t])?;
                    } else {
                        conn.execute("UPDATE plan_lines SET done = 0, done_at = NULL WHERE id = ?1", [id])?;
                    }
                    changed = true;
                }
            }
            None => {
                let same: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM plan_lines WHERE week = ?1 AND section = ?2 AND text = ?3 AND item_id IS NULL AND deleted = 0
                         ORDER BY id LIMIT 1",
                        params![week, sec, clean(&title)],
                        |r| r.get(0),
                    )
                    .optional()?;
                match same {
                    Some(id) => {
                        conn.execute("UPDATE plan_lines SET item_id = ?2, auto = 2 WHERE id = ?1", params![id, item])?;
                        if done {
                            conn.execute("UPDATE plan_lines SET done = 1, done_at = ?2 WHERE id = ?1", params![id, done_t])?;
                        } else {
                            conn.execute("UPDATE plan_lines SET done = 0, done_at = NULL WHERE id = ?1", [id])?;
                        }
                    }
                    None => {
                        let pos = next_pos(conn, &week, &sec)?;
                        conn.execute(
                            "INSERT INTO plan_lines (week, section, text, pos, done, done_at, item_id, auto, created_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8)",
                            params![week, sec, clean(&title), pos, done as i64, if done { Some(done_t) } else { None }, item, fmt_dt(now)],
                        )?;
                    }
                }
                changed = true;
            }
        }
    }
    // 不再符合的：同步建的、没做完的拿掉；对上的自己写的行只是不再对着那条待办
    let mut st = conn.prepare("SELECT id, item_id, auto FROM plan_lines WHERE week = ?1 AND auto != 0 AND done = 0 AND deleted = 0")?;
    let lines: Vec<(i64, Option<i64>, i64)> = st.query_map([&week], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, item, auto) in lines {
        if item.map(|i| want.contains(&i)).unwrap_or(false) {
            continue;
        }
        if auto == 1 {
            conn.execute("DELETE FROM plan_lines WHERE id = ?1", [id])?;
        } else {
            conn.execute("UPDATE plan_lines SET item_id = NULL, auto = 0 WHERE id = ?1", [id])?;
        }
        changed = true;
    }
    Ok(changed)
}

// ---------- 栏目 ----------

pub fn rename_section(conn: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE plan_lines SET section = ?2 WHERE section = ?1", params![old, new])?;
    Ok(())
}

/// 删除栏目：这周和以后几周这一栏的行删掉；以前几周的留着，翻回去还能看到。
pub fn delete_section(conn: &Connection, name: &str, now: NaiveDateTime) -> rusqlite::Result<()> {
    let cur = week_key(now.date());
    let mut st = conn.prepare("SELECT id FROM plan_lines WHERE section = ?1 AND week >= ?2 AND deleted = 0")?;
    let ids: Vec<i64> = st.query_map(params![name, cur], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        delete(conn, id)?;
    }
    Ok(())
}

pub fn section_count(conn: &Connection, name: &str, now: NaiveDateTime) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM plan_lines WHERE section = ?1 AND week = ?2 AND deleted = 0",
        params![name, week_key(now.date())],
        |r| r.get(0),
    )
}

// ---------- 周一定计划、周五回顾的提醒 ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Prompt {
    /// start：周一定计划；end：周五回顾
    pub kind: String,
    pub week: String,
    pub done: i64,
    pub total: i64,
    pub carried: i64,
}

fn col(kind: &str) -> &'static str {
    if kind == "end" { "end_prompt" } else { "start_prompt" }
}

fn prompt_state(conn: &Connection, week: &str, kind: &str) -> rusqlite::Result<Option<String>> {
    week_row(conn, week)?;
    conn.query_row(&format!("SELECT {} FROM plan_weeks WHERE week = ?1", col(kind)), [week], |r| r.get(0))
}

fn set_prompt(conn: &Connection, week: &str, kind: &str, v: &str) -> rusqlite::Result<()> {
    week_row(conn, week)?;
    conn.execute(&format!("UPDATE plan_weeks SET {} = ?2 WHERE week = ?1", col(kind)), params![week, v])?;
    Ok(())
}

/// 到时间了该弹的提醒：标记成正在提醒，返回是否有新弹出的。
/// 周一 9:00 以后（这周还没打开过周计划）提醒定计划；周五 17:00 以后（这周有计划）提醒回顾。
/// 晚上 8 点到早上 9 点不打扰。
pub fn fire_prompts(conn: &Connection, now: NaiveDateTime, monday_on: bool, friday_on: bool) -> rusqlite::Result<bool> {
    if now.hour() < 9 || now.hour() >= 20 {
        return Ok(false);
    }
    let mon = monday(now.date());
    let week = week_key(mon);
    let mut fired = false;
    let due = |state: &Option<String>| match state.as_deref() {
        None => true,
        Some(s) => s.strip_prefix("snooze:").and_then(parse_dt).map(|t| now >= t).unwrap_or(false),
    };
    // 周四以后才开机（或者刚装上）就不说「新的一周」了
    if monday_on && now >= mon.and_time(NaiveTime::from_hms_opt(9, 0, 0).unwrap()) && now.date() < mon + Duration::days(3) {
        let s = prompt_state(conn, &week, "start")?;
        if due(&s) {
            set_prompt(conn, &week, "start", "alert")?;
            fired = true;
        }
    }
    let fri = (mon + Duration::days(4)).and_time(NaiveTime::from_hms_opt(17, 0, 0).unwrap());
    if friday_on && now >= fri {
        let s = prompt_state(conn, &week, "end")?;
        if due(&s) && counts(conn, &week)?.1 > 0 {
            set_prompt(conn, &week, "end", "alert")?;
            fired = true;
        }
    }
    Ok(fired)
}

/// 周五要回顾的本周计划：（做完几项，一共几项）。不是周五、这周没写计划、已经看过了就没有
pub fn week_end(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Option<(i64, i64)>> {
    if now.weekday() != chrono::Weekday::Fri {
        return Ok(None);
    }
    let week = week_key(now.date());
    if prompt_state(conn, &week, "end")?.as_deref() == Some("done") {
        return Ok(None);
    }
    Ok(Some(counts(conn, &week)?).filter(|c| c.1 > 0))
}

/// 正在提醒的（显示在提醒弹窗里）
pub fn alerting(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<Prompt>> {
    let week = week_key(now.date());
    let mut out = Vec::new();
    for kind in ["start", "end"] {
        // 周一弹出来一直没理的，到周四就收起来
        if kind == "start" && now.date() >= monday(now.date()) + Duration::days(3) {
            continue;
        }
        if prompt_state(conn, &week, kind)?.as_deref() == Some("alert") {
            let (done, total) = counts(conn, &week)?;
            let carried = conn.query_row(
                "SELECT COUNT(*) FROM plan_lines WHERE week = ?1 AND deleted = 0 AND carried_from IS NOT NULL",
                [&week],
                |r| r.get(0),
            )?;
            out.push(Prompt { kind: kind.into(), week: week.clone(), done, total, carried });
        }
    }
    Ok(out)
}

/// 提醒上点了按钮：hour 一小时后再提醒；其他（打开、知道了）这周不再提醒。
pub fn prompt_act(conn: &Connection, kind: &str, act: &str, now: NaiveDateTime) -> rusqlite::Result<()> {
    let week = week_key(now.date());
    if act == "hour" {
        set_prompt(conn, &week, kind, &format!("snooze:{}", fmt_dt(quiet(now + Duration::hours(1)))))
    } else {
        set_prompt(conn, &week, kind, "done")
    }
}

/// 打开了这周的周计划：周一的提醒就不用再弹了；周五 17:00 以后打开，回顾的也不用了。
pub fn seen(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<()> {
    let mon = monday(now.date());
    let week = week_key(mon);
    set_prompt(conn, &week, "start", "done")?;
    if now >= (mon + Duration::days(4)).and_time(NaiveTime::from_hms_opt(17, 0, 0).unwrap()) {
        set_prompt(conn, &week, "end", "done")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::parse_dt;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        c
    }
    fn t(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }
    fn texts(c: &Connection, week: &str) -> Vec<(String, String, bool, bool)> {
        lines_of(c, week).unwrap().into_iter().map(|l| (l.section, l.text, l.done, l.carried)).collect()
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn history_lists_weeks_newest_first() {
        let c = mem();
        let now = t("2026-11-30 10:00:00");
        add(&c, "2026-11-16", "A", &s(&["一", "二"]), None, now).unwrap();
        let ids = add(&c, "2026-11-30", "A", &s(&["三"]), None, now).unwrap();
        set_done(&c, ids[0], true, now).unwrap();
        let h = history(&c).unwrap();
        assert_eq!(h.iter().map(|w| (w.week.as_str(), w.done, w.total)).collect::<Vec<_>>(), vec![("2026-11-30", 1, 1), ("2026-11-16", 0, 2)]);
        assert_eq!(h[1].preview, vec!["一", "二"]);
    }

    #[test]
    fn week_keys_are_mondays() {
        assert_eq!(week_key(NaiveDate::from_ymd_opt(2026, 11, 29).unwrap()), "2026-11-23"); // 周日
        assert_eq!(week_key(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()), "2026-11-30"); // 周一
        assert_eq!(parse_week("2026-12-03").as_deref(), Some("2026-11-30"));
    }

    #[test]
    fn add_insert_after_and_order() {
        let c = mem();
        let now = t("2026-11-30 10:00");
        let w = "2026-11-30";
        let ids = add(&c, w, "待发货", &s(&["A", " ", "C"]), None, now).unwrap();
        assert_eq!(ids.len(), 2);
        add(&c, w, "待发货", &s(&["B1", "B2"]), Some(ids[0]), now).unwrap();
        add(&c, w, "重点跟进客户", &s(&["JO-PINE"]), None, now).unwrap();
        let got: Vec<String> = lines_of(&c, w).unwrap().into_iter().filter(|l| l.section == "待发货").map(|l| l.text).collect();
        assert_eq!(got, s(&["A", "B1", "B2", "C"]));
        let wk = week(&c, w, &s(&["重点跟进客户", "待发货"]), now).unwrap();
        assert!(wk.current);
        assert_eq!(wk.lines.len(), 5);
        assert_eq!(counts(&c, w).unwrap(), (0, 5));
    }

    #[test]
    fn unfinished_lines_carry_to_new_week_once() {
        let c = mem();
        let last = "2026-11-23";
        let ids = add(&c, last, "待付款客户", &s(&["SA-SAED", "ES-NORV"]), None, t("2026-11-23 09:00")).unwrap();
        set_done(&c, ids[0], true, t("2026-11-25 10:00")).unwrap();
        // 下周提前写了一行一样的，不重复带
        add(&c, "2026-11-30", "待付款客户", &s(&["约旦新客户"]), None, t("2026-11-27 10:00")).unwrap();
        let mon = t("2026-11-30 08:00");
        assert_eq!(ensure_carry(&c, mon).unwrap(), 1);
        assert_eq!(ensure_carry(&c, mon).unwrap(), 0);
        // 翻看上周：没做完的那一行标着「已带到下周」
        let old = lines_of(&c, last).unwrap();
        assert_eq!(old.iter().map(|l| l.moved).collect::<Vec<_>>(), vec![false, true]);
        assert_eq!(
            texts(&c, "2026-11-30"),
            vec![
                ("待付款客户".into(), "约旦新客户".into(), false, false),
                ("待付款客户".into(), "ES-NORV".into(), false, true)
            ]
        );
        // 上周那一行补勾上，带过来的也跟着勾上
        set_done(&c, ids[1], true, t("2026-11-30 09:30")).unwrap();
        assert!(texts(&c, "2026-11-30")[1].2);
        // 再过一周，带了两周的会再带
        let l = lines_of(&c, "2026-11-30").unwrap();
        set_done(&c, l[1].id, false, t("2026-11-30 10:00")).unwrap();
        ensure_carry(&c, t("2026-12-07 09:00")).unwrap();
        let next = lines_of(&c, "2026-12-07").unwrap();
        assert_eq!(next.iter().map(|l| (l.text.as_str(), l.carry_count)).collect::<Vec<_>>(), vec![("约旦新客户", 1), ("ES-NORV", 2)]);
    }

    #[test]
    fn remind_syncs_with_item() {
        let c = mem();
        let now = t("2026-11-30 10:00");
        let id = add(&c, "2026-11-30", "重点跟进客户", &s(&["SK-INTWAY 报价"]), None, now).unwrap()[0];
        let item = set_remind(&c, id, t("2026-12-02 10:00"), now).unwrap();
        let it = db::get(&c, item).unwrap().unwrap();
        assert_eq!((it.title.as_str(), it.due_at.as_deref(), it.ai_status.as_str()), ("SK-INTWAY 报价", Some("2026-12-02 10:00:00"), "user"));
        assert_eq!(lines_of(&c, "2026-11-30").unwrap()[0].remind_at.as_deref(), Some("2026-12-02 10:00:00"));
        // 改时间：还是同一条待办
        assert_eq!(set_remind(&c, id, t("2026-12-03 10:00"), now).unwrap(), item);
        // 改字：提醒标题跟着改
        edit(&c, id, "SK-INTWAY 报价单").unwrap();
        assert_eq!(db::get(&c, item).unwrap().unwrap().title, "SK-INTWAY 报价单");
        // 待办完成 → 这一行划掉
        db::complete(&c, item, now).unwrap();
        on_item_done(&c, item, now).unwrap();
        assert!(lines_of(&c, "2026-11-30").unwrap()[0].done);
        // 取消打勾 → 待办也恢复
        set_done(&c, id, false, now).unwrap();
        assert!(!db::get(&c, item).unwrap().unwrap().done);
        // 打勾 → 待办完成
        set_done(&c, id, true, now).unwrap();
        assert!(db::get(&c, item).unwrap().unwrap().done);
        // 删除这一行：已完成的待办留着
        delete(&c, id).unwrap();
        assert!(db::get(&c, item).unwrap().is_some());
        assert!(lines_of(&c, "2026-11-30").unwrap().is_empty());
        restore(&c, id).unwrap();
        assert_eq!(lines_of(&c, "2026-11-30").unwrap().len(), 1);
    }

    #[test]
    fn clearing_remind_deletes_open_item() {
        let c = mem();
        let now = t("2026-11-30 10:00");
        let id = add(&c, "2026-11-30", "待发货", &s(&["NL-MYL-261019-HW"]), None, now).unwrap()[0];
        let item = set_remind(&c, id, t("2026-12-03 09:00"), now).unwrap();
        clear_remind(&c, id).unwrap();
        assert!(db::get(&c, item).unwrap().is_none());
        assert_eq!(lines_of(&c, "2026-11-30").unwrap()[0].item_id, None);
    }

    #[test]
    fn sections_rename_and_delete() {
        let c = mem();
        add(&c, "2026-11-23", "待发货", &s(&["旧的"]), None, t("2026-11-23 10:00")).unwrap();
        add(&c, "2026-11-30", "待发货", &s(&["新的"]), None, t("2026-11-30 10:00")).unwrap();
        rename_section(&c, "待发货", "发货").unwrap();
        assert_eq!(texts(&c, "2026-11-30")[0].0, "发货");
        let now = t("2026-11-30 11:00");
        assert_eq!(section_count(&c, "发货", now).unwrap(), 1);
        delete_section(&c, "发货", now).unwrap();
        assert!(texts(&c, "2026-11-30").is_empty());
        // 以前的周还在，而且翻回去能看到这个已删除的栏目
        let wk = week(&c, "2026-11-23", &s(&["重点跟进客户"]), now).unwrap();
        assert_eq!(wk.sections, s(&["重点跟进客户", "发货"]));
    }

    #[test]
    fn monday_and_friday_prompts() {
        let c = mem();
        // 周一 8:30 还不到；9:05 弹
        assert!(!fire_prompts(&c, t("2026-11-30 08:30"), true, true).unwrap());
        assert!(fire_prompts(&c, t("2026-11-30 09:05"), true, true).unwrap());
        assert_eq!(alerting(&c, t("2026-11-30 09:06")).unwrap().len(), 1);
        assert!(!fire_prompts(&c, t("2026-11-30 09:10"), true, true).unwrap());
        // 一小时后再提醒
        prompt_act(&c, "start", "hour", t("2026-11-30 09:10")).unwrap();
        assert!(alerting(&c, t("2026-11-30 09:11")).unwrap().is_empty());
        assert!(!fire_prompts(&c, t("2026-11-30 10:00"), true, true).unwrap());
        assert!(fire_prompts(&c, t("2026-11-30 10:11"), true, true).unwrap());
        // 打开了周计划就不再提醒
        seen(&c, t("2026-11-30 10:12")).unwrap();
        assert!(alerting(&c, t("2026-11-30 10:13")).unwrap().is_empty());
        // 周五 17:00 以后，没有计划的周不提醒回顾
        assert!(!fire_prompts(&c, t("2026-12-04 17:05"), true, true).unwrap());
        add(&c, "2026-11-30", "待发货", &s(&["A"]), None, t("2026-12-04 17:06")).unwrap();
        assert!(fire_prompts(&c, t("2026-12-04 17:07"), true, true).unwrap());
        let p = alerting(&c, t("2026-12-04 17:08")).unwrap();
        assert_eq!((p[0].kind.as_str(), p[0].total), ("end", 1));
        prompt_act(&c, "end", "done", t("2026-12-04 17:09")).unwrap();
        assert!(alerting(&c, t("2026-12-04 17:10")).unwrap().is_empty());
        // 关掉了就不提醒；晚上不打扰
        let c2 = mem();
        assert!(!fire_prompts(&c2, t("2026-11-30 10:00"), false, false).unwrap());
        assert!(!fire_prompts(&c2, t("2026-11-30 21:00"), true, true).unwrap());
        // 周五才开机：不说「新的一周」
        assert!(!fire_prompts(&c2, t("2026-12-04 10:00"), true, true).unwrap());
    }

    #[test]
    fn move_lines() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let t = crate::timeparse::parse_dt("2026-11-30 10:00").unwrap();
        let w = week_key(t.date());
        let ids = add(&c, &w, "A", &["一".into(), "二".into(), "三".into()], None, t).unwrap();
        let order = |sec: &str| -> Vec<String> {
            let mut st = c.prepare("SELECT text FROM plan_lines WHERE week = ?1 AND section = ?2 ORDER BY pos").unwrap();
            st.query_map(params![w, sec], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect()
        };
        move_line(&c, ids[2], "A", Some(ids[0])).unwrap();
        assert_eq!(order("A"), ["三", "一", "二"]);
        move_line(&c, ids[2], "A", None).unwrap();
        assert_eq!(order("A"), ["一", "二", "三"]);
        move_line(&c, ids[0], "B", None).unwrap();
        assert_eq!(order("A"), ["二", "三"]);
        assert_eq!(order("B"), ["一"]);
    }

    #[test]
    fn category_items_sync_into_week() {
        let c = mem();
        let now = t("2026-12-02 10:00");
        let secs = s(&["重点跟进客户", "待付款客户", "待发货", "开发 & 激活"]);
        let cats = s(&["待发货", "待付款", "客户跟进"]);
        assert_eq!(section_for("待付款", &secs).as_deref(), Some("待付款客户"));
        assert_eq!(section_for("客户跟进", &secs), None);
        let mk = |title: &str, cat: &str, due: &str| {
            let p = plan_for(Kind::Remind, Some(t(due)), now);
            let id = db::insert(&c, title, title, &p, now).unwrap();
            db::user_update(&c, id, title, cat, &p, now).unwrap();
            id
        };
        let ship = mk("BY-AV-261127-DL", "待发货", "2026-12-03 09:00");
        let pay = mk("GB-LC 尾款", "待付款", "2026-12-04 12:00");
        let _next = mk("IL-SLA-261127-FT", "待发货", "2026-12-07 09:00"); // 下周，不进
        let _other = mk("JO-PINE", "客户跟进", "2026-12-03 09:00"); // 对不上栏目，不进
        let late = mk("NL-MYL-261019-HW", "待发货", "2026-11-25 09:00"); // 以前没做完的，进
        // 自己已经写过一样的一行：对上它，不重复加
        add(&c, "2026-11-30", "待付款客户", &s(&["GB-LC 尾款"]), None, now).unwrap();
        assert!(sync(&c, &secs, &cats, now).unwrap());
        assert!(!sync(&c, &secs, &cats, now).unwrap());
        let got = |c: &Connection| lines_of(c, "2026-11-30").unwrap().into_iter().map(|l| (l.section, l.text, l.done, l.auto)).collect::<Vec<_>>();
        assert_eq!(
            got(&c),
            vec![
                ("待付款客户".into(), "GB-LC 尾款".into(), false, 2),
                ("待发货".into(), "NL-MYL-261019-HW".into(), false, 1),
                ("待发货".into(), "BY-AV-261127-DL".into(), false, 1),
            ]
        );
        // 待办完成 → 行划掉；行打勾 → 待办完成
        db::complete(&c, ship, now).unwrap();
        on_item_done(&c, ship, now).unwrap();
        let l = lines_of(&c, "2026-11-30").unwrap();
        assert!(l[2].done);
        set_done(&c, l[1].id, true, now).unwrap();
        assert!(db::get(&c, late).unwrap().unwrap().done);
        // 以前的日期、这周做完的还留着
        sync(&c, &secs, &cats, now).unwrap();
        assert_eq!(lines_of(&c, "2026-11-30").unwrap().len(), 3);
        // 改名跟着改；挪到下周的拿掉；自己写的那行只是不再对着
        c.execute("UPDATE items SET title = 'GB-LC 尾款 30%', due_at = '2026-12-08 09:00:00' WHERE id = ?1", [pay]).unwrap();
        let ship2 = mk("SG-DLX 发货", "待发货", "2026-12-05 09:00");
        sync(&c, &secs, &cats, now).unwrap();
        let g = got(&c);
        assert_eq!(g[0], ("待付款客户".into(), "GB-LC 尾款".into(), false, 0));
        assert_eq!(g.len(), 4);
        // 从计划里删掉同步的一行：待办还在，也不再加回来
        let id2 = lines_of(&c, "2026-11-30").unwrap().into_iter().find(|l| l.item_id == Some(ship2)).unwrap().id;
        delete(&c, id2).unwrap();
        assert!(db::get(&c, ship2).unwrap().is_some());
        assert!(!sync(&c, &secs, &cats, now).unwrap());
        assert_eq!(lines_of(&c, "2026-11-30").unwrap().len(), 3);
        // 待办删掉：同步的行跟着拿掉
        let ship3 = mk("ZZ-001 发货", "待发货", "2026-12-06 09:00");
        sync(&c, &secs, &cats, now).unwrap();
        assert_eq!(lines_of(&c, "2026-11-30").unwrap().len(), 4);
        db::delete(&c, ship3).unwrap();
        on_item_deleted(&c, ship3).unwrap();
        assert_eq!(lines_of(&c, "2026-11-30").unwrap().len(), 3);
    }
}
