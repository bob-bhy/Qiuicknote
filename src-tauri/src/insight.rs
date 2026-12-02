//! AI 洞察：
//! - 今日聚焦：从今天的待办、过期的、快截止的、很久没跟进的客户里，挑出最该先做的一件，说清楚为什么。
//!   先按本地规则打分排好，有 AI 时让 AI 在前几名里挑一件、写理由；没有 AI 就用排第一的和本地理由。
//! - 周期回顾：一周 / 一个月记了什么、做完了什么、时间花在哪些客户和分类上、什么一直拖着；AI 写一段总结。

use crate::assist::{codes_of, kv_get, kv_set, rel_day, Facts, WD};
use crate::timeparse::{fmt_dt, parse_dt};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn customer_like(code: &str) -> bool {
    !code.chars().any(|c| c.is_ascii_digit())
}

// ---------- 今日聚焦 ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Cand {
    /// item:12 / code:GB-LC
    pub key: String,
    pub item_id: Option<i64>,
    pub code: String,
    pub title: String,
    /// 本地规则给的理由
    pub why: String,
    pub score: i64,
    pub due_at: Option<String>,
    pub kind: String,
}

struct Open {
    id: i64,
    title: String,
    raw: String,
    kind: String,
    due: Option<NaiveDateTime>,
    pinned: bool,
    postponed: i64,
    sub_left: i64,
    /// 0.24：在等谁回复、自己标的优先级
    wait_on: String,
    prio: String,
}

fn open_items(conn: &Connection) -> rusqlite::Result<Vec<Open>> {
    let mut st = conn.prepare(
        "SELECT id, title, raw, kind, due_at, pinned, postponed,
                (SELECT COUNT(*) FROM subtasks s WHERE s.item_id = items.id AND s.done = 0),
                wait_on, prio
         FROM items WHERE done = 0",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Open {
            id: r.get(0)?,
            title: r.get(1)?,
            raw: r.get(2)?,
            kind: r.get(3)?,
            due: r.get::<_, Option<String>>(4)?.as_deref().and_then(parse_dt),
            pinned: r.get::<_, i64>(5)? != 0,
            postponed: r.get(6)?,
            sub_left: r.get(7)?,
            wait_on: r.get(8)?,
            prio: r.get(9)?,
        })
    })?;
    rows.collect()
}

/// 跟钱、订单、客户有关的词：这些事一般更要紧
const MONEY: [&str; 14] = ["报价", "付款", "尾款", "回款", "定金", "发票", "合同", "订单", "下单", "发货", "交期", "样品", "签约", "续约"];

fn score_item(i: &Open, now: NaiveDateTime, plan_codes: &[String]) -> Option<(i64, String)> {
    let today = now.date();
    let text = format!("{} {}", i.title, i.raw);
    let codes = codes_of(&text);
    let (mut s, mut why): (i64, String) = match (i.kind.as_str(), i.due) {
        ("deadline", Some(d)) if d.date() == today && d > now => (100, format!("今天 {} 前要完成", d.format("%H:%M"))),
        ("deadline", Some(d)) if d <= now => {
            let days = (now - d).num_days();
            (95 + days.min(10), if days >= 1 { format!("截止已经过了 {days} 天") } else { "已经过了截止时间".into() })
        }
        ("deadline", Some(d)) if (d.date() - today).num_days() <= 2 => {
            (75 - (d.date() - today).num_days() * 5, format!("{}截止，今天先动手", rel_day(d.date(), today)))
        }
        ("deadline", Some(d)) if (d.date() - today).num_days() <= 6 => (45, format!("{}截止", rel_day(d.date(), today))),
        ("remind", Some(d)) if d.date() < today => {
            let days = (today - d.date()).num_days();
            (60 + days.min(10), format!("拖了 {days} 天了"))
        }
        ("remind", Some(d)) if d.date() == today && d <= now => {
            let h = (now - d).num_hours();
            (56 + h.min(8), if h >= 1 { format!("今天 {} 就该做了，已经过了 {h} 小时", d.format("%H:%M")) } else { format!("今天 {} 就该做了", d.format("%H:%M")) })
        }
        ("remind", Some(d)) if d.date() == today => (50, format!("今天 {} 要做", d.format("%H:%M"))),
        _ if i.pinned => (40, String::new()),
        _ => return None,
    };
    if i.pinned {
        s += 25;
        if why.is_empty() {
            why = "你置顶的事".into();
        }
    }
    // 等的回复到日子了：去问一下
    if !i.wait_on.is_empty() && i.due.map(|d| d.date() <= today).unwrap_or(false) {
        s += 4;
        why = format!("等{}回复到日子了，今天去问一下", i.wait_on);
    }
    // 自己标了高优先级的往前排
    if i.prio == "high" {
        s += 15;
        if why.is_empty() || why.starts_with("今天") && why.ends_with("要做") {
            why = format!("{why}{}你标了高优先级", if why.is_empty() { "" } else { "，" });
        }
    } else if i.prio == "low" {
        s -= 10;
    }
    if i.postponed >= 3 {
        s += 12;
        why = format!("已经往后推了 {} 次，今天了结它", i.postponed);
    }
    if MONEY.iter().any(|w| text.contains(w)) {
        s += 10;
    }
    if codes.iter().any(|c| customer_like(c)) {
        s += 6;
    }
    if codes.iter().any(|c| plan_codes.contains(c)) {
        s += 8;
        if !why.contains("推了") {
            why.push_str("，也在本周计划里");
        }
    }
    if i.sub_left > 0 {
        why.push_str(&format!("（还有 {} 个子任务）", i.sub_left));
    }
    Some((s, why))
}

/// 候选：按分数从高到低，最多 8 个；exclude 是今天点过「换一件」或已经做完的
pub fn candidates(conn: &Connection, facts: &Facts, now: NaiveDateTime, exclude: &[String]) -> rusqlite::Result<Vec<Cand>> {
    let week = crate::plan::week_key(now.date());
    let mut st = conn.prepare("SELECT text FROM plan_lines WHERE week = ?1 AND deleted = 0 AND done = 0")?;
    let plan_codes: Vec<String> =
        st.query_map([&week], |r| r.get::<_, String>(0))?.filter_map(|t| t.ok()).flat_map(|t| codes_of(&t)).collect();
    let mut out: Vec<Cand> = Vec::new();
    for i in open_items(conn)? {
        let key = format!("item:{}", i.id);
        if exclude.contains(&key) {
            continue;
        }
        if let Some((score, why)) = score_item(&i, now, &plan_codes) {
            out.push(Cand {
                key,
                item_id: Some(i.id),
                code: String::new(),
                title: i.title.clone(),
                why,
                score,
                due_at: i.due.map(fmt_dt),
                kind: i.kind.clone(),
            });
        }
    }
    for n in facts.nudges.iter().filter(|n| n.kind == "code") {
        let key = n.key.clone();
        if exclude.contains(&key) {
            continue;
        }
        let bonus = if plan_codes.contains(&n.code) { 10 } else { 0 };
        out.push(Cand {
            key,
            item_id: None,
            code: n.code.clone(),
            title: format!("跟进 {}", n.code),
            why: format!("{} 已经 {} 天没动静了{}", n.code, n.days, if bonus > 0 { "，还在本周计划里" } else { "" }),
            score: 48 + n.days.min(20) + bonus,
            due_at: None,
            kind: "code".into(),
        });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.due_at.cmp(&b.due_at)));
    out.truncate(8);
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Focus {
    pub key: String,
    pub item_id: Option<i64>,
    pub code: String,
    pub title: String,
    pub why: String,
    pub ai: bool,
    pub at: String,
    /// 今天点过「换一件」的
    #[serde(default)]
    pub skipped: Vec<String>,
    /// 今天已经做完的聚焦（做完一件可以再挑一件）
    #[serde(default)]
    pub finished: Vec<String>,
}

impl Focus {
    pub fn from_cand(c: &Cand, now: NaiveDateTime, prev: Option<&Focus>) -> Focus {
        Focus {
            key: c.key.clone(),
            item_id: c.item_id,
            code: c.code.clone(),
            title: c.title.clone(),
            why: c.why.clone(),
            ai: false,
            at: fmt_dt(now),
            skipped: prev.map(|p| p.skipped.clone()).unwrap_or_default(),
            finished: prev.map(|p| p.finished.clone()).unwrap_or_default(),
        }
    }

    /// 什么都没有可挑的时候（保留今天换过、做完过的记录）
    pub fn empty(now: NaiveDateTime, prev: Option<&Focus>) -> Focus {
        Focus {
            at: fmt_dt(now),
            skipped: prev.map(|p| p.skipped.clone()).unwrap_or_default(),
            finished: prev.map(|p| p.finished.clone()).unwrap_or_default(),
            ..Default::default()
        }
    }

    pub fn exclude(&self) -> Vec<String> {
        self.skipped.iter().chain(self.finished.iter()).cloned().collect()
    }
}

pub fn focus_key(day: NaiveDate) -> String {
    format!("focus:{day}")
}

pub fn load(conn: &Connection, day: NaiveDate) -> Option<Focus> {
    kv_get(conn, &focus_key(day)).ok().flatten().and_then(|v| serde_json::from_str(&v).ok())
}

pub fn save(conn: &Connection, day: NaiveDate, f: &Focus) -> rusqlite::Result<()> {
    kv_set(conn, &focus_key(day), &serde_json::to_string(f).unwrap_or_default())
}

#[derive(Debug, PartialEq)]
pub enum State {
    /// 还要做
    Open,
    /// 做完了
    Done,
    /// 删了，或者客户已经有了新动静：重新挑
    Gone,
}

pub fn state(conn: &Connection, f: &Focus, facts: &Facts) -> rusqlite::Result<State> {
    if f.key.is_empty() {
        return Ok(State::Gone);
    }
    if let Some(id) = f.item_id {
        let done: Option<i64> =
            rusqlite::OptionalExtension::optional(conn.query_row("SELECT done FROM items WHERE id = ?1", [id], |r| r.get(0)))?;
        return Ok(match done {
            None => State::Gone,
            Some(0) => State::Open,
            Some(_) => State::Done,
        });
    }
    Ok(if facts.nudges.iter().any(|n| n.key == f.key) { State::Open } else { State::Gone })
}

/// 让 AI 从候选里挑：(system, user)
pub fn focus_prompt(cands: &[Cand], facts: &Facts, now: NaiveDateTime) -> (String, String) {
    let system = "你是用户的销售助理，每天帮他聚焦一件最重要的事。从候选里挑出今天最该先做的一件：\
优先影响客户、钱（报价、付款、订单、发货）和截止时间的事，拖得越久越要处理，能推动成交的比内部杂事重要。\
只输出 JSON，例如 {\"pick\":2,\"why\":\"GB-LC 等报价 5 天了，再拖客户可能转去别家\"}。\
why 是一句话，30 个字以内，要具体（说出客户代号、截止时间、拖了多久或会有什么后果），像同事提醒一样直接；\
不要名人名言，不要鸡汤和空话，不要表情符号，不要编造候选里没有的信息。"
        .to_string();
    let today = now.date();
    let mut u = format!("现在是 {}（{}）。候选：\n", now.format("%Y-%m-%d %H:%M"), WD[today.weekday().num_days_from_monday() as usize]);
    for (n, c) in cands.iter().enumerate() {
        let when = match (c.kind.as_str(), c.due_at.as_deref().and_then(parse_dt)) {
            ("deadline", Some(d)) => format!("，{} {} 截止", rel_day(d.date(), today), d.format("%H:%M")),
            ("remind", Some(d)) => format!("，原定 {} {}", rel_day(d.date(), today), d.format("%H:%M")),
            _ => String::new(),
        };
        u.push_str(&format!("{}. 「{}」{}（{}）\n", n + 1, c.title, when, c.why));
    }
    u.push_str(&format!(
        "今天一共 {} 件要做，{} 件已过期；本周计划还剩 {} 项没做完；昨天完成了 {} 件。",
        facts.today.len(),
        facts.overdue.len(),
        facts.plan_left,
        facts.done_yesterday
    ));
    (system, u)
}

/// 解析 AI 的回复：第几个候选（从 0 开始）、理由
pub fn parse_pick(text: &str, n: usize) -> Option<(usize, String)> {
    #[derive(Deserialize)]
    struct P {
        pick: serde_json::Value,
        #[serde(default)]
        why: String,
    }
    let s = text.find('{')?;
    let e = text.rfind('}')?;
    let p: P = serde_json::from_str(text.get(s..=e)?).ok()?;
    let k = match p.pick {
        serde_json::Value::Number(x) => x.as_u64()? as usize,
        serde_json::Value::String(x) => x.trim().parse().ok()?,
        _ => return None,
    };
    if k == 0 || k > n {
        return None;
    }
    let why: String = p.why.trim().trim_matches(|c| c == '"' || c == '“' || c == '”').replace("**", "").chars().take(60).collect();
    Some((k - 1, why))
}

// ---------- 周期回顾 ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Period {
    /// week:2026-11-23 / month:2026-11
    pub key: String,
    pub label: String,
    pub start: NaiveDate,
    /// 不含这一天
    pub end: NaiveDate,
}

fn month_start(y: i32, m: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, 1).unwrap()
}

fn next_month(d: NaiveDate) -> NaiveDate {
    if d.month() == 12 {
        month_start(d.year() + 1, 1)
    } else {
        month_start(d.year(), d.month() + 1)
    }
}

pub fn period(key: &str) -> Option<Period> {
    let (k, v) = key.split_once(':')?;
    match k {
        "week" => {
            let mon = crate::plan::monday(NaiveDate::parse_from_str(v, "%Y-%m-%d").ok()?);
            let sun = mon + Duration::days(6);
            let label = if mon.month() == sun.month() {
                format!("{}月{}日–{}日", mon.month(), mon.day(), sun.day())
            } else {
                format!("{}月{}日–{}月{}日", mon.month(), mon.day(), sun.month(), sun.day())
            };
            Some(Period { key: format!("week:{mon}"), label, start: mon, end: mon + Duration::days(7) })
        }
        "month" => {
            let start = NaiveDate::parse_from_str(&format!("{v}-01"), "%Y-%m-%d").ok()?;
            Some(Period { key: format!("month:{}", start.format("%Y-%m")), label: format!("{}年{}月", start.year(), start.month()), start, end: next_month(start) })
        }
        _ => None,
    }
}

impl Period {
    pub fn is_week(&self) -> bool {
        self.key.starts_with("week:")
    }

    /// 往前 / 往后一个周期
    pub fn shift(&self, n: i32) -> Period {
        if self.is_week() {
            period(&format!("week:{}", self.start + Duration::days(7 * n as i64))).unwrap()
        } else {
            let mut d = self.start;
            for _ in 0..n.unsigned_abs() {
                d = if n > 0 { next_month(d) } else { month_start(if d.month() == 1 { d.year() - 1 } else { d.year() }, if d.month() == 1 { 12 } else { d.month() - 1 }) };
            }
            period(&format!("month:{}", d.format("%Y-%m"))).unwrap()
        }
    }

    fn noun(&self) -> &'static str {
        if self.is_week() {
            "周"
        } else {
            "月"
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Share {
    pub name: String,
    /// 记了、完成了、计划里提到的，一共几次
    pub n: i64,
    pub done: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Line {
    pub id: i64,
    pub title: String,
    pub category: String,
    pub at: String,
    /// 拖着的：已经几天；往后推了几次
    pub days: i64,
    pub postponed: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub key: String,
    pub label: String,
    pub prev: String,
    pub next: Option<String>,
    /// 本周 / 上周 / 本月 / 上月，或者空
    pub name: String,
    pub current: bool,
    pub created: i64,
    pub done: i64,
    pub created_prev: i64,
    pub done_prev: i64,
    pub on_time: Option<f64>,
    pub active_days: i64,
    /// 到今天为止这个周期过了几天
    pub days: i64,
    /// 完成最多的那天
    pub busiest: Option<(String, i64)>,
    pub categories: Vec<Share>,
    pub customers: Vec<Share>,
    pub plan_total: i64,
    pub plan_done: i64,
    pub finished: Vec<Line>,
    pub dragging: Vec<Line>,
}

impl Review {
    /// 数据变了没有（变了 AI 总结就提示可以重新写）
    pub fn signature(&self) -> String {
        format!("{}|{}|{}|{}", self.created, self.done, self.plan_total, self.plan_done)
    }
}

fn count(conn: &Connection, sql: &str, a: &str, b: &str) -> rusqlite::Result<i64> {
    conn.query_row(sql, params![a, b], |r| r.get(0))
}

pub fn review(conn: &Connection, p: &Period, now: NaiveDateTime) -> rusqlite::Result<Review> {
    let today = now.date();
    let (s, e) = (fmt_dt(p.start.and_hms_opt(0, 0, 0).unwrap()), fmt_dt(p.end.and_hms_opt(0, 0, 0).unwrap()));
    let pp = p.shift(-1);
    let (ps, pe) = (fmt_dt(pp.start.and_hms_opt(0, 0, 0).unwrap()), s.clone());
    let created_sql = "SELECT COUNT(*) FROM items WHERE created_at >= ?1 AND created_at < ?2";
    let done_sql = "SELECT COUNT(*) FROM items WHERE done = 1 AND done_at >= ?1 AND done_at < ?2";
    let (on_time, timed): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(CASE WHEN (kind = 'deadline' AND done_at <= due_at)
                              OR (kind != 'deadline' AND substr(done_at, 1, 10) <= substr(due_at, 1, 10)) THEN 1 ELSE 0 END), 0),
                COUNT(*)
         FROM items WHERE done = 1 AND kind != 'none' AND due_at IS NOT NULL AND done_at >= ?1 AND done_at < ?2",
        params![s, e],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    // 这个周期里记过或完成过的
    struct T {
        title: String,
        raw: String,
        category: String,
        done_in: bool,
    }
    let mut st = conn.prepare(
        "SELECT title, raw, category, done = 1 AND done_at >= ?1 AND done_at < ?2 FROM items
         WHERE (created_at >= ?1 AND created_at < ?2) OR (done = 1 AND done_at >= ?1 AND done_at < ?2)",
    )?;
    let touched: Vec<T> = st
        .query_map(params![s, e], |r| Ok(T { title: r.get(0)?, raw: r.get(1)?, category: r.get(2)?, done_in: r.get(3)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let mut cats: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    let mut custs: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for t in &touched {
        let c = if t.category.is_empty() { "未分类".to_string() } else { t.category.clone() };
        let v = cats.entry(c).or_default();
        v.0 += 1;
        v.1 += t.done_in as i64;
        for code in codes_of(&format!("{} {}", t.title, t.raw)).into_iter().filter(|c| customer_like(c)) {
            let v = custs.entry(code).or_default();
            v.0 += 1;
            v.1 += t.done_in as i64;
        }
    }

    // 周计划：周期里的那几周
    let (wk0, wk1) = (crate::plan::week_key(p.start), crate::plan::week_key(p.end - Duration::days(1)));
    let mut st = conn.prepare("SELECT text, done FROM plan_lines WHERE deleted = 0 AND week >= ?1 AND week <= ?2")?;
    let lines: Vec<(String, bool)> =
        st.query_map(params![wk0, wk1], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))?.collect::<rusqlite::Result<_>>()?;
    for (text, done) in &lines {
        for code in codes_of(text).into_iter().filter(|c| customer_like(c)) {
            let v = custs.entry(code).or_default();
            v.0 += 1;
            v.1 += *done as i64;
        }
    }
    let shares = |m: BTreeMap<String, (i64, i64)>, k: usize| {
        let mut v: Vec<Share> = m.into_iter().map(|(name, (n, done))| Share { name, n, done }).collect();
        v.sort_by(|a, b| b.n.cmp(&a.n).then(a.name.cmp(&b.name)));
        v.truncate(k);
        v
    };

    // 每天完成几件
    let mut st = conn.prepare(
        "SELECT substr(done_at, 1, 10), COUNT(*) FROM items WHERE done = 1 AND done_at >= ?1 AND done_at < ?2 GROUP BY 1 ORDER BY 2 DESC, 1",
    )?;
    let per_day: Vec<(String, i64)> = st.query_map(params![s, e], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut st = conn.prepare(
        "SELECT COUNT(DISTINCT d) FROM (SELECT substr(created_at, 1, 10) d FROM items WHERE created_at >= ?1 AND created_at < ?2
         UNION SELECT substr(done_at, 1, 10) FROM items WHERE done = 1 AND done_at >= ?1 AND done_at < ?2)",
    )?;
    let active_days: i64 = st.query_row(params![s, e], |r| r.get(0))?;

    let mut st = conn.prepare(
        "SELECT id, title, category, done_at, postponed FROM items WHERE done = 1 AND done_at >= ?1 AND done_at < ?2
         ORDER BY (kind = 'deadline') DESC, done_at DESC LIMIT 40",
    )?;
    let finished: Vec<Line> = st
        .query_map(params![s, e], |r| {
            Ok(Line { id: r.get(0)?, title: r.get(1)?, category: r.get(2)?, at: r.get(3)?, days: 0, postponed: r.get(4)? })
        })?
        .collect::<rusqlite::Result<_>>()?;

    // 一直拖着的：周期结束前就该做、现在还没做的，或者推了好几次的
    // 到今天 0 点还没做的才算拖着（今天刚到点的不算）
    let cut = fmt_dt(p.end.min(today).and_hms_opt(0, 0, 0).unwrap());
    let mut st = conn.prepare(
        "SELECT id, title, category, COALESCE(due_at, created_at), postponed FROM items
         WHERE done = 0 AND created_at < ?2 AND ((kind != 'none' AND due_at < ?1) OR postponed >= 2)
         ORDER BY postponed DESC, due_at ASC LIMIT 6",
    )?;
    let nows = fmt_dt(now);
    let dragging: Vec<Line> = st
        .query_map(params![cut, nows], |r| {
            let at: String = r.get(3)?;
            let days = parse_dt(&at).map(|d| (today - d.date()).num_days().max(0)).unwrap_or(0);
            Ok(Line { id: r.get(0)?, title: r.get(1)?, category: r.get(2)?, at, days, postponed: r.get(4)? })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let current = p.start <= today && today < p.end;
    let next = p.shift(1);
    let this = if p.is_week() { period(&format!("week:{today}")) } else { period(&format!("month:{}", today.format("%Y-%m"))) }.unwrap();
    let name = if this.key == p.key {
        format!("本{}", p.noun())
    } else if this.shift(-1).key == p.key {
        format!("上{}", p.noun())
    } else {
        String::new()
    };
    let days = if current { (today - p.start).num_days() + 1 } else { (p.end - p.start).num_days() };
    Ok(Review {
        key: p.key.clone(),
        label: p.label.clone(),
        prev: pp.key.clone(),
        next: (next.start <= today).then_some(next.key),
        name,
        current,
        created: count(conn, created_sql, &s, &e)?,
        done: count(conn, done_sql, &s, &e)?,
        created_prev: count(conn, created_sql, &ps, &pe)?,
        done_prev: count(conn, done_sql, &ps, &pe)?,
        on_time: (timed > 0).then(|| on_time as f64 / timed as f64),
        active_days,
        days,
        busiest: per_day.into_iter().next(),
        categories: shares(cats, 6),
        customers: shares(custs, 6),
        plan_total: lines.len() as i64,
        plan_done: lines.iter().filter(|l| l.1).count() as i64,
        finished,
        dragging,
    })
}

fn md(s: &str) -> String {
    NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d")
        .map(|d| format!("{}月{}日（{}）", d.month(), d.day(), WD[d.weekday().num_days_from_monday() as usize]))
        .unwrap_or_default()
}

fn the(r: &Review) -> String {
    if r.name.is_empty() {
        r.label.clone()
    } else {
        r.name.clone()
    }
}

/// 没有 AI 时的总结
pub fn local_summary(r: &Review) -> String {
    let unit = if r.key.starts_with("week:") { "周" } else { "月" };
    if r.created == 0 && r.done == 0 && r.plan_total == 0 {
        return format!("{}还没有记录。", the(r));
    }
    let mut parts: Vec<String> = Vec::new();
    let diff = r.done - r.done_prev;
    let cmp = if r.done_prev == 0 && r.created_prev == 0 {
        String::new()
    } else if diff > 0 {
        format!("，比上{unit}多 {diff} 件")
    } else if diff < 0 {
        format!("，比上{unit}少 {} 件", -diff)
    } else {
        format!("，和上{unit}一样")
    };
    parts.push(format!("{}记了 {} 条，完成 {} 件{cmp}", the(r), r.created, r.done));
    if let Some(rate) = r.on_time {
        parts.push(format!("按时完成 {}%", (rate * 100.0).round()));
    }
    let cats: Vec<&Share> = r.categories.iter().filter(|c| c.name != "未分类").take(2).collect();
    if !cats.is_empty() {
        parts.push(format!("时间主要花在{}", cats.iter().map(|c| format!("「{}」", c.name)).collect::<Vec<_>>().join("和")));
    }
    if let Some(c) = r.customers.first() {
        parts.push(format!("打交道最多的客户是 {}（{} 次）", c.name, c.n));
    }
    if r.plan_total > 0 {
        parts.push(format!("周计划完成 {}/{}", r.plan_done, r.plan_total));
    }
    if let Some(d) = r.dragging.first() {
        parts.push(if d.postponed >= 2 { format!("「{}」推了 {} 次还没做", d.title, d.postponed) } else { format!("「{}」还拖着", d.title) });
    }
    format!("{}。", parts.join("；"))
}

/// 让 AI 写回顾总结：(system, user)
pub fn review_prompt(r: &Review) -> (String, String) {
    let unit = if r.key.starts_with("week:") { "周" } else { "月" };
    let system = format!(
        "你是用户的销售助理，帮他做{unit}度回顾。根据数据写一段总结，3 到 5 句话，200 个字以内：\
先说这{unit}做成了什么（挑重要的，提到客户代号），再说时间主要花在哪些客户和事情上，\
然后指出拖着没做的或者被冷落的客户，最后给下{unit}一个最该聚焦的具体建议。\
语气像同事直接说话；只根据给出的数据，不要编造；客户代号和单号原样保留；\
不要名人名言和空话，不要 Markdown、列表或表情符号；直接输出正文。"
    );
    let mut u = format!(
        "{}（{}）：记了 {} 条，完成 {} 件；上{unit}记了 {} 条，完成 {} 件。有记录的天数 {}/{}。\n",
        the(r),
        r.label,
        r.created,
        r.done,
        r.created_prev,
        r.done_prev,
        r.active_days,
        r.days
    );
    if let Some(rate) = r.on_time {
        u.push_str(&format!("有时间的待办按时完成 {}%。\n", (rate * 100.0).round()));
    }
    if let Some((d, n)) = &r.busiest {
        u.push_str(&format!("完成最多的一天：{}，{} 件。\n", md(d), n));
    }
    if !r.categories.is_empty() {
        u.push_str("按分类（记了/完成）：");
        u.push_str(&r.categories.iter().map(|c| format!("{} {}/{}", c.name, c.n, c.done)).collect::<Vec<_>>().join("，"));
        u.push('\n');
    }
    if !r.customers.is_empty() {
        u.push_str("按客户（提到几次/完成几件）：");
        u.push_str(&r.customers.iter().map(|c| format!("{} {}/{}", c.name, c.n, c.done)).collect::<Vec<_>>().join("，"));
        u.push('\n');
    }
    if r.plan_total > 0 {
        u.push_str(&format!("周计划：{} 项，划掉 {} 项。\n", r.plan_total, r.plan_done));
    }
    if !r.finished.is_empty() {
        u.push_str("完成的事：");
        u.push_str(&r.finished.iter().take(25).map(|l| format!("「{}」", l.title)).collect::<Vec<_>>().join(""));
        u.push('\n');
    }
    if !r.dragging.is_empty() {
        u.push_str("还拖着的：");
        u.push_str(
            &r.dragging
                .iter()
                .map(|l| if l.postponed >= 2 { format!("「{}」（推了 {} 次）", l.title, l.postponed) } else { format!("「{}」（{} 天）", l.title, l.days) })
                .collect::<Vec<_>>()
                .join(""),
        );
        u.push('\n');
    }
    (system, u)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub text: String,
    pub at: String,
    pub sig: String,
}

pub fn summary_key(period: &str) -> String {
    format!("review:{period}")
}

pub fn load_summary(conn: &Connection, period: &str) -> Option<Summary> {
    kv_get(conn, &summary_key(period)).ok().flatten().and_then(|v| serde_json::from_str(&v).ok())
}

pub fn save_summary(conn: &Connection, period: &str, s: &Summary) -> rusqlite::Result<()> {
    kv_set(conn, &summary_key(period), &serde_json::to_string(s).unwrap_or_default())
}

pub fn clean_summary(text: &str) -> Option<String> {
    let t: String = text
        .trim()
        .trim_matches(|c| c == '"' || c == '“' || c == '”' || c == '`')
        .replace("**", "")
        .replace('#', "")
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("");
    (t.chars().count() >= 8).then(|| t.chars().take(400).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::timeparse::{parse, plan};

    fn setup() -> (Connection, NaiveDateTime) {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        (c, parse_dt("2026-12-01 10:00").unwrap())
    }

    fn add(c: &Connection, raw: &str, at: NaiveDateTime) -> i64 {
        let p = plan(&parse(raw, at), at);
        db::insert(c, raw, raw, &p, at).unwrap()
    }

    #[test]
    fn focus_prefers_deadlines_and_money() {
        let (c, t) = setup();
        let earlier = t - Duration::days(3);
        let a = add(&c, "今天下午 5 点前给 GB-LC 报价", t);
        let _b = add(&c, "今天下午 3 点整理桌面", t);
        let d = add(&c, "11月25日前交 IL-SLA 发票", earlier - Duration::days(7));
        let facts = crate::assist::facts(&c, t, 7).unwrap();
        let cands = candidates(&c, &facts, t, &[]).unwrap();
        // 过期的截止排最前，然后是今天截止的报价
        assert_eq!(cands[0].item_id, Some(d), "{cands:?}");
        assert!(cands[0].why.contains("截止已经过了"), "{}", cands[0].why);
        assert_eq!(cands[1].item_id, Some(a));
        assert!(cands[1].why.contains("17:00"), "{cands:?}");
        // 换一件：排除掉以后
        let cands = candidates(&c, &facts, t, &[format!("item:{d}")]).unwrap();
        assert_eq!(cands[0].item_id, Some(a));
        // 做完了
        let f = Focus::from_cand(&cands[0], t, None);
        assert_eq!(state(&c, &f, &facts).unwrap(), State::Open);
        db::complete(&c, a, t).unwrap();
        assert_eq!(state(&c, &f, &facts).unwrap(), State::Done);
        save(&c, t.date(), &f).unwrap();
        assert_eq!(load(&c, t.date()), Some(f));
    }

    #[test]
    fn parses_ai_pick() {
        assert_eq!(parse_pick("```json\n{\"pick\": 2, \"why\": \"“GB-LC 等了 5 天”\"}\n```", 3), Some((1, "GB-LC 等了 5 天".into())));
        assert_eq!(parse_pick("{\"pick\":\"1\",\"why\":\"x\"}", 3), Some((0, "x".into())));
        assert_eq!(parse_pick("{\"pick\":9}", 3), None);
        assert_eq!(parse_pick("不知道", 3), None);
    }

    #[test]
    fn periods() {
        let w = period("week:2026-12-02").unwrap();
        assert_eq!(w.key, "week:2026-11-30");
        assert_eq!(w.label, "11月30日–12月6日");
        assert_eq!(w.shift(-1).key, "week:2026-11-23");
        let m = period("month:2026-12").unwrap();
        assert_eq!(m.end, NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        assert_eq!(m.shift(1).key, "month:2027-01");
        assert_eq!(period("month:2026-01").unwrap().shift(-1).key, "month:2025-12");
        assert_eq!(period("x:1"), None);
    }

    #[test]
    fn month_review_counts() {
        let (c, t) = setup();
        let nov = parse_dt("2026-11-10 09:00").unwrap();
        let a = add(&c, "给 GB-LC 报价", nov);
        add(&c, "GB-LC 跟进样品", nov);
        add(&c, "IL-SLA 对账", nov);
        db::complete(&c, a, nov + Duration::hours(3)).unwrap();
        add(&c, "下个月的事", t);
        crate::plan::add(&c, "2026-11-09", "客户跟进", &["GB-LC 报价".into()], None, nov).unwrap();
        let r = review(&c, &period("month:2026-11").unwrap(), t).unwrap();
        assert_eq!((r.created, r.done), (3, 1));
        assert_eq!(r.name, "上月");
        assert_eq!(r.customers[0].name, "GB-LC");
        assert_eq!(r.customers[0].n, 3);
        assert_eq!(r.plan_total, 1);
        assert_eq!(r.finished.len(), 1);
        assert_eq!(r.next.as_deref(), Some("month:2026-12"));
        let s = local_summary(&r);
        assert!(s.starts_with("上月记了 3 条，完成 1 件"), "{s}");
        assert!(s.contains("GB-LC"));
        let (_, u) = review_prompt(&r);
        assert!(u.contains("GB-LC 3/1"), "{u}");
        let r = review(&c, &period("month:2026-12").unwrap(), t).unwrap();
        assert!(r.current && r.next.is_none());
        assert_eq!(r.name, "本月");
    }
}
