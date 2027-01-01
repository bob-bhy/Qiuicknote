//! 0.18.0 AI 洞察：
//! - 优先级：每条没做完的待办标「高 / 中 / 低」，只标出来、不改顺序，用户自己决定。
//!   用户自己设过的为准；其次是 AI 判断的（待办改过以后作废）；都没有就按本地规则。
//! - 超载提醒：哪天排得太满（超过设置的件数），建议把优先级低的挪到附近空一点的工作日，一键照做。
//! - 时间建议：「待安排」里没定时间的，建议放哪天（AI 看每天排了多少、事情急不急），一键接受。
//! - 每周洞察：最近几周的规律（哪类事拖得多、哪个客户 / 单号很久没动静、哪天记得多完成得多），AI 写成几句话。
//!
//! 都是先用本地规则算出来，有 AI 时再让 AI 判断、写成人话；没设置 AI 照样能用。

use crate::assist::{codes_of, kv_get, kv_set, rel_day, WD};
use crate::timeparse::{fmt_dt, parse_dt};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// 跟钱、订单、客户有关的词：这些事一般更要紧
const MONEY: [&str; 15] = ["报价", "付款", "尾款", "回款", "定金", "发票", "合同", "订单", "下单", "发货", "交期", "样品", "签约", "续约", "催款"];

pub const LEVELS: [&str; 3] = ["high", "mid", "low"];

pub fn level_cn(l: &str) -> &'static str {
    match l {
        "high" => "高",
        "mid" => "中",
        _ => "低",
    }
}

fn level_of(s: &str) -> Option<&'static str> {
    match s.trim().to_lowercase().as_str() {
        "high" | "高" | "h" => Some("high"),
        "mid" | "medium" | "中" | "m" => Some("mid"),
        "low" | "低" | "l" => Some("low"),
        _ => None,
    }
}

fn customer_like(code: &str) -> bool {
    !code.chars().any(|c| c.is_ascii_digit())
}

// ---------- 没做完的待办 ----------

#[derive(Debug, Clone)]
pub struct Open {
    pub id: i64,
    pub title: String,
    pub raw: String,
    pub kind: String,
    pub category: String,
    pub due: Option<NaiveDateTime>,
    pub pinned: bool,
    pub postponed: i64,
    pub created: Option<NaiveDateTime>,
    /// 用户自己设的优先级：空的是没设
    pub prio: String,
}

impl Open {
    fn text(&self) -> String {
        format!("{} {}", self.title, self.raw)
    }

    fn timed(&self) -> bool {
        self.kind != "none" && self.due.is_some()
    }

    /// AI 判断过以后，标题、时间改了就作废重判
    fn sig(&self) -> String {
        format!("{}|{}|{}", self.title, self.kind, self.due.map(fmt_dt).unwrap_or_default())
    }
}

pub fn open_items(conn: &Connection) -> rusqlite::Result<Vec<Open>> {
    let mut st = conn.prepare(
        "SELECT id, title, raw, kind, category, due_at, pinned, postponed, created_at, prio FROM items WHERE done = 0 ORDER BY id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Open {
            id: r.get(0)?,
            title: r.get(1)?,
            raw: r.get(2)?,
            kind: r.get(3)?,
            category: r.get(4)?,
            due: r.get::<_, Option<String>>(5)?.as_deref().and_then(parse_dt),
            pinned: r.get::<_, i64>(6)? != 0,
            postponed: r.get(7)?,
            created: r.get::<_, String>(8).ok().as_deref().and_then(parse_dt),
            prio: r.get(9)?,
        })
    })?;
    rows.collect()
}

// ---------- 优先级 ----------

/// 本地规则：(级别, 理由)
pub fn local_prio(i: &Open, now: NaiveDateTime) -> (&'static str, String) {
    let today = now.date();
    let text = i.text();
    let money = MONEY.iter().find(|w| text.contains(**w)).copied();
    let customer = codes_of(&text).into_iter().find(|c| customer_like(c));
    if i.pinned {
        return ("high", "你置顶的事".into());
    }
    if i.postponed >= 3 {
        return ("high", format!("已经往后推了 {} 次", i.postponed));
    }
    if let (true, Some(d)) = (i.timed(), i.due) {
        let days = (d.date() - today).num_days();
        if i.kind == "deadline" {
            if d <= now {
                return ("high", "已经过了截止时间".into());
            }
            if days <= 1 {
                return ("high", format!("{} {} 截止", rel_day(d.date(), today), d.format("%H:%M")));
            }
            if days <= 6 {
                return (if money.is_some() { "high" } else { "mid" }, format!("{}截止", rel_day(d.date(), today)));
            }
        } else {
            if days < 0 {
                let late = -days;
                return if money.is_some() || customer.is_some() || late >= 3 {
                    ("high", format!("拖了 {late} 天了"))
                } else {
                    ("mid", format!("拖了 {late} 天了"))
                };
            }
            if days == 0 {
                return (if money.is_some() { "high" } else { "mid" }, "今天要做".into());
            }
            if days <= 2 && money.is_some() {
                return ("mid", format!("{}要{}", rel_day(d.date(), today), money.unwrap()));
            }
        }
    }
    if let Some(w) = money {
        return ("mid", format!("跟{w}有关"));
    }
    if let Some(c) = customer {
        if i.timed() && i.due.map(|d| (d.date() - today).num_days() <= 3).unwrap_or(false) {
            return ("mid", format!("{c} 的事，这几天要做"));
        }
    }
    if !i.timed() {
        return ("low", "没定时间".into());
    }
    ("low", "不急".into())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AiPrio {
    pub level: String,
    pub why: String,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AiPrioStore {
    /// 上次让 AI 判断的时间（不管成没成功）
    pub at: String,
    pub map: BTreeMap<i64, AiPrio>,
}

pub fn load_ai_prio(conn: &Connection) -> AiPrioStore {
    kv_get(conn, "prio-ai").ok().flatten().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

pub fn save_ai_prio(conn: &Connection, s: &AiPrioStore) -> rusqlite::Result<()> {
    kv_set(conn, "prio-ai", &serde_json::to_string(s).unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Prio {
    /// high / mid / low
    pub level: String,
    pub why: String,
    /// user 自己设的 / ai / rule 本地规则
    pub src: String,
}

pub fn prio_of(i: &Open, ai: &AiPrioStore, now: NaiveDateTime) -> Prio {
    if let Some(l) = level_of(&i.prio) {
        return Prio { level: l.into(), why: "你自己设的".into(), src: "user".into() };
    }
    if let Some(a) = ai.map.get(&i.id).filter(|a| a.sig == i.sig()) {
        return Prio { level: a.level.clone(), why: a.why.clone(), src: "ai".into() };
    }
    let (l, why) = local_prio(i, now);
    Prio { level: l.into(), why, src: "rule".into() }
}

/// 所有没做完的待办的优先级
pub fn prio_map(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<HashMap<i64, Prio>> {
    let ai = load_ai_prio(conn);
    Ok(open_items(conn)?.iter().map(|i| (i.id, prio_of(i, &ai, now))).collect())
}

/// 该不该让 AI 重新判断：3 小时没判断过；或者有新的、改过的待办，而且离上次超过 10 分钟
pub fn prio_ai_due(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<bool> {
    let ai = load_ai_prio(conn);
    let last = parse_dt(&ai.at);
    let since = last.map(|l| now - l).unwrap_or(Duration::days(999));
    if since >= Duration::hours(3) {
        return Ok(!open_items(conn)?.is_empty());
    }
    if since < Duration::minutes(10) {
        return Ok(false);
    }
    let rows = open_items(conn)?;
    Ok(rows.iter().any(|i| level_of(&i.prio).is_none() && ai.map.get(&i.id).map(|a| a.sig != i.sig()).unwrap_or(true)))
}

fn when_text(i: &Open, now: NaiveDateTime) -> String {
    match (i.kind.as_str(), i.due) {
        ("deadline", Some(d)) => format!("{} {} 前截止", rel_day(d.date(), now.date()), d.format("%H:%M")),
        ("remind", Some(d)) => format!("定在 {} {}", rel_day(d.date(), now.date()), d.format("%H:%M")),
        _ => "没定时间".into(),
    }
}

/// 让 AI 判断优先级要发的待办（用户自己设过的不发），最多 60 条，按本地规则急的在前
pub fn prio_batch(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<Open>> {
    let mut rows: Vec<Open> = open_items(conn)?.into_iter().filter(|i| level_of(&i.prio).is_none()).collect();
    let rank = |l: &str| LEVELS.iter().position(|x| *x == l).unwrap_or(2);
    rows.sort_by_key(|i| (rank(local_prio(i, now).0), i.due.unwrap_or(NaiveDateTime::MAX)));
    rows.truncate(60);
    Ok(rows)
}

pub fn prio_prompt(rows: &[Open], now: NaiveDateTime) -> (String, String) {
    let system = "你是用户的销售助理，帮他给待办标优先级：高、中、低。用户是做外贸 / 销售的，代号像 GB-LC、IL-SLA 是客户，带数字的像 L-SLA-261126-FT 是订单号。\
判断标准：截止时间近或已经过了的、拖了很多天或往后推了好几次的、跟钱和订单有关的（报价、付款、发货、合同、样品）、会影响客户的，优先级高；\
这周要做但不那么急的为中；没时间要求、内部杂事、想法和学习类的为低。高的不要太多，一般不超过三分之一。\
只输出 JSON，例如 {\"items\":[{\"id\":12,\"level\":\"高\",\"why\":\"GB-LC 等报价，明天截止\"}]}。\
每条都要给，why 是一句话，20 个字以内，要具体（客户代号、截止时间、拖了多久），不要空话，不要编造没有的信息。"
        .to_string();
    let today = now.date();
    let mut u = format!("现在是 {}（{}）。待办：\n", now.format("%Y-%m-%d %H:%M"), WD[today.weekday().num_days_from_monday() as usize]);
    for i in rows {
        let mut extra = String::new();
        if i.postponed > 0 {
            extra.push_str(&format!("，往后推过 {} 次", i.postponed));
        }
        if !i.category.is_empty() {
            extra.push_str(&format!("，分类「{}」", i.category));
        }
        u.push_str(&format!("[{}] 「{}」，{}{}（本地规则：{}）\n", i.id, i.title, when_text(i, now), extra, level_cn(local_prio(i, now).0)));
    }
    (system, u)
}

fn json_obj(text: &str) -> Option<serde_json::Value> {
    let s = text.find('{')?;
    let e = text.rfind('}')?;
    serde_json::from_str(text.get(s..=e)?).ok()
}

fn id_of(v: &serde_json::Value) -> Option<i64> {
    match v {
        serde_json::Value::Number(n) => n.as_i64(),
        serde_json::Value::String(s) => s.trim().trim_matches(|c| c == '[' || c == ']').parse().ok(),
        _ => None,
    }
}

fn clean_why(s: &str, n: usize) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '“' || c == '”' || c == '。').replace("**", "").chars().take(n).collect()
}

/// 解析 AI 的回复，只要发过去的那些 id
pub fn parse_prio(text: &str, rows: &[Open], now: NaiveDateTime) -> Vec<(i64, AiPrio)> {
    let Some(v) = json_obj(text) else { return Vec::new() };
    let Some(list) = v.get("items").and_then(|x| x.as_array()) else { return Vec::new() };
    let mut out = Vec::new();
    for x in list {
        let Some(id) = x.get("id").and_then(id_of) else { continue };
        let Some(row) = rows.iter().find(|r| r.id == id) else { continue };
        let Some(level) = x.get("level").and_then(|l| l.as_str()).and_then(level_of) else { continue };
        let why = clean_why(x.get("why").and_then(|w| w.as_str()).unwrap_or(""), 40);
        let why = if why.is_empty() { local_prio(row, now).1 } else { why };
        out.push((id, AiPrio { level: level.into(), why, sig: row.sig() }));
    }
    out
}

/// 存 AI 的判断：这次发过去的全换成新的；已经做完、删掉的去掉
pub fn store_prio(conn: &Connection, parsed: Vec<(i64, AiPrio)>, now: NaiveDateTime) -> rusqlite::Result<()> {
    let open: BTreeSet<i64> = open_items(conn)?.iter().map(|i| i.id).collect();
    let mut s = load_ai_prio(conn);
    s.at = fmt_dt(now);
    for (id, p) in parsed {
        s.map.insert(id, p);
    }
    s.map.retain(|id, _| open.contains(id));
    save_ai_prio(conn, &s)
}

/// 只记下「判断过了」（AI 调不通也记，免得一直重试）
pub fn touch_prio(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<()> {
    let mut s = load_ai_prio(conn);
    s.at = fmt_dt(now);
    save_ai_prio(conn, &s)
}

// ---------- 工作日 ----------

#[derive(Debug, Default, Clone)]
pub struct Days {
    off: BTreeMap<NaiveDate, String>,
    work: BTreeSet<NaiveDate>,
}

impl Days {
    /// holidays.json 的内容
    pub fn from_json(text: &str) -> Days {
        let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let dates = |k: &str| -> Vec<(NaiveDate, String)> {
            v.get(k)
                .and_then(|o| o.as_object())
                .map(|o| {
                    o.iter()
                        .filter_map(|(d, n)| Some((NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?, n.as_str().unwrap_or("").to_string())))
                        .collect()
                })
                .unwrap_or_default()
        };
        Days { off: dates("off").into_iter().collect(), work: dates("work").into_iter().map(|d| d.0).collect() }
    }

    pub fn is_workday(&self, d: NaiveDate) -> bool {
        if self.work.contains(&d) {
            return true;
        }
        if self.off.contains_key(&d) {
            return false;
        }
        !matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
    }
}

fn day_label(d: NaiveDate, today: NaiveDate) -> String {
    let rel = rel_day(d, today);
    let wd = WD[d.weekday().num_days_from_monday() as usize];
    if rel.contains('月') {
        format!("{rel}（{wd}）")
    } else if rel == wd {
        format!("{wd}（{}月{}日）", d.month(), d.day())
    } else {
        format!("{rel}（{wd}）")
    }
}

/// 每天排了几件（有时间的；已经过期的算在今天）
fn loads(rows: &[Open], today: NaiveDate) -> BTreeMap<NaiveDate, i64> {
    let mut m: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    for i in rows.iter().filter(|i| i.timed()) {
        let d = i.due.unwrap().date().max(today);
        *m.entry(d).or_default() += 1;
    }
    for _ in rows.iter().filter(|i| i.pinned && !i.timed()) {
        *m.entry(today).or_default() += 1;
    }
    m
}

// ---------- 超载提醒 ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Move {
    pub id: i64,
    pub title: String,
    pub level: String,
    pub from: String,
    /// 挪到的时间 YYYY-MM-DD HH:MM:SS
    pub to: String,
    pub to_label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Overload {
    /// YYYY-MM-DD
    pub day: String,
    pub label: String,
    pub count: i64,
    pub max: i64,
    pub moves: Vec<Move>,
}

/// 未来 7 天（含今天）里排太满的日子，和建议挪走哪几件、挪到哪天。
/// max 是一天最多几件（0 是不提醒）。用户点过「不用」的那天，件数没再变多就不再提醒。
pub fn overloads(conn: &Connection, now: NaiveDateTime, max: i64, days: &Days) -> rusqlite::Result<Vec<Overload>> {
    if max <= 0 {
        return Ok(Vec::new());
    }
    let today = now.date();
    let rows = open_items(conn)?;
    let ai = load_ai_prio(conn);
    let mut load = loads(&rows, today);
    let rank = |l: &str| LEVELS.iter().position(|x| *x == l).unwrap_or(2) as i64;
    let mut out = Vec::new();
    for k in 0..7 {
        let day = today + Duration::days(k);
        let count = load.get(&day).copied().unwrap_or(0);
        if count <= max {
            continue;
        }
        let ok: Option<i64> = kv_get(conn, &format!("overload-ok:{day}"))?.and_then(|v| v.parse().ok());
        if ok.map(|n| count <= n).unwrap_or(false) {
            continue;
        }
        // 能挪的：提醒类的（截止的不动）、不是置顶的、不是高优先级的；先挪低的，同级的先挪时间晚的
        let mut cands: Vec<(&Open, Prio)> = rows
            .iter()
            .filter(|i| i.timed() && !i.pinned && i.due.unwrap().date().max(today) == day)
            .map(|i| (i, prio_of(i, &ai, now)))
            .filter(|(i, p)| p.level != "high" && i.kind != "deadline")
            .collect();
        cands.sort_by_key(|(i, p)| (-rank(&p.level), std::cmp::Reverse(i.due)));
        let mut moves = Vec::new();
        for (i, p) in cands.into_iter().take((count - max) as usize) {
            // 往后 1–7 天里，工作日、还没排满的，挑最空的一天（一样空挑早的）
            let target = (1..=7)
                .map(|n| day + Duration::days(n))
                .filter(|d| days.is_workday(*d) && load.get(d).copied().unwrap_or(0) < max)
                .min_by_key(|d| (load.get(d).copied().unwrap_or(0), *d));
            let Some(t) = target else { continue };
            let due = i.due.unwrap();
            let time = if due.date() < today { NaiveTime::from_hms_opt(9, 0, 0).unwrap() } else { due.time() };
            *load.entry(t).or_default() += 1;
            *load.entry(day).or_default() -= 1;
            moves.push(Move {
                id: i.id,
                title: i.title.clone(),
                level: p.level.clone(),
                from: fmt_dt(due),
                to: fmt_dt(t.and_time(time)),
                to_label: day_label(t, today),
            });
        }
        out.push(Overload { day: day.to_string(), label: day_label(day, today), count, max, moves });
    }
    Ok(out)
}

/// 把待办挪到新时间（系统建议的挪动，不算用户「往后推」）
pub fn move_to(conn: &Connection, id: i64, to: NaiveDateTime, now: NaiveDateTime) -> rusqlite::Result<()> {
    let kind: String = conn.query_row("SELECT kind FROM items WHERE id = ?1", [id], |r| r.get(0))?;
    let kind = if kind == "none" { crate::timeparse::Kind::Remind } else { crate::timeparse::Kind::parse(&kind) };
    let plan = crate::timeparse::plan_for(kind, Some(to), now);
    conn.execute(
        "UPDATE items SET kind = ?2, due_at = ?3, next_remind_at = ?4, needs_review = 0, alerting = 0, last_fired_at = NULL WHERE id = ?1",
        params![id, plan.kind.as_str(), plan.due_at.map(fmt_dt), plan.next_remind_at.map(|n| fmt_dt(n.max(now)))],
    )?;
    crate::db::keep_user_time(conn, id)
}

// ---------- 待安排：建议放哪天 ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Sugg {
    pub id: i64,
    pub title: String,
    /// YYYY-MM-DD
    pub date: String,
    pub label: String,
    pub why: String,
    pub ai: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AiSuggStore {
    pub at: String,
    /// id → (日期, 理由, 待办的样子)；日期空的是 AI 觉得先不用排
    pub map: BTreeMap<i64, (String, String, String)>,
}

pub fn load_ai_sugg(conn: &Connection) -> AiSuggStore {
    kv_get(conn, "sugg-ai").ok().flatten().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

fn dismissed(conn: &Connection, key: &str, now: NaiveDateTime) -> bool {
    kv_get(conn, &format!("dismiss:{key}")).ok().flatten().and_then(|v| parse_dt(&v)).map(|u| u > now).unwrap_or(false)
}

/// 「以后可以研究」这类想法不建议排时间
fn is_idea(i: &Open, now: NaiveDateTime) -> bool {
    crate::timeparse::parse(&i.raw, now).idea
}

/// 「不用」：这条建议 until 之前不再给
pub fn dismiss(conn: &Connection, key: &str, until: NaiveDateTime) -> rusqlite::Result<()> {
    kv_set(conn, &format!("dismiss:{key}"), &fmt_dt(until))
}

/// 待安排里要给建议的（没点过「不用」的，不是想法的），最多 20 条，优先级高的、旧的在前
pub fn sugg_rows(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<Open>> {
    let ai = load_ai_prio(conn);
    let rank = |l: &str| LEVELS.iter().position(|x| *x == l).unwrap_or(2);
    let mut rows: Vec<(usize, Open)> = open_items(conn)?
        .into_iter()
        .filter(|i| !i.timed() && !i.pinned && !is_idea(i, now) && !dismissed(conn, &format!("sugg:{}", i.id), now))
        .map(|i| (rank(&prio_of(&i, &ai, now).level), i))
        .collect();
    rows.sort_by_key(|(r, i)| (*r, i.created));
    Ok(rows.into_iter().take(20).map(|x| x.1).collect())
}

/// 本地规则：急的放近一点，同一个客户已经有安排的就放同一天，其他的放最空的工作日
pub fn suggest_local(conn: &Connection, now: NaiveDateTime, max: i64, days: &Days) -> rusqlite::Result<Vec<Sugg>> {
    let today = now.date();
    let all = open_items(conn)?;
    let rows = sugg_rows(conn, now)?;
    let ai = load_ai_prio(conn);
    let mut load = loads(&all, today);
    let cap = if max > 0 { max } else { 8 };
    // 已经排了时间的，客户代号 → 哪天
    let mut code_day: Vec<(String, NaiveDate, String)> = Vec::new();
    for i in all.iter().filter(|i| i.timed()) {
        let d = i.due.unwrap().date();
        if d >= today {
            for c in codes_of(&i.text()) {
                code_day.push((c, d, i.title.clone()));
            }
        }
    }
    let rank = |l: &str| LEVELS.iter().position(|x| *x == l).unwrap_or(2);
    let mut rows: Vec<(Open, Prio)> = rows.into_iter().map(|i| { let p = prio_of(&i, &ai, now); (i, p) }).collect();
    rows.sort_by_key(|(i, p)| (rank(&p.level), i.created));
    // 从明天起的工作日（下午 3 点以前，今天也算）
    let start = if now.time() < NaiveTime::from_hms_opt(15, 0, 0).unwrap() { 0 } else { 1 };
    let work: Vec<NaiveDate> = (start..30).map(|n| today + Duration::days(n)).filter(|d| days.is_workday(*d)).take(10).collect();
    let mut out = Vec::new();
    for (i, p) in rows {
        // 跟钱、订单有关的，和高优先级的一样尽早排
        let money = MONEY.iter().find(|w| i.text().contains(**w)).copied();
        let urgent = p.level == "high" || money.is_some();
        let window = match p.level.as_str() {
            _ if urgent => 2,
            "high" => 2,
            "mid" => 5,
            _ => 10,
        };
        let win: Vec<NaiveDate> = work.iter().copied().take(window).collect();
        let codes = codes_of(&i.text());
        // 同一个客户这几天已经有安排的，放同一天（急的也最多等 5 个工作日内）
        let near: Vec<NaiveDate> = work.iter().copied().take(window.max(5)).collect();
        let same = code_day.iter().find(|(c, d, _)| codes.contains(c) && near.contains(d) && load.get(d).copied().unwrap_or(0) < cap);
        let (day, why) = if let Some((c, d, t)) = same {
            (*d, format!("和「{t}」同一天，{c} 的事一起处理"))
        } else {
            let Some(d) = win.iter().copied().min_by_key(|d| (load.get(d).copied().unwrap_or(0) >= cap, if urgent { 0 } else { load.get(d).copied().unwrap_or(0) }, *d)) else {
                continue;
            };
            let n = load.get(&d).copied().unwrap_or(0);
            let why = match p.level.as_str() {
                "high" => format!("{}，早点做", p.why),
                _ if money.is_some() => format!("跟{}有关，早点做", money.unwrap()),
                _ if n == 0 => "那天还没有安排".to_string(),
                _ => format!("那天只排了 {n} 件"),
            };
            (d, why)
        };
        *load.entry(day).or_default() += 1;
        out.push(Sugg { id: i.id, title: i.title.clone(), date: day.to_string(), label: day_label(day, today), why, ai: false });
    }
    Ok(out)
}

/// AI 的建议还有效的用 AI 的，其余用本地的
pub fn suggestions(conn: &Connection, now: NaiveDateTime, max: i64, days: &Days) -> rusqlite::Result<Vec<Sugg>> {
    let local = suggest_local(conn, now, max, days)?;
    let ai = load_ai_sugg(conn);
    let rows = sugg_rows(conn, now)?;
    let today = now.date();
    let mut out = Vec::new();
    for s in local {
        let row = rows.iter().find(|r| r.id == s.id);
        match (ai.map.get(&s.id), row) {
            (Some((date, why, sig)), Some(r)) if *sig == r.sig() => {
                if date.is_empty() {
                    continue;
                }
                match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
                    Ok(d) if d >= today => out.push(Sugg { date: d.to_string(), label: day_label(d, today), why: why.clone(), ai: true, ..s }),
                    _ => out.push(s),
                }
            }
            _ => out.push(s),
        }
    }
    out.sort_by(|a, b| a.date.cmp(&b.date));
    Ok(out)
}

pub fn sugg_ai_due(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<bool> {
    let rows = sugg_rows(conn, now)?;
    if rows.is_empty() {
        return Ok(false);
    }
    let ai = load_ai_sugg(conn);
    let since = parse_dt(&ai.at).map(|l| now - l).unwrap_or(Duration::days(999));
    // 过了一天、或者 AI 的建议日子已经过去了，要重排
    let stale_day = ai.map.values().any(|(d, _, _)| !d.is_empty() && d.as_str() < now.date().to_string().as_str());
    if since >= Duration::hours(12) || (stale_day && since >= Duration::minutes(10)) {
        return Ok(true);
    }
    Ok(since >= Duration::minutes(10) && rows.iter().any(|r| ai.map.get(&r.id).map(|a| a.2 != r.sig()).unwrap_or(true)))
}

pub fn sugg_prompt(conn: &Connection, now: NaiveDateTime, max: i64, days: &Days) -> rusqlite::Result<(String, String, Vec<Open>)> {
    let today = now.date();
    let rows = sugg_rows(conn, now)?;
    let all = open_items(conn)?;
    let ai = load_ai_prio(conn);
    let load = loads(&all, today);
    let system = format!(
        "你是用户的销售助理。「待安排」里是还没定时间的待办，帮他建议每条放哪天做。\
看每天已经排了多少件（一天最好不超过 {} 件）、是不是工作日、事情急不急：跟客户、钱、订单有关的（报价、付款、发货、样品）早点排；\
同一个客户的事尽量放同一天；不急的放到空一点的日子；纯想法、学习研究、以后再说的可以不排（date 给 null）。只排今天以后 14 天内的日子，不要排在休息日。\
只输出 JSON，例如 {{\"items\":[{{\"id\":12,\"date\":\"2026-12-03\",\"why\":\"周三只排了 2 件，和 GB-LC 报价一起\"}}]}}。\
why 是一句话，20 个字以内，要具体，不要空话。",
        if max > 0 { max } else { 8 }
    );
    let mut u = format!("现在是 {}（{}）。\n接下来 14 天每天已经排了几件：\n", now.format("%Y-%m-%d %H:%M"), WD[today.weekday().num_days_from_monday() as usize]);
    for n in 0..14 {
        let d = today + Duration::days(n);
        let titles: Vec<String> = all.iter().filter(|i| i.timed() && i.due.unwrap().date().max(today) == d).take(4).map(|i| i.title.clone()).collect();
        u.push_str(&format!(
            "{} {}{}：{} 件{}\n",
            d,
            WD[d.weekday().num_days_from_monday() as usize],
            if days.is_workday(d) { "" } else { "（休息日）" },
            load.get(&d).copied().unwrap_or(0),
            if titles.is_empty() { String::new() } else { format!("（{}）", titles.join("、")) }
        ));
    }
    u.push_str("\n待安排的：\n");
    for i in &rows {
        let p = prio_of(i, &ai, now);
        let age = i.created.map(|c| (now - c).num_days()).unwrap_or(0);
        u.push_str(&format!(
            "[{}] 「{}」{}，优先级{}，记了 {} 天\n",
            i.id,
            i.title,
            if i.category.is_empty() { String::new() } else { format!("，分类「{}」", i.category) },
            level_cn(&p.level),
            age
        ));
    }
    Ok((system, u, rows))
}

pub fn parse_sugg(text: &str, rows: &[Open], now: NaiveDateTime) -> Option<Vec<(i64, String, String)>> {
    let v = json_obj(text)?;
    let list = v.get("items")?.as_array()?;
    let today = now.date();
    let mut out = Vec::new();
    for x in list {
        let Some(id) = x.get("id").and_then(id_of) else { continue };
        if !rows.iter().any(|r| r.id == id) {
            continue;
        }
        let why = clean_why(x.get("why").and_then(|w| w.as_str()).unwrap_or(""), 40);
        let date = match x.get("date").and_then(|d| d.as_str()) {
            Some(d) => match NaiveDate::parse_from_str(d.trim().get(..10).unwrap_or(""), "%Y-%m-%d") {
                Ok(d) if d >= today && d <= today + Duration::days(30) => d.to_string(),
                _ => continue,
            },
            None => String::new(),
        };
        out.push((id, date, why));
    }
    Some(out)
}

pub fn store_sugg(conn: &Connection, parsed: Option<Vec<(i64, String, String)>>, rows: &[Open], now: NaiveDateTime) -> rusqlite::Result<()> {
    let mut s = load_ai_sugg(conn);
    s.at = fmt_dt(now);
    if let Some(p) = parsed {
        for (id, date, why) in p {
            if let Some(r) = rows.iter().find(|r| r.id == id) {
                s.map.insert(id, (date, why, r.sig()));
            }
        }
    }
    let keep: BTreeSet<i64> = rows.iter().map(|r| r.id).collect();
    s.map.retain(|id, _| keep.contains(id));
    kv_set(conn, "sugg-ai", &serde_json::to_string(&s).unwrap_or_default())
}

// ---------- 每周洞察 ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ILine {
    /// 图标名
    pub icon: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct WeekInsight {
    /// 这周一 YYYY-MM-DD
    pub week: String,
    /// AI 写的几句（没有 AI 就是空的，用 facts）
    pub lines: Vec<String>,
    pub ai: bool,
    pub at: String,
}

struct Rec {
    title: String,
    raw: String,
    category: String,
    kind: String,
    due: Option<NaiveDateTime>,
    created: NaiveDateTime,
    done_at: Option<NaiveDateTime>,
    postponed: i64,
    /// 最近一次跟进
    followed: Option<NaiveDateTime>,
}

fn all_recent(conn: &Connection, since: NaiveDateTime) -> rusqlite::Result<Vec<Rec>> {
    let mut st = conn.prepare(
        "SELECT title, raw, category, kind, due_at, created_at, done_at, postponed, done,
                (SELECT MAX(at) FROM follow_logs l WHERE l.item_id = items.id) FROM items
         WHERE done = 0 OR created_at >= ?1 OR done_at >= ?1",
    )?;
    let rows = st.query_map([fmt_dt(since)], |r| {
        Ok(Rec {
            title: r.get(0)?,
            raw: r.get(1)?,
            category: r.get(2)?,
            kind: r.get(3)?,
            due: r.get::<_, Option<String>>(4)?.as_deref().and_then(parse_dt),
            created: parse_dt(&r.get::<_, String>(5)?).unwrap_or(NaiveDateTime::MIN),
            done_at: if r.get::<_, i64>(8)? != 0 { r.get::<_, Option<String>>(6)?.as_deref().and_then(parse_dt) } else { None },
            postponed: r.get(7)?,
            followed: r.get::<_, Option<String>>(9)?.as_deref().and_then(parse_dt),
        })
    })?;
    rows.collect()
}

fn weeks_cn(days: i64) -> String {
    if days >= 14 {
        let w = days / 7;
        let cn = ["", "一", "两", "三", "四", "五", "六", "七", "八"];
        format!("{}周", cn.get(w as usize).map(|s| s.to_string()).unwrap_or_else(|| w.to_string()))
    } else {
        format!("{days} 天")
    }
}

/// 本地算出来的几条规律（最多 6 条，重要的在前）
pub fn week_facts(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<ILine>> {
    let today = now.date();
    let mon = crate::plan::monday(today);
    let since = (mon - Duration::days(28)).and_hms_opt(0, 0, 0).unwrap();
    let recs = all_recent(conn, (today - Duration::days(120)).and_hms_opt(0, 0, 0).unwrap())?;
    let mut out: Vec<ILine> = Vec::new();
    let line = |icon: &str, text: String| ILine { icon: icon.into(), text };

    // 1. 客户 / 单号很久没动静：有没做完的事，或者最近 4 个月提过 2 次以上
    let mut last: BTreeMap<String, (NaiveDateTime, i64, bool, String)> = BTreeMap::new();
    for r in &recs {
        // 跟进过也算有动静
        let act = r.done_at.unwrap_or(r.created).max(r.created).max(r.followed.unwrap_or(r.created));
        for c in codes_of(&format!("{} {}", r.title, r.raw)) {
            let e = last.entry(c).or_insert((NaiveDateTime::MIN, 0, false, String::new()));
            if act > e.0 {
                e.0 = act;
                e.3 = r.title.clone();
            }
            e.1 += 1;
            if r.done_at.is_none() {
                e.2 = true;
            }
        }
    }
    let mut stale: Vec<(String, i64, bool, String)> = last
        .into_iter()
        .filter_map(|(c, (at, n, open, t))| {
            let idle = (now - at).num_days();
            let cust = customer_like(&c);
            let enough = if cust { idle >= 14 && (open || n >= 2) } else { idle >= 7 && open };
            enough.then_some((c, idle, open, t))
        })
        .collect();
    stale.sort_by_key(|s| std::cmp::Reverse(s.1));
    for (c, idle, open, t) in stale.iter().take(3) {
        if customer_like(c) {
            out.push(line("clock", format!("{c} 已经{}没动静了（最近一条：{t}）", weeks_cn(*idle))));
        } else if *open {
            out.push(line("clock", format!("单号 {c} 的「{t}」放了 {idle} 天还没做完")));
        }
    }

    // 2. 哪类事拖得最多：没做完、过期的或者推过 2 次以上
    let mut drag: BTreeMap<String, i64> = BTreeMap::new();
    for r in recs.iter().filter(|r| r.done_at.is_none()) {
        let late = r.kind != "none" && r.due.map(|d| d < now - Duration::days(1)).unwrap_or(false);
        if late || r.postponed >= 2 {
            *drag.entry(if r.category.is_empty() { "未分类".into() } else { r.category.clone() }).or_default() += 1;
        }
    }
    if let Some((cat, n)) = drag.iter().max_by_key(|(_, n)| **n).filter(|(_, n)| **n >= 2) {
        out.push(line("flame", format!("「{cat}」类拖得最多：{n} 条过期了或往后推过两次以上")));
    }

    // 3. 上周和前一周比
    let lw = (mon - Duration::days(7)).and_hms_opt(0, 0, 0).unwrap();
    let pw = (mon - Duration::days(14)).and_hms_opt(0, 0, 0).unwrap();
    let m0 = mon.and_hms_opt(0, 0, 0).unwrap();
    let done_in = |a: NaiveDateTime, b: NaiveDateTime| recs.iter().filter(|r| r.done_at.map(|d| d >= a && d < b).unwrap_or(false)).count() as i64;
    let (d1, d0) = (done_in(lw, m0), done_in(pw, lw));
    let timed: Vec<&Rec> = recs.iter().filter(|r| r.done_at.map(|d| d >= lw && d < m0).unwrap_or(false) && r.kind == "deadline" && r.due.is_some()).collect();
    if d1 + d0 > 0 {
        let cmp = match d1 - d0 {
            x if x > 0 => format!("，比前一周多 {x} 件"),
            x if x < 0 => format!("，比前一周少 {} 件", -x),
            _ => "，和前一周一样".into(),
        };
        let ontime = if timed.len() >= 3 {
            let ok = timed.iter().filter(|r| r.done_at.unwrap() <= r.due.unwrap()).count();
            format!("；有截止时间的按时完成了 {}%", ok * 100 / timed.len())
        } else {
            String::new()
        };
        out.push(line("checkCircle", format!("上周完成了 {d1} 件{cmp}{ontime}")));
    }

    // 4. 一周里哪天记得多、哪天完成得多（最近 4 周，至少 10 条才说）
    let mut cw = [0i64; 7];
    let mut dw = [0i64; 7];
    for r in &recs {
        if r.created >= since && r.created < m0 {
            cw[r.created.weekday().num_days_from_monday() as usize] += 1;
        }
        if let Some(d) = r.done_at.filter(|d| *d >= since && *d < m0) {
            dw[d.weekday().num_days_from_monday() as usize] += 1;
        }
    }
    let top = |a: &[i64; 7]| (0..7).max_by_key(|&i| (a[i], std::cmp::Reverse(i))).unwrap();
    if cw.iter().sum::<i64>() >= 10 && dw.iter().sum::<i64>() >= 10 {
        let (c, d) = (top(&cw), top(&dw));
        let weeks = 4.0_f64;
        if c == d {
            out.push(line("calendar", format!("最近四周你{}记得最多、也完成得最多（平均每{}完成 {:.0} 件）", WD[c], WD[d], dw[d] as f64 / weeks)));
        } else {
            out.push(line("calendar", format!("最近四周你{}记得最多，{}完成得最多", WD[c], WD[d])));
        }
    }

    // 5. 待安排越积越多
    let backlog: Vec<&Rec> = recs.iter().filter(|r| r.done_at.is_none() && (r.kind == "none" || r.due.is_none())).collect();
    if let Some(old) = backlog.iter().map(|r| (now - r.created).num_days()).max() {
        if backlog.len() >= 5 || old >= 14 {
            out.push(line("inbox", format!("「待安排」里有 {} 条，最久的放了 {} 天，可以让 AI 帮你排个日子", backlog.len(), old)));
        }
    }

    // 6. 一直往后推的
    let pushed: Vec<&Rec> = recs.iter().filter(|r| r.done_at.is_none() && r.postponed >= 3).collect();
    if !pushed.is_empty() {
        out.push(line("refresh", format!("有 {} 条往后推了三次以上，比如「{}」，想想是做掉、拆小还是不做了", pushed.len(), pushed[0].title)));
    }
    out.truncate(6);
    Ok(out)
}

pub fn week_key(now: NaiveDateTime) -> String {
    format!("winsight:{}", crate::plan::monday(now.date()))
}

pub fn load_week(conn: &Connection, now: NaiveDateTime) -> Option<WeekInsight> {
    kv_get(conn, &week_key(now)).ok().flatten().and_then(|v| serde_json::from_str(&v).ok())
}

pub fn save_week(conn: &Connection, now: NaiveDateTime, w: &WeekInsight) -> rusqlite::Result<()> {
    kv_set(conn, &week_key(now), &serde_json::to_string(w).unwrap_or_default())
}

pub fn week_prompt(facts: &[ILine], now: NaiveDateTime) -> (String, String) {
    let system = "你是用户的销售助理，每周一帮他看看上周和最近几周的规律，写 3 到 5 句洞察。\
每句先说发现（具体到客户代号、单号、分类、星期几、数字），再给一个能马上做的建议，像同事提醒一样直接，30 个字左右。\
只根据给你的事实写，不要编造，不要名人名言和鸡汤，不要表情符号。\
只输出 JSON，例如 {\"lines\":[\"GB-LC 三周没动静了，今天发个消息问问样品反馈\",\"…\"]}。"
        .to_string();
    let mut u = format!("现在是 {}（{}）。最近的事实：\n", now.format("%Y-%m-%d %H:%M"), WD[now.weekday().num_days_from_monday() as usize]);
    for f in facts {
        u.push_str(&format!("- {}\n", f.text));
    }
    (system, u)
}

pub fn parse_week(text: &str) -> Option<Vec<String>> {
    let v = json_obj(text)?;
    let lines: Vec<String> = v
        .get("lines")?
        .as_array()?
        .iter()
        .filter_map(|l| l.as_str())
        .map(|l| clean_why(l.trim_start_matches(|c: char| c == '-' || c == '•' || c.is_whitespace()), 80))
        .filter(|l| !l.is_empty())
        .take(5)
        .collect();
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init(&c).unwrap();
        c
    }

    fn add(c: &Connection, title: &str, kind: &str, due: Option<&str>, created: &str) -> i64 {
        c.execute(
            "INSERT INTO items (raw, title, kind, due_at, next_remind_at, created_at) VALUES (?1, ?1, ?2, ?3, ?3, ?4)",
            params![title, kind, due, created],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    fn open1(c: &Connection, id: i64) -> Open {
        open_items(c).unwrap().into_iter().find(|i| i.id == id).unwrap()
    }

    #[test]
    fn local_levels() {
        let c = mem();
        let now = at("2026-12-01 10:00");
        let a = add(&c, "给 GB-LC 报价", "deadline", Some("2026-12-02 18:00:00"), "2026-11-30 09:00:00");
        let b = add(&c, "整理桌面", "remind", Some("2026-12-08 09:00:00"), "2026-11-30 09:00:00");
        let d = add(&c, "看看新的 CRM", "none", None, "2026-11-30 09:00:00");
        let e = add(&c, "IL-SLA 付款跟进", "none", None, "2026-11-30 09:00:00");
        let f = add(&c, "更新报表", "remind", Some("2026-11-30 09:00:00"), "2026-11-29 09:00:00");
        assert_eq!(local_prio(&open1(&c, a), now).0, "high");
        assert_eq!(local_prio(&open1(&c, b), now).0, "low");
        assert_eq!(local_prio(&open1(&c, d), now).0, "low");
        assert_eq!(local_prio(&open1(&c, e), now).0, "mid");
        assert_eq!(local_prio(&open1(&c, f), now).0, "mid");
    }

    #[test]
    fn user_and_ai_prio_win() {
        let c = mem();
        let now = at("2026-12-01 10:00");
        let a = add(&c, "整理桌面", "none", None, "2026-11-30 09:00:00");
        let rows = prio_batch(&c, now).unwrap();
        let p = parse_prio(r#"好的 {"items":[{"id":"1","level":"高","why":"老板要的"},{"id":99,"level":"低"}]}"#, &rows, now);
        assert_eq!(p.len(), 1);
        store_prio(&c, p, now).unwrap();
        let m = prio_map(&c, now).unwrap();
        assert_eq!(m[&a], Prio { level: "high".into(), why: "老板要的".into(), src: "ai".into() });
        assert!(!prio_ai_due(&c, now + Duration::minutes(30)).unwrap());
        // 标题改了：AI 的作废，回到本地规则，过 10 分钟要重判
        c.execute("UPDATE items SET title = '整理桌面和抽屉' WHERE id = ?1", [a]).unwrap();
        assert_eq!(prio_map(&c, now).unwrap()[&a].src, "rule");
        assert!(prio_ai_due(&c, now + Duration::minutes(11)).unwrap());
        // 用户自己设的最优先
        c.execute("UPDATE items SET prio = 'mid' WHERE id = ?1", [a]).unwrap();
        assert_eq!(prio_map(&c, now).unwrap()[&a].level, "mid");
        assert_eq!(prio_map(&c, now).unwrap()[&a].src, "user");
    }

    #[test]
    fn workdays() {
        let d = Days::from_json(r#"{"off":{"2026-10-01":"国庆"},"work":{"2026-10-10":"国庆"}}"#);
        assert!(!d.is_workday(NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()));
        assert!(d.is_workday(NaiveDate::from_ymd_opt(2026, 10, 10).unwrap()));
        assert!(!d.is_workday(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()));
        assert!(d.is_workday(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()));
    }

    #[test]
    fn overload_moves_low_ones() {
        let c = mem();
        let now = at("2026-12-01 08:00");
        let days = Days::default();
        let hi = add(&c, "给 GB-LC 报价", "deadline", Some("2026-12-01 18:00:00"), "2026-11-30 09:00:00");
        let mut low = Vec::new();
        for n in 0..4 {
            low.push(add(&c, &format!("整理资料 {n}"), "remind", Some(&format!("2026-12-01 1{n}:00:00")), "2026-11-30 09:00:00"));
        }
        // 3 件以内不提醒
        let o = overloads(&c, now, 3, &days).unwrap();
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].count, 5);
        assert_eq!(o[0].moves.len(), 2);
        assert!(o[0].moves.iter().all(|m| m.id != hi));
        // 挪到明天（周三），时刻不变
        assert!(o[0].moves[0].to.starts_with("2026-12-02 13:00"), "{:?}", o[0].moves);
        for m in &o[0].moves {
            move_to(&c, m.id, parse_dt(&m.to).unwrap(), now).unwrap();
        }
        assert!(overloads(&c, now, 3, &days).unwrap().is_empty());
        // 点过「不用」：件数没变多就不再提醒
        add(&c, "再来一件", "remind", Some("2026-12-01 17:00:00"), "2026-11-30 09:00:00");
        assert_eq!(overloads(&c, now, 3, &days).unwrap().len(), 1);
        kv_set(&c, "overload-ok:2026-12-01", "4").unwrap();
        assert!(overloads(&c, now, 3, &days).unwrap().is_empty());
        assert!(overloads(&c, now, 0, &days).unwrap().is_empty());
        // 挪动不算往后推
        let p: i64 = c.query_row("SELECT postponed FROM items WHERE id = ?1", [low[3]], |r| r.get(0)).unwrap();
        assert_eq!(p, 0);
    }

    #[test]
    fn suggest_days_for_unscheduled() {
        let c = mem();
        // 周二上午
        let now = at("2026-12-01 10:00");
        let days = Days::default();
        add(&c, "GB-LC 样品寄出", "remind", Some("2026-12-03 10:00:00"), "2026-11-30 09:00:00");
        for n in 0..3 {
            add(&c, &format!("今天的事 {n}"), "remind", Some("2026-12-01 15:00:00"), "2026-11-30 09:00:00");
        }
        let a = add(&c, "问 GB-LC 样品反馈", "none", None, "2026-11-20 09:00:00");
        let b = add(&c, "整理名片", "none", None, "2026-11-21 09:00:00");
        let idea = add(&c, "以后可以研究一下短视频", "none", None, "2026-11-22 09:00:00");
        let s = suggest_local(&c, now, 8, &days).unwrap();
        let sa = s.iter().find(|x| x.id == a).unwrap();
        assert_eq!(sa.date, "2026-12-03");
        assert!(sa.why.contains("GB-LC"));
        let sb = s.iter().find(|x| x.id == b).unwrap();
        assert_ne!(sb.date, "2026-12-01");
        assert!(!s.iter().any(|x| x.id == idea));
        // AI 的建议
        let (_, user, rows) = sugg_prompt(&c, now, 8, &days).unwrap();
        assert!(user.contains("整理名片"));
        let p = parse_sugg(&format!(r#"{{"items":[{{"id":{b},"date":"2026-12-04","why":"周五空"}},{{"id":{a},"date":null}},{{"id":{a},"date":"2025-01-01"}}]}}"#), &rows, now);
        store_sugg(&c, p, &rows, now).unwrap();
        let s = suggestions(&c, now, 8, &days).unwrap();
        let sb = s.iter().find(|x| x.id == b).unwrap();
        assert_eq!((sb.date.as_str(), sb.ai), ("2026-12-04", true));
        assert!(!s.iter().any(|x| x.id == a), "AI 说先不用排的不给建议");
        // 点了「不用」
        dismiss(&c, &format!("sugg:{b}"), now + Duration::days(7)).unwrap();
        assert!(!suggestions(&c, now, 8, &days).unwrap().iter().any(|x| x.id == b));
    }

    #[test]
    fn weekly_facts() {
        let c = mem();
        let now = at("2026-12-07 10:00");
        add(&c, "给 GB-LC 报价", "remind", Some("2026-11-10 09:00:00"), "2026-11-09 09:00:00");
        c.execute("UPDATE items SET done = 1, done_at = '2026-11-10 10:00:00'", []).unwrap();
        add(&c, "GB-LC 合同", "none", None, "2026-11-12 09:00:00");
        let x = add(&c, "L-SLA-261126-FT 发货", "remind", Some("2026-11-27 09:00:00"), "2026-11-26 09:00:00");
        c.execute("UPDATE items SET postponed = 3, category = '客户订单' WHERE id = ?1", [x]).unwrap();
        let f = week_facts(&c, now).unwrap();
        let all: Vec<&str> = f.iter().map(|l| l.text.as_str()).collect();
        assert!(all.iter().any(|t| t.starts_with("GB-LC 已经三周没动静了")), "{all:?}");
        assert!(all.iter().any(|t| t.contains("L-SLA-261126-FT")), "{all:?}");
        assert!(all.iter().any(|t| t.contains("推了三次以上")), "{all:?}");
        assert_eq!(parse_week("```json\n{\"lines\":[\"- GB-LC 三周没动静\",\"\"]}\n```"), Some(vec!["GB-LC 三周没动静".to_string()]));
    }
}
