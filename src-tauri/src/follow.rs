//! 0.23.0：跟进记录和「等回复」。
//!
//! 一件事往往不是一次做完的：今天找采购跟进了，采购说三天后到仓——这次跟进做完了，事情还没完。
//! - 「已跟进」：记一条跟进记录，选下次什么时候再看，待办留着、日期往后挪（不算拖延）。
//! - 「等回复」：自己这边做完了，在等客户或其他部门（采购、财务、货代……）。
//!   待办进「等回复」列表，不占今天；到了那天自动回到「今天」再提醒。
//! - 每次跟进、开始等、不等了都追加一条带时间的记录，不覆盖备注；详情里按时间线显示。

use crate::timeparse::{fmt_dt, plan_for, Kind};
use chrono::NaiveDateTime;
use rusqlite::{params, Connection};
use serde::Serialize;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS follow_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL,
    at TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'note',
    text TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_follow_item ON follow_logs(item_id, at);
";

const MAX_TEXT: usize = 300;

/// 默认的「等谁」细分（设置里可以改）
pub fn default_wait_tags() -> Vec<String> {
    ["采购", "财务", "货代", "技术", "供应商"].iter().map(|s| s.to_string()).collect()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Log {
    pub id: i64,
    pub item_id: i64,
    pub at: String,
    /// follow 跟进了一次 / wait 开始等回复 / back 不等了 / note 随手记一笔
    pub kind: String,
    pub text: String,
}

fn clean(t: &str) -> String {
    t.trim().chars().take(MAX_TEXT).collect()
}

pub fn logs(conn: &Connection, item_id: i64) -> rusqlite::Result<Vec<Log>> {
    let mut st = conn.prepare("SELECT id, item_id, at, kind, text FROM follow_logs WHERE item_id = ?1 ORDER BY at, id")?;
    let rows = st.query_map([item_id], |r| {
        Ok(Log { id: r.get(0)?, item_id: r.get(1)?, at: r.get(2)?, kind: r.get(3)?, text: r.get(4)? })
    })?;
    rows.collect()
}

pub fn add(conn: &Connection, item_id: i64, kind: &str, text: &str, now: NaiveDateTime) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO follow_logs (item_id, at, kind, text) VALUES (?1, ?2, ?3, ?4)",
        params![item_id, fmt_dt(now), kind, clean(text)],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn edit(conn: &Connection, id: i64, text: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE follow_logs SET text = ?2 WHERE id = ?1", params![id, clean(text)])?;
    Ok(())
}

pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM follow_logs WHERE id = ?1", [id])?;
    Ok(())
}

/// 每条待办有几条记录（列表上显示「跟进 3」）
pub fn counts_for(conn: &Connection, ids: &[i64]) -> rusqlite::Result<std::collections::HashMap<i64, i64>> {
    let mut m = std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(m);
    }
    let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let mut st = conn.prepare(&format!("SELECT item_id, COUNT(*) FROM follow_logs WHERE item_id IN ({list}) GROUP BY item_id"))?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (id, n) = row?;
        m.insert(id, n);
    }
    Ok(m)
}

/// 把下次的时间写进待办：按到点提醒排，清掉正在响的提醒。跟进不算往后推（不计拖延）。
fn reschedule(conn: &Connection, id: i64, next: NaiveDateTime, now: NaiveDateTime) -> rusqlite::Result<()> {
    let plan = plan_for(Kind::Remind, Some(next), now);
    let remind = plan.next_remind_at.map(|n| n.max(now));
    conn.execute(
        "UPDATE items SET kind = ?2, due_at = ?3, next_remind_at = ?4, needs_review = 0, alerting = 0, last_fired_at = NULL
         WHERE id = ?1",
        params![id, Kind::Remind.as_str(), plan.due_at.map(fmt_dt), remind.map(fmt_dt)],
    )?;
    Ok(())
}

/// 已跟进：记一笔，下次 next 再看。原来在等回复的，不再等了。
pub fn follow_up(conn: &Connection, id: i64, next: NaiveDateTime, text: &str, now: NaiveDateTime) -> rusqlite::Result<()> {
    let t = clean(text);
    add(conn, id, "follow", if t.is_empty() { "跟进了一次" } else { &t }, now)?;
    reschedule(conn, id, next, now)?;
    conn.execute("UPDATE items SET wait_on = '', wait_since = NULL WHERE id = ?1", [id])?;
    Ok(())
}

/// 等回复：等 who（客户、其他部门、采购……），next 那天再看（到了那天自动回到「今天」）。
pub fn wait(conn: &Connection, id: i64, who: &str, next: NaiveDateTime, text: &str, now: NaiveDateTime) -> rusqlite::Result<()> {
    let who: String = who.trim().chars().take(20).collect();
    let who = if who.is_empty() { "客户".to_string() } else { who };
    let t = clean(text);
    let line = if t.is_empty() { format!("等{who}回复") } else { format!("等{who}回复：{t}") };
    add(conn, id, "wait", &line, now)?;
    reschedule(conn, id, next, now)?;
    // 本来就在等的，「等了几天」从第一次开始算
    conn.execute(
        "UPDATE items SET wait_on = ?2, wait_since = CASE WHEN wait_on != '' AND wait_since IS NOT NULL THEN wait_since ELSE ?3 END WHERE id = ?1",
        params![id, who, fmt_dt(now)],
    )?;
    Ok(())
}

/// 不等了（对方回了、或者不用等了）：回到普通待办，时间不变
pub fn stop_wait(conn: &Connection, id: i64, now: NaiveDateTime) -> rusqlite::Result<()> {
    let who: String = conn.query_row("SELECT wait_on FROM items WHERE id = ?1", [id], |r| r.get(0))?;
    if who.is_empty() {
        return Ok(());
    }
    add(conn, id, "back", &format!("{who}回复了，不用再等"), now)?;
    conn.execute("UPDATE items SET wait_on = '', wait_since = NULL WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::timeparse::{parse_dt, plan_for};

    fn dt(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }

    fn setup() -> (Connection, i64, NaiveDateTime) {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let now = dt("2026-12-02 10:00:00");
        let plan = plan_for(Kind::Remind, Some(dt("2026-12-02 15:00:00")), now);
        let id = db::insert(&c, "跟进 BY-AV-261127-DL 发货", "跟进 BY-AV-261127-DL 发货", &plan, now).unwrap();
        (c, id, now)
    }

    #[test]
    fn follow_up_moves_date_and_logs() {
        let (c, id, now) = setup();
        follow_up(&c, id, dt("2026-12-05 09:00:00"), "采购说三天后到仓", now).unwrap();
        let it = db::get(&c, id).unwrap().unwrap();
        assert_eq!(it.due_at.as_deref(), Some("2026-12-05 09:00:00"));
        assert_eq!(it.next_remind_at.as_deref(), Some("2026-12-05 09:00:00"));
        assert!(!it.done);
        assert_eq!(it.follow_count, 1);
        let l = logs(&c, id).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].kind, "follow");
        assert_eq!(l[0].text, "采购说三天后到仓");
        // 不算拖延
        let p: i64 = c.query_row("SELECT postponed FROM items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(p, 0);
        // 今天不再有它
        let today = db::list(&c, "today", None, None, now).unwrap();
        assert!(today.iter().all(|i| i.id != id));
    }

    #[test]
    fn waiting_leaves_today_and_comes_back() {
        let (c, id, now) = setup();
        wait(&c, id, "采购", dt("2026-12-04 09:00:00"), "", now).unwrap();
        let it = db::get(&c, id).unwrap().unwrap();
        assert_eq!(it.wait_on, "采购");
        assert_eq!(it.wait_since.as_deref(), Some("2026-12-02 10:00:00"));
        assert!(db::list(&c, "today", None, None, now).unwrap().iter().all(|i| i.id != id));
        // 等回复的不占未来、未来 7 天，单独一个列表
        assert!(db::list(&c, "next7", None, None, now).unwrap().iter().all(|i| i.id != id));
        assert!(db::list(&c, "upcoming", None, None, now).unwrap().iter().all(|i| i.id != id));
        assert_eq!(db::list(&c, "waiting", None, None, now).unwrap().len(), 1);
        let n = db::counts(&c, now).unwrap();
        assert_eq!((n.waiting, n.today, n.next7, n.upcoming), (1, 0, 0, 0));
        assert_eq!(logs(&c, id).unwrap()[0].text, "等采购回复");
        // 到了那天：自动回到今天（还标着在等谁）
        let later = dt("2026-12-04 08:00:00");
        let today = db::list(&c, "today", None, None, later).unwrap();
        assert_eq!(today.len(), 1);
        assert_eq!(today[0].wait_on, "采购");
        assert_eq!(db::counts(&c, later).unwrap().today, 1);
        // 再等两天：从第一次开始等算起
        wait(&c, id, "采购", dt("2026-12-06 09:00:00"), "还没核价", later).unwrap();
        let it = db::get(&c, id).unwrap().unwrap();
        assert_eq!(it.wait_since.as_deref(), Some("2026-12-02 10:00:00"));
        // 已跟进：不再等
        follow_up(&c, id, dt("2026-12-08 09:00:00"), "", later).unwrap();
        let it = db::get(&c, id).unwrap().unwrap();
        assert_eq!(it.wait_on, "");
        assert!(it.wait_since.is_none());
        let l = logs(&c, id).unwrap();
        assert_eq!(l.iter().map(|x| x.kind.as_str()).collect::<Vec<_>>(), ["wait", "wait", "follow"]);
        assert_eq!(l[2].text, "跟进了一次");
    }

    #[test]
    fn stop_waiting_keeps_time() {
        let (c, id, now) = setup();
        wait(&c, id, "客户", dt("2026-12-04 09:00:00"), "", now).unwrap();
        stop_wait(&c, id, now).unwrap();
        let it = db::get(&c, id).unwrap().unwrap();
        assert_eq!(it.wait_on, "");
        assert_eq!(it.due_at.as_deref(), Some("2026-12-04 09:00:00"));
        assert_eq!(logs(&c, id).unwrap().last().unwrap().text, "客户回复了，不用再等");
        // 没在等的，什么都不做
        stop_wait(&c, id, now).unwrap();
        assert_eq!(logs(&c, id).unwrap().len(), 2);
    }

    #[test]
    fn notes_edit_and_delete() {
        let (c, id, now) = setup();
        let a = add(&c, id, "note", "  客户确认订单，等待付款 ", now).unwrap();
        assert_eq!(logs(&c, id).unwrap()[0].text, "客户确认订单，等待付款");
        edit(&c, a, "客户确认订单").unwrap();
        assert_eq!(logs(&c, id).unwrap()[0].text, "客户确认订单");
        delete(&c, a).unwrap();
        assert!(logs(&c, id).unwrap().is_empty());
    }
}
