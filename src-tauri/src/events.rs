//! 日历上自己加的事件、节日（0.27.0）。
//!
//! 不是待办：不提醒、不用打勾，只是在日历上用鲜艳的颜色标出来，比如「去旅游」（可以跨好几天）、
//! 「结婚纪念日」（每年都有）。颜色自己选。
use crate::timeparse::fmt_dt;
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use rusqlite::{params, Connection};
use serde::Serialize;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS cal_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    start_date TEXT NOT NULL,
    end_date TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT '',
    yearly INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
";

const MAX_TITLE: usize = 40;
/// 一件事最多跨多少天（防止手滑选出几年长的条）
const MAX_DAYS: i64 = 366;
pub const DEFAULT_COLOR: &str = "#FF3B30";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Event {
    pub id: i64,
    pub title: String,
    /// 这一次的开始、结束日期（YYYY-MM-DD，含两头）。每年都有的，是落在查询范围里的那一年
    pub start: String,
    pub end: String,
    pub color: String,
    pub yearly: bool,
}

fn day(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| format!("日期不对：{s}"))
}

/// 颜色只收 #RRGGBB，别的用默认的红
fn clean_color(c: &str) -> String {
    let c = c.trim();
    if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) {
        c.to_uppercase()
    } else {
        DEFAULT_COLOR.to_string()
    }
}

/// 新建（id 为 None）或修改一个事件，返回 id
pub fn save(
    conn: &Connection,
    id: Option<i64>,
    title: &str,
    start: &str,
    end: &str,
    color: &str,
    yearly: bool,
    now: NaiveDateTime,
) -> Result<i64, String> {
    let title: String = title.trim().chars().take(MAX_TITLE).collect();
    if title.is_empty() {
        return Err("写一下是什么事".into());
    }
    let (mut a, mut b) = (day(start)?, day(end)?);
    if b < a {
        std::mem::swap(&mut a, &mut b);
    }
    if (b - a).num_days() >= MAX_DAYS {
        return Err("一件事最长一年".into());
    }
    let (a, b) = (a.format("%Y-%m-%d").to_string(), b.format("%Y-%m-%d").to_string());
    let color = clean_color(color);
    let r = match id {
        Some(id) => conn
            .execute(
                "UPDATE cal_events SET title = ?2, start_date = ?3, end_date = ?4, color = ?5, yearly = ?6 WHERE id = ?1",
                params![id, title, a, b, color, yearly],
            )
            .map(|_| id),
        None => conn
            .execute(
                "INSERT INTO cal_events (title, start_date, end_date, color, yearly, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![title, a, b, color, yearly, fmt_dt(now)],
            )
            .map(|_| conn.last_insert_rowid()),
    };
    r.map_err(|e| e.to_string())
}

pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM cal_events WHERE id = ?1", [id])?;
    Ok(())
}

/// 把日期挪到某一年（2 月 29 日在平年算 2 月 28 日）
fn in_year(d: NaiveDate, y: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, d.month(), d.day()).unwrap_or_else(|| NaiveDate::from_ymd_opt(y, d.month(), 28).unwrap())
}

/// 和 [start, end]（含两头）有交集的事件；每年都有的，按落在这段时间里的每一年各出一条
pub fn range(conn: &Connection, start: &str, end: &str) -> Result<Vec<Event>, String> {
    let (s, e) = (day(start)?, day(end)?);
    let mut st = conn
        .prepare("SELECT id, title, start_date, end_date, color, yearly FROM cal_events ORDER BY start_date, id")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, bool>(5)?))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, title, a, b, color, yearly) = row.map_err(|e| e.to_string())?;
        let (Ok(a), Ok(b)) = (day(&a), day(&b)) else { continue };
        let mut push = |a: NaiveDate, b: NaiveDate| {
            if a <= e && b >= s {
                out.push(Event {
                    id,
                    title: title.clone(),
                    start: a.format("%Y-%m-%d").to_string(),
                    end: b.format("%Y-%m-%d").to_string(),
                    color: color.clone(),
                    yearly,
                });
            }
        };
        if yearly {
            let len = b - a;
            // 从第一次那年起；跨年的（12 月底到 1 月初）往前多看一年
            for y in (s.year() - 1).max(a.year())..=e.year() {
                let a2 = in_year(a, y);
                push(a2, a2 + len);
            }
        } else {
            push(a, b);
        }
    }
    out.sort_by(|x, y| (&x.start, std::cmp::Reverse(&x.end), x.id).cmp(&(&y.start, std::cmp::Reverse(&y.end), y.id)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init(&c).unwrap();
        c
    }
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 4).unwrap().and_hms_opt(9, 0, 0).unwrap()
    }

    #[test]
    fn multi_day_event_in_range() {
        let c = conn();
        let id = save(&c, None, " 去旅游 ", "2026-12-08", "2026-12-06", "#00c7be", false, now()).unwrap();
        let l = range(&c, "2026-11-30", "2027-01-10").unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].title.as_str(), l[0].start.as_str(), l[0].end.as_str(), l[0].color.as_str()), ("去旅游", "2026-12-06", "2026-12-08", "#00C7BE"));
        // 只挨到最后一天也算
        assert_eq!(range(&c, "2026-12-08", "2026-12-20").unwrap().len(), 1);
        assert!(range(&c, "2026-12-09", "2026-12-20").unwrap().is_empty());
        save(&c, Some(id), "去三亚", "2026-12-06", "2026-12-09", "red", false, now()).unwrap();
        let l = range(&c, "2026-12-01", "2026-12-31").unwrap();
        assert_eq!((l[0].title.as_str(), l[0].end.as_str(), l[0].color.as_str()), ("去三亚", "2026-12-09", DEFAULT_COLOR));
        delete(&c, id).unwrap();
        assert!(range(&c, "2026-12-01", "2026-12-31").unwrap().is_empty());
    }

    #[test]
    fn yearly_and_bad_input() {
        let c = conn();
        save(&c, None, "纪念日", "2024-02-29", "2024-02-29", "#AF52DE", true, now()).unwrap();
        save(&c, None, "跨年", "2025-12-31", "2026-01-01", "#007AFF", true, now()).unwrap();
        let l = range(&c, "2027-01-01", "2027-03-01").unwrap();
        let got: Vec<_> = l.iter().map(|e| (e.title.as_str(), e.start.as_str(), e.end.as_str())).collect();
        assert_eq!(got, vec![("跨年", "2026-12-31", "2027-01-01"), ("纪念日", "2027-02-28", "2027-02-28")]);
        // 第一次之前的年份不出
        assert!(range(&c, "2023-01-01", "2023-12-31").unwrap().is_empty());
        assert!(save(&c, None, "  ", "2026-12-06", "2026-12-06", "", false, now()).is_err());
        assert!(save(&c, None, "x", "2026-13-06", "2026-12-06", "", false, now()).is_err());
        assert!(save(&c, None, "x", "2026-01-01", "2027-06-01", "", false, now()).is_err());
    }
}
