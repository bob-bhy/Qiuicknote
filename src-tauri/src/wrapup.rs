//! 下班收尾：每天到点（默认 18:00，周末不弹）把今天还没做完的列出来，
//! 一条条选「明天」「本周」「不做了」，或者勾掉。
//! 周五连同「回顾本周计划」一起弹（只弹这一次）。

use crate::assist;
use crate::db::{self, Item};
use crate::plan;
use crate::timeparse::{fmt_dt, Kind};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use rusqlite::Connection;
use serde::Serialize;

/// 设置里填的时间，比如「18:00」「17:30」；填错了按 18:00
pub fn parse_time(s: &str) -> NaiveTime {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").unwrap_or_else(|_| NaiveTime::from_hms_opt(18, 0, 0).unwrap())
}

/// 现在该不该弹：到了设置的时间、晚上 11 点前；周末看设置
pub fn due_now(t: NaiveDateTime, at: NaiveTime, weekend: bool) -> bool {
    let wk = matches!(t.weekday(), Weekday::Sat | Weekday::Sun);
    (weekend || !wk) && t.time() >= at && t.hour() < 23
}

/// 「本周」推到哪天：周一到周四推到本周五，周五到周日推到下周一
pub fn week_target(today: NaiveDate) -> (NaiveDate, &'static str) {
    let n = today.weekday().num_days_from_monday() as i64;
    if n < 4 {
        (today + Duration::days(4 - n), "周五")
    } else {
        (today + Duration::days(7 - n), "下周一")
    }
}

/// 今天（含以前过期的）还没做完、有时间的待办
pub fn left_today(conn: &Connection, t: NaiveDateTime) -> rusqlite::Result<Vec<Item>> {
    let tomorrow = fmt_dt(t.date().and_hms_opt(0, 0, 0).unwrap() + Duration::days(1));
    Ok(db::list(conn, "today", None, None, t)?
        .into_iter()
        .filter(|it| it.kind != Kind::None && it.due_at.as_deref().is_some_and(|d| d < tomorrow.as_str()))
        .collect())
}

pub fn state_key(d: NaiveDate) -> String {
    format!("wrapup-state:{d}")
}

/// 今天的收尾弹没弹过：None 还没到，alert 正在弹，skip 到点时没有要收的，done 收完了
pub fn state(conn: &Connection, d: NaiveDate) -> Option<String> {
    assist::kv_get(conn, &state_key(d)).ok().flatten()
}

pub fn set_state(conn: &Connection, d: NaiveDate, v: &str) -> rusqlite::Result<()> {
    assist::kv_set(conn, &state_key(d), v)
}

/// 今天的周计划回顾由下班收尾来说（周五、收尾开着、23 点前会弹），就不用另外弹一次。
/// 周五没开机的话，周末照旧单独提醒。
pub fn covers_week_end(t: NaiveDateTime, wrapup_on: bool, at: NaiveTime) -> bool {
    wrapup_on && t.weekday() == Weekday::Fri && at.hour() < 23
}

/// 到点检查：该弹就记成 alert，返回 true。friday：周五带上本周计划，没有剩下的待办也弹
pub fn check(conn: &Connection, t: NaiveDateTime, on: bool, at: NaiveTime, weekend: bool, friday: bool) -> rusqlite::Result<bool> {
    if !on || !due_now(t, at, weekend) || state(conn, t.date()).is_some() {
        return Ok(false);
    }
    let any = !left_today(conn, t)?.is_empty() || (friday && plan::week_end(conn, t)?.is_some());
    set_state(conn, t.date(), if any { "alert" } else { "skip" })?;
    Ok(any)
}

#[derive(Debug, Clone, Serialize)]
pub struct Wrapup {
    pub items: Vec<Item>,
    /// 今天做完了几件
    pub done_today: i64,
    /// 「本周」推到哪天、按钮上写什么
    pub week_date: String,
    pub week_label: String,
    /// 周五：本周计划（做完几项，一共几项）；看过了、不是周五、没写计划就没有
    pub plan: Option<(i64, i64)>,
}

pub fn alert(conn: &Connection, t: NaiveDateTime, friday: bool) -> rusqlite::Result<Option<Wrapup>> {
    if state(conn, t.date()).as_deref() != Some("alert") {
        return Ok(None);
    }
    let items = left_today(conn, t)?;
    let done_today = db::counts(conn, t)?.done_today;
    let (d, label) = week_target(t.date());
    let plan = if friday { plan::week_end(conn, t)? } else { None };
    Ok(Some(Wrapup { items, done_today, week_date: d.format("%Y-%m-%d").to_string(), week_label: label.into(), plan }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan as plan_time};

    #[test]
    fn fires_once_after_time_on_workdays() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        // 2026-11-30 是周一
        let t0 = parse_dt("2026-11-30 09:00").unwrap();
        let add = |raw: &str| {
            let p = plan_time(&parse(raw, t0), t0);
            db::insert(&c, raw, raw, &p, t0).unwrap()
        };
        let a = add("今天下午3点 GB-LC 报价");
        let _b = add("明天 IL-SLA 跟进");
        let _c = add("研究一下新的报价工具");
        let at = parse_time("18:00");
        assert!(!check(&c, parse_dt("2026-11-30 17:59").unwrap(), true, at, false, true).unwrap());
        // 关掉了不弹
        assert!(!check(&c, parse_dt("2026-11-30 18:01").unwrap(), false, at, false, true).unwrap());
        let t = parse_dt("2026-11-30 18:01").unwrap();
        assert!(check(&c, t, true, at, false, true).unwrap());
        // 一天只弹一次
        assert!(!check(&c, parse_dt("2026-11-30 18:30").unwrap(), true, at, false, true).unwrap());
        let w = alert(&c, t, true).unwrap().unwrap();
        assert_eq!(w.items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a]);
        assert_eq!((w.week_date.as_str(), w.week_label.as_str()), ("2026-12-04", "周五"));
        set_state(&c, t.date(), "done").unwrap();
        assert!(alert(&c, t, true).unwrap().is_none());
        // 周六默认不弹；设了周末也弹就弹
        let sat = parse_dt("2026-12-05 18:10").unwrap();
        assert!(!due_now(sat, at, false));
        assert!(due_now(sat, at, true));
        assert!(!due_now(parse_dt("2026-12-01 23:10").unwrap(), at, false));
    }

    #[test]
    fn friday_brings_the_week_plan_along_once() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let d = |s: &str| parse_dt(s).unwrap();
        let at = parse_time("18:00");
        let fri = d("2026-12-04 18:01");
        // 没有剩下的待办、也没写周计划：不弹
        assert!(!check(&c, fri, true, at, false, true).unwrap());
        assert_eq!(state(&c, fri.date()).as_deref(), Some("skip"));
        // 下一周写了一项：周四不弹，周五就算没有剩下的待办也弹，带着计划
        plan::add(&c, "2026-12-07", "待发货", &["A".to_string()], None, d("2026-12-07 09:00")).unwrap();
        assert!(!check(&c, d("2026-12-10 18:01"), true, at, false, true).unwrap());
        let fri = d("2026-12-11 18:01");
        assert!(covers_week_end(fri, true, at) && !covers_week_end(fri, false, at));
        assert!(!covers_week_end(d("2026-12-12 10:00"), true, at));
        assert!(check(&c, fri, true, at, false, true).unwrap());
        assert_eq!(alert(&c, fri, true).unwrap().unwrap().plan, Some((0, 1)));
        // 设置里关了周五回顾就不带
        assert_eq!(alert(&c, fri, false).unwrap().unwrap().plan, None);
        // 看过计划：这一行没了；周六也不再单独提醒
        plan::prompt_act(&c, "end", "open", fri).unwrap();
        assert_eq!(alert(&c, fri, true).unwrap().unwrap().plan, None);
        assert!(!plan::fire_prompts(&c, d("2026-12-12 10:00"), false, true).unwrap());
    }

    #[test]
    fn week_target_and_time() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(week_target(d("2026-12-03")), (d("2026-12-04"), "周五"));
        assert_eq!(week_target(d("2026-12-04")), (d("2026-12-07"), "下周一"));
        assert_eq!(week_target(d("2026-12-06")), (d("2026-12-07"), "下周一"));
        assert_eq!(parse_time("17:30"), NaiveTime::from_hms_opt(17, 30, 0).unwrap());
        assert_eq!(parse_time("乱写"), NaiveTime::from_hms_opt(18, 0, 0).unwrap());
    }
}
