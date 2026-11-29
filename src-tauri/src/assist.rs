//! AI 助手：每日简报、拖延提醒（客户多天没动静、待办反复往后推、过期很久）、AI 起草周计划。
//! 先用本地规则把事实算出来（今天要做什么、哪些过期、哪个客户多久没动静），有 AI 时再让 AI 写成人话；
//! 没设置 AI 或者调不通，就用本地拼好的句子和本地挑的计划，照样能用。

use crate::plan;
use crate::timeparse::{fmt_dt, parse_dt};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// 简单的键值表：简报内容、简报弹没弹过、哪些提醒用户点了「先不管」。
pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

pub fn kv_get(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()
}

pub fn kv_set(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub(crate) const WD: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

fn code_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z0-9]+(?:-[A-Za-z0-9]+)+").unwrap())
}

/// 一句话里的客户代号、单号（如 IL-SLA、L-SLA-261126-FT），统一成大写、去重。日期（纯数字）不算。
pub fn codes_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in code_re().find_iter(text) {
        let c = m.as_str().to_uppercase();
        if c.len() >= 4 && c.chars().any(|ch| ch.is_ascii_alphabetic()) && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// 像客户代号（GB-LC、IL-SLA）而不是单号（带数字的一般是订单号，发完货就结束了）
fn customer_like(code: &str) -> bool {
    !code.chars().any(|c| c.is_ascii_digit())
}

fn days_between(a: NaiveDate, b: NaiveDate) -> i64 {
    (b - a).num_days()
}

/// 过期了几天（按实际过去的时间算，和列表里「已过 N 天」一致）
fn late_days(due: NaiveDateTime, now: NaiveDateTime) -> i64 {
    (now - due).num_days()
}

// ---------- 读数据 ----------

#[derive(Debug, Clone)]
struct Row {
    id: i64,
    title: String,
    kind: String,
    due: Option<NaiveDateTime>,
    done: bool,
    done_at: Option<NaiveDateTime>,
    created: NaiveDateTime,
    pinned: bool,
    postponed: i64,
    codes: Vec<String>,
}

/// 没完成的，加上最近 120 天记过或完成过的
fn load_items(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<Row>> {
    let since = fmt_dt(now - Duration::days(120));
    let mut st = conn.prepare(
        "SELECT id, title, raw, kind, due_at, done, done_at, created_at, pinned, postponed FROM items
         WHERE done = 0 OR created_at >= ?1 OR done_at >= ?1",
    )?;
    let rows = st.query_map([since], |r| {
        let title: String = r.get(1)?;
        let raw: String = r.get(2)?;
        let created: String = r.get(7)?;
        Ok(Row {
            id: r.get(0)?,
            codes: codes_of(&format!("{title} {raw}")),
            title,
            kind: r.get(3)?,
            due: r.get::<_, Option<String>>(4)?.as_deref().and_then(parse_dt),
            done: r.get::<_, i64>(5)? != 0,
            done_at: r.get::<_, Option<String>>(6)?.as_deref().and_then(parse_dt),
            created: parse_dt(&created).unwrap_or_default(),
            pinned: r.get::<_, i64>(8)? != 0,
            postponed: r.get(9)?,
        })
    })?;
    rows.collect()
}

#[derive(Debug, Clone)]
struct PlanRow {
    week: String,
    section: String,
    text: String,
    done: bool,
    done_at: Option<NaiveDateTime>,
    created: NaiveDateTime,
    carried: bool,
    codes: Vec<String>,
}

fn load_plan(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<PlanRow>> {
    let since = plan::week_key(now.date() - Duration::days(120));
    let mut st = conn.prepare(
        "SELECT week, section, text, done, done_at, created_at, carried_from FROM plan_lines
         WHERE deleted = 0 AND week >= ?1 ORDER BY week, pos, id",
    )?;
    let rows = st.query_map([since], |r| {
        let text: String = r.get(2)?;
        let created: String = r.get(5)?;
        Ok(PlanRow {
            week: r.get(0)?,
            section: r.get(1)?,
            codes: codes_of(&text),
            text,
            done: r.get::<_, i64>(3)? != 0,
            done_at: r.get::<_, Option<String>>(4)?.as_deref().and_then(parse_dt),
            created: parse_dt(&created).unwrap_or_default(),
            carried: r.get::<_, Option<i64>>(6)?.is_some(),
        })
    })?;
    rows.collect()
}

// ---------- 拖延提醒 ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Nudge {
    /// code:IL-SLA 或 item:12，用来记「先不管」
    pub key: String,
    /// code 客户多天没动静 / postponed 待办反复往后推 / overdue 过期很久
    pub kind: String,
    pub code: String,
    pub item_id: Option<i64>,
    /// 相关的一条待办（或计划里的一行）
    pub title: String,
    /// 多少天没动静 / 过期多少天
    pub days: i64,
    /// 往后推了几次
    pub times: i64,
}

/// 过期超过几天算「过期很久」
const OVERDUE_DAYS: i64 = 3;
/// 往后推了几次算「反复往后推」
const POSTPONE_TIMES: i64 = 3;

fn dismissed(conn: &Connection, key: &str, now: NaiveDateTime) -> bool {
    kv_get(conn, &format!("nudge:{key}"))
        .ok()
        .flatten()
        .and_then(|v| parse_dt(&v))
        .map(|until| until > now)
        .unwrap_or(false)
}

/// 「先不管」：这段时间里不再提醒
pub fn dismiss(conn: &Connection, key: &str, until: NaiveDateTime) -> rusqlite::Result<()> {
    kv_set(conn, &format!("nudge:{key}"), &fmt_dt(until))
}

#[cfg(test)]
pub fn nudges(conn: &Connection, now: NaiveDateTime, stale_days: i64) -> rusqlite::Result<Vec<Nudge>> {
    let items = load_items(conn, now)?;
    let lines = load_plan(conn, now)?;
    Ok(nudges_from(conn, &items, &lines, now, stale_days))
}

fn nudges_from(conn: &Connection, items: &[Row], lines: &[PlanRow], now: NaiveDateTime, stale_days: i64) -> Vec<Nudge> {
    let today = now.date();
    let mut out = Vec::new();

    // 1. 过期很久的
    let mut overdue: Vec<&Row> = items
        .iter()
        .filter(|i| !i.done && i.kind != "none" && i.postponed < POSTPONE_TIMES)
        .filter(|i| i.due.map(|d| late_days(d, now) >= OVERDUE_DAYS).unwrap_or(false))
        .collect();
    overdue.sort_by_key(|i| i.due);
    for i in overdue {
        let key = format!("item:{}", i.id);
        if !dismissed(conn, &key, now) {
            let days = late_days(i.due.unwrap(), now);
            out.push(Nudge { key, kind: "overdue".into(), code: String::new(), item_id: Some(i.id), title: i.title.clone(), days, times: i.postponed });
        }
    }

    // 2. 反复往后推的
    let mut post: Vec<&Row> = items.iter().filter(|i| !i.done && i.kind != "none" && i.postponed >= POSTPONE_TIMES).collect();
    post.sort_by_key(|i| std::cmp::Reverse(i.postponed));
    for i in post {
        let key = format!("item:{}", i.id);
        if !dismissed(conn, &key, now) {
            out.push(Nudge {
                key,
                kind: "postponed".into(),
                code: String::new(),
                item_id: Some(i.id),
                title: i.title.clone(),
                days: days_between(i.created.date(), today),
                times: i.postponed,
            });
        }
    }

    // 3. 客户多天没动静：本周计划里还没做完的、「稍后处理」里提到的，以及最近两个月常打交道的客户
    let week = plan::week_key(today);
    let mut cands: Vec<String> = Vec::new();
    let mut add = |c: &String| {
        if !cands.contains(c) {
            cands.push(c.clone());
        }
    };
    for l in lines.iter().filter(|l| l.week == week && !l.done) {
        l.codes.iter().for_each(&mut add);
    }
    for i in items.iter().filter(|i| !i.done && i.kind == "none") {
        i.codes.iter().for_each(&mut add);
    }
    let mut freq: BTreeMap<&String, i64> = BTreeMap::new();
    for i in items.iter().filter(|i| days_between(i.created.date(), today) <= 60) {
        for c in i.codes.iter().filter(|c| customer_like(c)) {
            *freq.entry(c).or_default() += 1;
        }
    }
    for (c, n) in freq {
        if n >= 2 {
            add(c);
        }
    }
    let mut stale: Vec<Nudge> = Vec::new();
    for code in cands {
        // 已经排了时间的（今天、以后，或者已经过期在上面提醒了）就不算没动静
        if items.iter().any(|i| !i.done && i.kind != "none" && i.codes.contains(&code)) {
            continue;
        }
        let mut last: Option<NaiveDateTime> = None;
        let mut title = String::new();
        let mut bump = |t: Option<NaiveDateTime>| {
            if let Some(t) = t {
                if last.map(|l| t > l).unwrap_or(true) {
                    last = Some(t);
                }
            }
        };
        for i in items.iter().filter(|i| i.codes.contains(&code)) {
            bump(Some(i.created));
            bump(i.done_at);
        }
        for l in lines.iter().filter(|l| l.codes.contains(&code)) {
            bump(l.done_at);
            if !l.carried {
                bump(Some(l.created));
            }
        }
        if let Some(i) = items.iter().filter(|i| i.codes.contains(&code)).max_by_key(|i| i.created) {
            title = i.title.clone();
        } else if let Some(l) = lines.iter().rev().find(|l| l.codes.contains(&code)) {
            title = l.text.clone();
        }
        let Some(last) = last else { continue };
        let days = days_between(last.date(), today);
        let key = format!("code:{code}");
        if days >= stale_days.max(1) && !dismissed(conn, &key, now) {
            stale.push(Nudge { key, kind: "code".into(), code, item_id: None, title, days, times: 0 });
        }
    }
    stale.sort_by_key(|n| std::cmp::Reverse(n.days));
    out.extend(stale.into_iter().take(4));
    out.truncate(6);
    out
}

// ---------- 每日简报 ----------

#[derive(Debug, Clone, Serialize)]
pub struct BriefItem {
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub due_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Facts {
    pub day: String,
    /// 今天要做的（今天的时间，加上置顶的）
    pub today: Vec<BriefItem>,
    /// 以前的日子就该做、还没做的（最久的在前）
    pub overdue: Vec<BriefItem>,
    /// 明天、后天截止的
    pub soon: Vec<BriefItem>,
    pub nudges: Vec<Nudge>,
    pub plan_total: i64,
    pub plan_left: i64,
    pub done_yesterday: i64,
}

impl Facts {
    /// 简报说到的事有没有变（今天要做的、过期的、要跟进的换了没有），变了简报就该重写
    pub fn signature(&self) -> String {
        let ids = |l: &[BriefItem]| l.iter().map(|i| i.id.to_string()).collect::<Vec<_>>().join(",");
        let nk = self.nudges.iter().map(|n| n.key.as_str()).collect::<Vec<_>>().join(",");
        format!("{}|{}|{}|{}|{}", ids(&self.today), ids(&self.overdue), ids(&self.soon), nk, self.plan_total)
    }

    /// 有没有值得一大早弹出来说的
    pub fn worth_telling(&self) -> bool {
        !self.today.is_empty() || !self.overdue.is_empty() || !self.soon.is_empty() || !self.nudges.is_empty()
    }
}

fn bi(i: &Row) -> BriefItem {
    BriefItem { id: i.id, title: i.title.clone(), kind: i.kind.clone(), due_at: i.due.map(fmt_dt) }
}

pub fn facts(conn: &Connection, now: NaiveDateTime, stale_days: i64) -> rusqlite::Result<Facts> {
    let items = load_items(conn, now)?;
    let lines = load_plan(conn, now)?;
    let today = now.date();
    let open: Vec<&Row> = items.iter().filter(|i| !i.done).collect();
    let mut t: Vec<&Row> = open
        .iter()
        .copied()
        .filter(|i| i.pinned || (i.kind != "none" && i.due.map(|d| d.date() == today).unwrap_or(false)))
        .collect();
    t.sort_by_key(|i| (!i.pinned, i.due));
    let mut o: Vec<&Row> = open
        .iter()
        .copied()
        .filter(|i| !i.pinned && i.kind != "none" && i.due.map(|d| d.date() < today).unwrap_or(false))
        .collect();
    o.sort_by_key(|i| i.due);
    let mut s: Vec<&Row> = open
        .iter()
        .copied()
        .filter(|i| {
            !i.pinned && i.kind == "deadline" && i.due.map(|d| (1..=2).contains(&days_between(today, d.date()))).unwrap_or(false)
        })
        .collect();
    s.sort_by_key(|i| i.due);
    let week = plan::week_key(today);
    let wl: Vec<&PlanRow> = lines.iter().filter(|l| l.week == week).collect();
    let yday = today - Duration::days(1);
    Ok(Facts {
        day: today.format("%Y-%m-%d").to_string(),
        today: t.into_iter().map(bi).collect(),
        overdue: o.into_iter().map(bi).collect(),
        soon: s.into_iter().map(bi).collect(),
        nudges: nudges_from(conn, &items, &lines, now, stale_days),
        plan_total: wl.len() as i64,
        plan_left: wl.iter().filter(|l| !l.done).count() as i64,
        done_yesterday: items.iter().filter(|i| i.done_at.map(|d| d.date() == yday).unwrap_or(false)).count() as i64,
    })
}

fn hm(s: &Option<String>) -> String {
    s.as_deref().and_then(parse_dt).map(|d| d.format("%H:%M").to_string()).unwrap_or_default()
}

pub(crate) fn rel_day(d: NaiveDate, today: NaiveDate) -> String {
    match days_between(today, d) {
        0 => "今天".into(),
        1 => "明天".into(),
        2 => "后天".into(),
        n if n > 0 && n < 7 => WD[d.weekday().num_days_from_monday() as usize].into(),
        _ => format!("{}月{}日", d.month(), d.day()),
    }
}

fn quote(titles: &[&str]) -> String {
    titles.iter().map(|t| format!("「{t}」")).collect::<Vec<_>>().join("")
}

/// 没有 AI 时的简报：把事实拼成一两句短话（细节在下面的提醒里）
pub fn local_text(f: &Facts, now: NaiveDateTime) -> String {
    let today = now.date();
    let mut parts: Vec<String> = Vec::new();
    if f.today.is_empty() {
        if f.overdue.is_empty() {
            parts.push("今天没有排定的事".into());
        }
    } else if let Some(d) = f.today.iter().find(|i| i.kind == "deadline") {
        parts.push(format!("今天 {} 件事，「{}」{} 前要完成", f.today.len(), d.title, hm(&d.due_at)));
    } else {
        let names: Vec<&str> = f.today.iter().take(2).map(|i| i.title.as_str()).collect();
        parts.push(format!("今天 {} 件事：{}{}", f.today.len(), quote(&names), if f.today.len() > 2 { "等" } else { "" }));
    }
    if let Some(first) = f.overdue.first() {
        if f.overdue.len() == 1 {
            let days = first.due_at.as_deref().and_then(parse_dt).map(|d| late_days(d, now)).unwrap_or(0);
            let late = if days >= 1 { format!("已过期 {days} 天") } else { "已经过期".to_string() };
            parts.push(format!("「{}」{late}", first.title));
        } else {
            parts.push(format!("{} 件已过期", f.overdue.len()));
        }
    }
    if let Some(s) = f.soon.first() {
        let d = s.due_at.as_deref().and_then(parse_dt).map(|d| rel_day(d.date(), today)).unwrap_or_default();
        parts.push(format!("「{}」{}截止", s.title, d));
    }
    if let Some(n) = f.nudges.iter().find(|n| n.kind != "overdue") {
        parts.push(match n.kind.as_str() {
            "code" => format!("{} {} 天没动静了", n.code, n.days),
            _ => format!("「{}」推了 {} 次", n.title, n.times),
        });
    }
    if today.weekday().num_days_from_monday() == 0 && f.plan_total == 0 {
        parts.push("记得列本周计划".into());
    }
    let hello = if now.hour() < 12 { "早上好！" } else { "" };
    format!("{hello}{}。", parts.join("；"))
}

fn item_line(i: &BriefItem, today: NaiveDate) -> String {
    let due = i.due_at.as_deref().and_then(parse_dt);
    let when = match (i.kind.as_str(), due) {
        ("none", _) | (_, None) => "不定时间".to_string(),
        ("deadline", Some(d)) => format!("{} {} 前截止", rel_day(d.date(), today), d.format("%H:%M")),
        (_, Some(d)) => format!("{} {} 提醒", rel_day(d.date(), today), d.format("%H:%M")),
    };
    format!("- 「{}」{}", i.title, when)
}

/// 让 AI 写简报的提示词：(system, user)
pub fn brief_prompt(f: &Facts, now: NaiveDateTime) -> (String, String) {
    let system = "你是一位贴心的销售助理。根据用户今天的待办情况，写一段今日简报。\n\
要求：1 到 3 句话，总共不超过 90 个字；先说最要紧的（今天截止的、已经过期的、客户很久没跟进的），再说其他；\
客户代号和单号原样保留；只根据给出的信息，不要编造；不要用 Markdown、列表或表情符号；直接输出简报正文。"
        .to_string();
    let today = now.date();
    let mut u = format!(
        "现在是 {}（{}）。\n",
        now.format("%Y-%m-%d %H:%M"),
        WD[today.weekday().num_days_from_monday() as usize]
    );
    let sec = |u: &mut String, name: &str, list: &[BriefItem]| {
        if !list.is_empty() {
            u.push_str(&format!("{name}（{} 件）：\n", list.len()));
            for i in list.iter().take(12) {
                u.push_str(&item_line(i, today));
                u.push('\n');
            }
        }
    };
    if f.today.is_empty() {
        u.push_str("今天没有排定时间的待办。\n");
    }
    sec(&mut u, "今天要做", &f.today);
    sec(&mut u, "已经过期", &f.overdue);
    sec(&mut u, "明后天截止", &f.soon);
    if !f.nudges.is_empty() {
        u.push_str("需要跟进：\n");
        for n in &f.nudges {
            u.push_str(&match n.kind.as_str() {
                "code" => format!("- 客户 {}：已经 {} 天没有新动静（最近一条：{}）\n", n.code, n.days, n.title),
                "postponed" => format!("- 「{}」已经往后推了 {} 次\n", n.title, n.times),
                _ => format!("- 「{}」已经过期 {} 天\n", n.title, n.days),
            });
        }
    }
    if f.plan_total > 0 {
        u.push_str(&format!("本周计划：共 {} 项，还剩 {} 项没做完。\n", f.plan_total, f.plan_left));
    } else if today.weekday().num_days_from_monday() == 0 {
        u.push_str("本周计划还没写。\n");
    }
    u.push_str(&format!("昨天完成了 {} 件。", f.done_yesterday));
    (system, u)
}

/// AI 写的简报：去掉引号、Markdown，太长的截断
pub fn clean_brief(text: &str) -> Option<String> {
    let t: String = text
        .trim()
        .trim_matches(|c| c == '"' || c == '“' || c == '”' || c == '`')
        .replace("**", "")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("");
    if t.chars().count() < 4 {
        return None;
    }
    Some(t.chars().take(200).collect())
}

// ---------- AI 起草周计划 ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Suggestion {
    pub section: String,
    pub text: String,
    #[serde(default)]
    pub why: String,
}

/// 按文字猜放进哪一栏（默认的四栏能猜准，自己改过名的放第一栏）
pub fn guess_section(text: &str, sections: &[String]) -> String {
    let rules: [(&[&str], &[&str]); 3] = [
        (&["付款", "收款", "回款"], &["付款", "尾款", "回款", "预付", "收款", "打款", "发票", "账期", "定金"]),
        (&["发货", "交付", "物流"], &["发货", "交期", "到货", "物流", "出货", "交货", "备货", "送货", "签收"]),
        (&["开发", "激活", "新客"], &["新客户", "开发", "拜访", "激活", "潜在", "介绍", "展会"]),
    ];
    for (hints, words) in rules {
        if let Some(sec) = sections.iter().find(|s| hints.iter().any(|h| s.contains(h))) {
            if words.iter().any(|w| text.contains(w)) {
                return sec.clone();
            }
        }
    }
    sections
        .iter()
        .find(|s| s.contains("跟进") || s.contains("重点"))
        .or(sections.first())
        .cloned()
        .unwrap_or_default()
}

fn week_bounds(week: &str) -> (NaiveDate, NaiveDate) {
    let mon = NaiveDate::parse_from_str(week, "%Y-%m-%d").unwrap_or_default();
    (mon, mon + Duration::days(7))
}

fn covered(existing: &[&PlanRow], text: &str, codes: &[String]) -> bool {
    let t = text.trim().to_lowercase();
    existing.iter().any(|l| l.text.trim().to_lowercase() == t || codes.iter().any(|c| l.codes.contains(c)))
}

/// 不用 AI，按本地规则挑：这周要做的待办、过期的、「稍后处理」里提到客户的、很久没跟进的客户
pub fn draft_local(conn: &Connection, week: &str, sections: &[String], now: NaiveDateTime, stale_days: i64) -> rusqlite::Result<Vec<Suggestion>> {
    let items = load_items(conn, now)?;
    let lines = load_plan(conn, now)?;
    let (_, end) = week_bounds(week);
    let today = now.date();
    let existing: Vec<&PlanRow> = lines.iter().filter(|l| l.week == week).collect();
    let mut out: Vec<Suggestion> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    let mut push = |out: &mut Vec<Suggestion>, text: &str, codes: &[String], why: String| {
        if out.len() >= 12 || covered(&existing, text, codes) || codes.iter().any(|c| used.contains(c)) {
            return;
        }
        if out.iter().any(|s| s.text == text) {
            return;
        }
        used.extend(codes.iter().cloned());
        out.push(Suggestion { section: guess_section(text, sections), text: text.to_string(), why });
    };
    let mut open: Vec<&Row> = items.iter().filter(|i| !i.done && i.kind != "none").collect();
    open.sort_by_key(|i| i.due);
    for i in open {
        let Some(d) = i.due else { continue };
        if d.date() >= end {
            continue;
        }
        let why = if d.date() < today {
            format!("已过期 {} 天", late_days(d, now).max(1))
        } else if i.kind == "deadline" {
            format!("{}前截止", WD[d.weekday().num_days_from_monday() as usize])
        } else {
            format!("{}要做", WD[d.weekday().num_days_from_monday() as usize])
        };
        push(&mut out, &i.title, &i.codes, why);
    }
    for n in nudges_from(conn, &items, &lines, now, stale_days).iter().filter(|n| n.kind == "code") {
        push(&mut out, &format!("跟进 {}", n.code), std::slice::from_ref(&n.code), format!("{} 天没动静", n.days));
    }
    for i in items.iter().filter(|i| !i.done && i.kind == "none" && !i.codes.is_empty() && days_between(i.created.date(), today) <= 14) {
        push(&mut out, &i.title, &i.codes, "稍后处理里的".into());
    }
    Ok(out)
}

/// 让 AI 起草周计划的提示词：(system, user)
pub fn draft_prompt(conn: &Connection, week: &str, sections: &[String], now: NaiveDateTime, stale_days: i64) -> rusqlite::Result<(String, String)> {
    let items = load_items(conn, now)?;
    let lines = load_plan(conn, now)?;
    let (mon, end) = week_bounds(week);
    let today = now.date();
    let system = format!(
        "你是销售助理，帮用户起草一周的工作计划。周计划分成这几栏：{secs}。根据用户给的信息，挑出这周值得放进计划的事，每件事一行。\n\n\
规则：\n\
1. 只输出一个 JSON 对象，格式：{{\"lines\":[{{\"section\":\"栏目名\",\"text\":\"这一行写什么\",\"why\":\"为什么\"}}]}}，不要输出其他文字。\n\
2. section 必须是上面几栏之一。\n\
3. text 要简短，30 字以内；有客户代号或单号的放在最前面，代号和单号必须原样保留。\n\
4. why 10 字以内，说明为什么放进来，比如「周三要发货」「上周没做完」「12 天没跟进」。\n\
5. 这周计划里已经有的不要重复。\n\
6. 一共 3 到 12 行，宁缺毋滥；只根据给出的信息，不要编造客户或事情。",
        secs = sections.join("、")
    );
    let mut u = format!(
        "要起草的这一周：{} 到 {}。现在是 {}（{}）。\n\n",
        mon.format("%Y-%m-%d"),
        (end - Duration::days(1)).format("%Y-%m-%d"),
        now.format("%Y-%m-%d %H:%M"),
        WD[today.weekday().num_days_from_monday() as usize]
    );
    let this: Vec<&PlanRow> = lines.iter().filter(|l| l.week == week).collect();
    u.push_str("这周计划里已经有：\n");
    if this.is_empty() {
        u.push_str("（还没有）\n");
    }
    for l in &this {
        u.push_str(&format!("- [{}] {}{}\n", l.section, l.text, if l.done { "（已完成）" } else { "" }));
    }
    let prev = plan::week_key(mon - Duration::days(7));
    let last: Vec<&PlanRow> = lines.iter().filter(|l| l.week == prev).collect();
    if !last.is_empty() {
        u.push_str("\n上一周的计划：\n");
        for l in &last {
            u.push_str(&format!("- [{}] {}（{}）\n", l.section, l.text, if l.done { "完成了" } else { "没做完" }));
        }
    }
    let mut open: Vec<&Row> = items.iter().filter(|i| !i.done).collect();
    open.sort_by_key(|i| (i.due.is_none(), i.due));
    if !open.is_empty() {
        u.push_str("\n没完成的待办：\n");
        for i in open.iter().take(40) {
            let line = item_line(&bi(i), today);
            let late = i.due.filter(|d| d.date() < today).map(|d| format!("，已过期 {} 天", late_days(d, now).max(1)));
            u.push_str(&format!("{line}{}\n", late.unwrap_or_default()));
        }
    }
    let mut recent: Vec<&Row> = items.iter().filter(|i| days_between(i.created.date(), today) <= 14).collect();
    recent.sort_by_key(|i| std::cmp::Reverse(i.created));
    if !recent.is_empty() {
        u.push_str("\n最近两周记过的（含已完成）：\n");
        for i in recent.iter().take(30) {
            u.push_str(&format!("- {}{}\n", i.title, if i.done { "（已完成）" } else { "" }));
        }
    }
    let stale: Vec<Nudge> = nudges_from(conn, &items, &lines, now, stale_days).into_iter().filter(|n| n.kind == "code").collect();
    if !stale.is_empty() {
        u.push_str("\n很久没动静的客户：\n");
        for n in &stale {
            u.push_str(&format!("- {}：{} 天\n", n.code, n.days));
        }
    }
    Ok((system, u))
}

/// 解析 AI 起草的结果。拿不到 JSON 返回 None；栏目不对的、和已有的重复的去掉。
pub fn parse_draft(content: &str, sections: &[String], existing: &[String]) -> Option<Vec<Suggestion>> {
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    if end < start {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&content[start..=end]).ok()?;
    let arr = v.get("lines")?.as_array()?;
    let have: Vec<String> = existing.iter().map(|t| t.trim().to_lowercase()).collect();
    let mut out: Vec<Suggestion> = Vec::new();
    for x in arr {
        let text: String = x.get("text").and_then(|t| t.as_str()).unwrap_or("").trim().chars().take(60).collect();
        if text.is_empty() || have.contains(&text.to_lowercase()) || out.iter().any(|s| s.text == text) {
            continue;
        }
        let sec = x.get("section").and_then(|t| t.as_str()).unwrap_or("").trim();
        let section = sections
            .iter()
            .find(|s| s.as_str() == sec)
            .or_else(|| sections.iter().find(|s| !sec.is_empty() && (s.contains(sec) || sec.contains(s.as_str()))))
            .cloned()
            .unwrap_or_else(|| guess_section(&text, sections));
        let why: String = x.get("why").and_then(|t| t.as_str()).unwrap_or("").trim().chars().take(20).collect();
        out.push(Suggestion { section, text, why });
        if out.len() >= 15 {
            break;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::timeparse::{plan_for, Kind};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        c
    }
    fn t(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }
    fn item(c: &Connection, title: &str, kind: Kind, due: Option<&str>, created: &str) -> i64 {
        let p = plan_for(kind, due.map(t), t(created));
        let id = db::insert(c, title, title, &p, t(created)).unwrap();
        c.execute("UPDATE items SET ai_status = 'done' WHERE id = ?1", [id]).unwrap();
        id
    }
    fn secs() -> Vec<String> {
        crate::settings::default_plan_sections()
    }

    #[test]
    fn codes() {
        assert_eq!(codes_of("提醒我 l-sla-261126-FT 发货，IL-SLA 也要跟进 2026-12-02"), vec!["L-SLA-261126-FT", "IL-SLA"]);
        assert_eq!(codes_of("GB-LC 报价 GB-LC"), vec!["GB-LC"]);
        assert!(codes_of("周五前交报销 R760").is_empty());
    }

    #[test]
    fn stale_customer_and_postponed_and_overdue() {
        let c = mem();
        // IL-SLA：两周前记过两次，之后没动静
        let a = item(&c, "跟进 IL-SLA", Kind::Remind, Some("2026-11-16 09:00"), "2026-11-13 10:00");
        db::complete(&c, a, t("2026-11-16 09:30")).unwrap();
        item(&c, "IL-SLA 合同", Kind::None, None, "2026-11-14 10:00");
        // GB-LC：有排好时间的待办，不算没动静
        item(&c, "GB-LC 报价", Kind::Remind, Some("2026-12-02 10:00"), "2026-11-10 10:00");
        item(&c, "GB-LC 寄样", Kind::None, None, "2026-11-10 11:00");
        // 过期 5 天的
        let o = item(&c, "交 11 月报销", Kind::Deadline, Some("2026-11-25 18:00"), "2026-11-20 10:00");
        // 推了 3 次的
        let p = item(&c, "整理配置模板", Kind::Remind, Some("2026-11-30 09:00"), "2026-11-20 10:00");
        c.execute("UPDATE items SET postponed = 3 WHERE id = ?1", [p]).unwrap();
        let now = t("2026-11-30 09:00");
        let n = nudges(&c, now, 7).unwrap();
        let kinds: Vec<(String, String, i64)> = n.iter().map(|n| (n.kind.clone(), if n.code.is_empty() { n.title.clone() } else { n.code.clone() }, n.days)).collect();
        assert_eq!(
            kinds,
            vec![
                ("overdue".into(), "交 11 月报销".into(), 4),
                ("postponed".into(), "整理配置模板".into(), 10),
                ("code".into(), "IL-SLA".into(), 14),
            ]
        );
        assert_eq!(n[0].item_id, Some(o));
        // 先不管：一周内不再提醒
        dismiss(&c, "code:IL-SLA", now + Duration::days(7)).unwrap();
        assert!(!nudges(&c, now, 7).unwrap().iter().any(|n| n.kind == "code"));
        assert!(nudges(&c, now + Duration::days(8), 7).unwrap().iter().any(|n| n.kind == "code"));
    }

    #[test]
    fn postpone_counts() {
        let c = mem();
        let id = item(&c, "整理配置模板", Kind::Remind, Some("2026-11-30 09:00"), "2026-11-28 10:00");
        let now = t("2026-11-30 10:00");
        db::postpone_to_tomorrow(&c, id, now).unwrap();
        // 已经到那天了又往后改：算一次
        let p = plan_for(Kind::Remind, Some(t("2026-12-03 09:00")), now);
        db::user_update(&c, id, "整理配置模板", "", &p, t("2026-12-01 10:00")).unwrap();
        // 还没到那天就提前改：不算
        let p = plan_for(Kind::Remind, Some(t("2026-12-05 09:00")), now);
        db::user_update(&c, id, "整理配置模板", "", &p, t("2026-12-01 11:00")).unwrap();
        let n: i64 = c.query_row("SELECT postponed FROM items WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn plan_line_keeps_customer_active() {
        let c = mem();
        let ids = plan::add(&c, "2026-11-16", "待付款客户", &["HK-CPL 预付款".to_string()], None, t("2026-11-16 09:00")).unwrap();
        plan::ensure_carry(&c, t("2026-11-23 09:00")).unwrap();
        plan::ensure_carry(&c, t("2026-11-30 09:00")).unwrap();
        // 带过来的不算动静：从 11-16 写下到现在 14 天
        let n = nudges(&c, t("2026-11-30 10:00"), 7).unwrap();
        assert_eq!(n.len(), 1);
        assert_eq!((n[0].code.as_str(), n[0].days), ("HK-CPL", 14));
        // 补勾上最早那一行（带过来的也跟着勾上），就不算没动静了
        plan::set_done(&c, ids[0], true, t("2026-11-29 10:00")).unwrap();
        assert!(nudges(&c, t("2026-11-30 10:00"), 7).unwrap().is_empty());
    }

    #[test]
    fn brief_facts_and_local_text() {
        let c = mem();
        item(&c, "H3C 报价单发给 GB-LC", Kind::Deadline, Some("2026-11-30 20:00"), "2026-11-28 10:00");
        item(&c, "AE-HPC 跟进", Kind::Remind, Some("2026-11-30 10:00"), "2026-11-28 10:00");
        item(&c, "交 11 月报销", Kind::Deadline, Some("2026-11-27 18:00"), "2026-11-20 10:00");
        item(&c, "确认 R760 交期", Kind::Deadline, Some("2026-12-01 17:00"), "2026-11-28 10:00");
        let now = t("2026-11-30 09:00");
        let f = facts(&c, now, 7).unwrap();
        assert_eq!(f.today.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), vec!["AE-HPC 跟进", "H3C 报价单发给 GB-LC"]);
        assert_eq!(f.overdue.len(), 1);
        assert_eq!(f.soon.len(), 1);
        assert!(f.worth_telling());
        let s = local_text(&f, now);
        assert_eq!(
            s,
            "早上好！今天 2 件事，「H3C 报价单发给 GB-LC」20:00 前要完成；「交 11 月报销」已过期 2 天；「确认 R760 交期」明天截止；记得列本周计划。"
        );
        let (_, u) = brief_prompt(&f, now);
        assert!(u.contains("「交 11 月报销」11月27日 18:00 前截止"));
        assert!(u.contains("本周计划还没写"));
        assert_eq!(clean_brief("\"**早上好**！今天\n两件事。\"").as_deref(), Some("早上好！今天两件事。"));
    }

    #[test]
    fn local_draft_and_parse() {
        let c = mem();
        item(&c, "SG-DLX-261120-RK 发货", Kind::Remind, Some("2026-12-02 10:00"), "2026-11-28 10:00");
        item(&c, "TW-MTK 尾款催一下", Kind::Remind, Some("2026-12-03 10:00"), "2026-11-28 10:00");
        item(&c, "下个月的事", Kind::Remind, Some("2026-12-20 10:00"), "2026-11-28 10:00");
        item(&c, "拜访新客户 KR-SNS", Kind::None, None, "2026-11-27 10:00");
        // 这周已经写了 TW-MTK，不重复
        plan::add(&c, "2026-11-30", "待付款客户", &["TW-MTK 尾款 35%".to_string()], None, t("2026-11-30 08:00")).unwrap();
        let d = draft_local(&c, "2026-11-30", &secs(), t("2026-11-30 09:00"), 7).unwrap();
        assert_eq!(
            d.iter().map(|s| (s.section.as_str(), s.text.as_str())).collect::<Vec<_>>(),
            vec![("待发货", "SG-DLX-261120-RK 发货"), ("开发 & 激活", "拜访新客户 KR-SNS")]
        );
        let ai = r#"好的：```json
{"lines":[{"section":"待发货","text":"SG-DLX-261120-RK 戴尔 R760 ×2","why":"周三发货"},
{"section":"付款","text":"TW-MTK 尾款 35%","why":"重复"},
{"section":"不存在的栏","text":"联系 3 家新代理商","why":""},
{"section":"重点跟进客户","text":"  ","why":""}]}
```"#;
        let p = parse_draft(ai, &secs(), &["TW-MTK 尾款 35%".to_string()]).unwrap();
        assert_eq!(
            p.iter().map(|s| (s.section.as_str(), s.text.as_str())).collect::<Vec<_>>(),
            vec![("待发货", "SG-DLX-261120-RK 戴尔 R760 ×2"), ("重点跟进客户", "联系 3 家新代理商")]
        );
        assert!(parse_draft("没有 JSON", &secs(), &[]).is_none());
    }
}
