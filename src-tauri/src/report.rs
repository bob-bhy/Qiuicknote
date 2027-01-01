//! 0.24.0：一键生成中文工作日报、周报，方便发给领导或客户经理。
//!
//! 先按本地记录拼出一份（完成了什么、跟进到哪一步、在等谁、接下来做什么），一点就能复制；
//! 设置了 AI 可以再让 AI 改写得更通顺（只用记录里的事实，不编造）。

use crate::assist::{kv_get, kv_set, WD};
use crate::timeparse::{fmt_dt, parse_dt};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

const CN_NUM: [&str; 8] = ["一", "二", "三", "四", "五", "六", "七", "八"];
/// 每一部分最多列几条（太长了领导也不看）
const MAX_LINES: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Day,
    Week,
}

impl Kind {
    pub fn parse(s: &str) -> Kind {
        if s == "week" { Kind::Week } else { Kind::Day }
    }
    fn as_str(self) -> &'static str {
        match self {
            Kind::Day => "day",
            Kind::Week => "week",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Kind::Day => "日报",
            Kind::Week => "周报",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Report {
    /// day / week
    pub kind: String,
    /// 哪一天（周报是那一周的周一），YYYY-MM-DD
    pub date: String,
    /// 「12月2日 周三」「12月1日—12月7日」
    pub label: String,
    /// 是今天 / 本周
    pub current: bool,
    pub prev: String,
    /// 以后的还没发生，没有下一个
    pub next: Option<String>,
    /// 本地拼好的全文
    pub text: String,
    /// 一件记录都没有
    pub empty: bool,
    pub done: usize,
    pub follows: usize,
    pub waiting: usize,
    pub planned: usize,
}

fn md(d: NaiveDate) -> String {
    format!("{}月{}日", d.month(), d.day())
}

fn wd(d: NaiveDate) -> &'static str {
    WD[d.weekday().num_days_from_monday() as usize]
}

fn monday(d: NaiveDate) -> NaiveDate {
    crate::plan::monday(d)
}

/// 下一个工作日（周五、周六 → 下周一）
fn next_workday(d: NaiveDate) -> NaiveDate {
    let mut n = d + Duration::days(1);
    while n.weekday().num_days_from_monday() >= 5 {
        n += Duration::days(1);
    }
    n
}

struct Done {
    title: String,
    category: String,
}

fn done_between(conn: &Connection, a: NaiveDateTime, b: NaiveDateTime) -> rusqlite::Result<Vec<Done>> {
    let mut st = conn.prepare("SELECT title, category FROM items WHERE done = 1 AND done_at >= ?1 AND done_at < ?2 ORDER BY done_at, id")?;
    let rows = st.query_map(params![fmt_dt(a), fmt_dt(b)], |r| Ok(Done { title: r.get(0)?, category: r.get(1)? }))?;
    rows.collect()
}

struct Follow {
    title: String,
    texts: Vec<String>,
    count: usize,
    /// 待办现在的样子
    done: bool,
    due: Option<NaiveDateTime>,
    wait_on: String,
}

fn follows_between(conn: &Connection, a: NaiveDateTime, b: NaiveDateTime) -> rusqlite::Result<Vec<Follow>> {
    let mut st = conn.prepare(
        "SELECT l.item_id, l.text, i.title, i.done, CASE WHEN i.kind != 'none' THEN i.due_at END, i.wait_on
         FROM follow_logs l JOIN items i ON i.id = l.item_id
         WHERE l.at >= ?1 AND l.at < ?2 ORDER BY l.at, l.id",
    )?;
    let rows = st.query_map(params![fmt_dt(a), fmt_dt(b)], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)? != 0,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    let mut ids: Vec<i64> = Vec::new();
    let mut out: Vec<Follow> = Vec::new();
    for row in rows {
        let (id, text, title, done, due, wait_on) = row?;
        let k = match ids.iter().position(|&x| x == id) {
            Some(k) => k,
            None => {
                ids.push(id);
                out.push(Follow { title, texts: Vec::new(), count: 0, done, due: due.as_deref().and_then(parse_dt), wait_on });
                out.len() - 1
            }
        };
        let f = &mut out[k];
        f.count += 1;
        let t = text.trim().to_string();
        if !t.is_empty() && !f.texts.contains(&t) {
            f.texts.push(t);
        }
    }
    // 「跟进了一次」只在没有别的话时才写
    for f in out.iter_mut() {
        if f.texts.len() > 1 {
            f.texts.retain(|t| t != "跟进了一次");
        }
    }
    Ok(out)
}

struct Waiting {
    title: String,
    who: String,
    since: Option<NaiveDateTime>,
    due: Option<NaiveDateTime>,
}

fn waiting(conn: &Connection) -> rusqlite::Result<Vec<Waiting>> {
    let mut st = conn.prepare(
        "SELECT title, wait_on, wait_since, CASE WHEN kind != 'none' THEN due_at END FROM items
         WHERE done = 0 AND wait_on != '' ORDER BY COALESCE(due_at, '9999'), id",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Waiting {
            title: r.get(0)?,
            who: r.get(1)?,
            since: r.get::<_, Option<String>>(2)?.as_deref().and_then(parse_dt),
            due: r.get::<_, Option<String>>(3)?.as_deref().and_then(parse_dt),
        })
    })?;
    rows.collect()
}

struct Todo {
    title: String,
    due: NaiveDateTime,
    deadline: bool,
}

/// 没做完、在 end 之前要做的（在等回复的写在「等待反馈」里，这里不算）
fn todo_before(conn: &Connection, end: NaiveDateTime) -> rusqlite::Result<Vec<Todo>> {
    let e = fmt_dt(end);
    let mut st = conn.prepare(
        "SELECT title, due_at, kind FROM items
         WHERE done = 0 AND kind != 'none' AND due_at < ?1 AND wait_on = ''
         ORDER BY due_at, id",
    )?;
    let rows = st.query_map([&e], |r| {
        let due: String = r.get(1)?;
        let kind: String = r.get(2)?;
        Ok((r.get::<_, String>(0)?, due, kind))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (title, due, kind) = row?;
        if let Some(d) = parse_dt(&due) {
            out.push(Todo { title, due: d, deadline: kind == "deadline" });
        }
    }
    Ok(out)
}

fn plan_lines(conn: &Connection, week: &str) -> rusqlite::Result<Vec<(String, bool)>> {
    let mut st = conn.prepare("SELECT text, done FROM plan_lines WHERE week = ?1 AND deleted = 0 ORDER BY section, pos, id")?;
    let rows = st.query_map([week], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)))?;
    rows.collect()
}

fn follow_line(f: &Follow, today: NaiveDate) -> String {
    let mut s = f.title.clone();
    if !f.texts.is_empty() {
        s.push_str("：");
        s.push_str(&f.texts.join("；"));
    }
    let mut tail: Vec<String> = Vec::new();
    if f.count >= 2 {
        tail.push(format!("跟进 {} 次", f.count));
    }
    if f.done {
        tail.push("已完成".into());
    } else if let Some(d) = f.due.filter(|d| d.date() > today) {
        if f.wait_on.is_empty() {
            tail.push(format!("下次跟进 {}", md(d.date())));
        } else {
            tail.push(format!("{}再问", md(d.date())));
        }
    }
    if !tail.is_empty() {
        s.push_str(&format!("（{}）", tail.join("，")));
    }
    s
}

fn waiting_line(w: &Waiting, now: NaiveDateTime) -> String {
    let mut s = format!("{}：等{}回复", w.title, w.who);
    if let Some(since) = w.since {
        let days = (now.date() - since.date()).num_days();
        if days >= 1 {
            s.push_str(&format!("，已等 {days} 天"));
        }
    }
    if let Some(d) = w.due {
        if d.date() <= now.date() {
            s.push_str("，今天去问");
        } else {
            s.push_str(&format!("，{}再问", md(d.date())));
        }
    }
    s
}

fn numbered(lines: &[String]) -> String {
    let mut s = String::new();
    for (i, l) in lines.iter().take(MAX_LINES).enumerate() {
        s.push_str(&format!("{}. {l}\n", i + 1));
    }
    if lines.len() > MAX_LINES {
        s.push_str(&format!("……还有 {} 条\n", lines.len() - MAX_LINES));
    }
    s
}

struct Doc {
    parts: Vec<(String, String)>,
}

impl Doc {
    fn add(&mut self, head: String, body: String) {
        if !body.trim().is_empty() {
            self.parts.push((head, body));
        }
    }
    fn text(&self, title: &str, empty: &str) -> String {
        let mut s = format!("{title}\n");
        if self.parts.is_empty() {
            s.push_str(&format!("\n{empty}\n"));
        }
        for (i, (h, b)) in self.parts.iter().enumerate() {
            s.push_str(&format!("\n{}、{h}\n{b}", CN_NUM[i.min(7)]));
        }
        s.trim_end().to_string()
    }
}

/// 日报：那一天完成的、跟进的；今天的还带上在等的回复和明天的计划
pub fn day(conn: &Connection, d: NaiveDate, now: NaiveDateTime) -> rusqlite::Result<Report> {
    let today = now.date();
    let a = d.and_hms_opt(0, 0, 0).unwrap();
    let b = a + Duration::days(1);
    let current = d == today;
    let done = done_between(conn, a, b)?;
    let follows = follows_between(conn, a, b)?;
    let mut doc = Doc { parts: Vec::new() };
    doc.add(format!("{}完成（{} 件）", if current { "今日" } else { "当日" }, done.len()), numbered(&done.iter().map(|x| x.title.clone()).collect::<Vec<_>>()));
    doc.add("跟进进展".into(), numbered(&follows.iter().map(|f| follow_line(f, d)).collect::<Vec<_>>()));
    let (mut n_wait, mut n_plan) = (0, 0);
    if current {
        let w = waiting(conn)?;
        n_wait = w.len();
        doc.add("等待反馈".into(), numbered(&w.iter().map(|x| waiting_line(x, now)).collect::<Vec<_>>()));
        let nd = next_workday(d);
        let end = nd.and_hms_opt(0, 0, 0).unwrap() + Duration::days(1);
        let todo = todo_before(conn, end)?;
        // 今天还没到点的：「今天还要做」；已经过了点没做完的：顺延到明天
        let (later, next): (Vec<&Todo>, Vec<&Todo>) = todo.iter().partition(|t| t.due.date() == d && t.due > now);
        n_plan = next.len();
        let at = |t: &Todo| format!("{}{}", t.due.format("%H:%M"), if t.deadline { " 前" } else { "" });
        doc.add("今天还要做".into(), numbered(&later.iter().map(|t| format!("{}（{}）", t.title, at(t))).collect::<Vec<_>>()));
        let lines: Vec<String> = next
            .iter()
            .map(|t| {
                let when = if t.due.date() < nd {
                    "（没做完，顺延）".to_string()
                } else if t.deadline {
                    format!("（{}）", at(t))
                } else {
                    String::new()
                };
                format!("{}{when}", t.title)
            })
            .collect();
        let head = if nd == d + Duration::days(1) { "明日计划".to_string() } else { format!("{}计划", wd(nd)) };
        doc.add(head, numbered(&lines));
    }
    let title = format!("工作日报 · {}年{} {}", d.year(), md(d), wd(d));
    let empty = done.is_empty() && follows.is_empty();
    Ok(Report {
        kind: "day".into(),
        date: d.format("%Y-%m-%d").to_string(),
        label: format!("{} {}", md(d), wd(d)),
        current,
        prev: (d - Duration::days(1)).format("%Y-%m-%d").to_string(),
        next: (d < today).then(|| (d + Duration::days(1)).format("%Y-%m-%d").to_string()),
        text: doc.text(&title, "这一天还没有完成或跟进的记录。"),
        empty,
        done: done.len(),
        follows: follows.len(),
        waiting: n_wait,
        planned: n_plan,
    })
}

/// 周报：一周完成的（按分类）、跟进的、周计划完成情况；本周的还带上在等的回复和下周的安排
pub fn week(conn: &Connection, d: NaiveDate, categories: &[String], now: NaiveDateTime) -> rusqlite::Result<Report> {
    let today = now.date();
    let mon = monday(d);
    let sun = mon + Duration::days(6);
    let a = mon.and_hms_opt(0, 0, 0).unwrap();
    let b = a + Duration::days(7);
    let current = mon == monday(today);
    let done = done_between(conn, a, b)?;
    let follows = follows_between(conn, a, b)?;
    let mut doc = Doc { parts: Vec::new() };
    // 完成的按分类分组：设置里的顺序，没分类的放最后
    let mut body = String::new();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for x in &done {
        let c = if x.category.is_empty() { "其他".to_string() } else { x.category.clone() };
        match groups.iter_mut().find(|g| g.0 == c) {
            Some(g) => g.1.push(x.title.clone()),
            None => groups.push((c, vec![x.title.clone()])),
        }
    }
    let rank = |c: &str| categories.iter().position(|x| x == c).unwrap_or(usize::MAX);
    groups.sort_by_key(|g| rank(&g.0));
    if groups.len() == 1 {
        body = numbered(&groups[0].1);
    } else {
        for (c, l) in &groups {
            body.push_str(&format!("【{c}】\n{}", numbered(l)));
        }
    }
    doc.add(format!("本周完成（{} 件）", done.len()), body);
    doc.add("跟进进展".into(), numbered(&follows.iter().map(|f| follow_line(f, sun.min(today))).collect::<Vec<_>>()));
    let lines = plan_lines(conn, &mon.format("%Y-%m-%d").to_string())?;
    if !lines.is_empty() {
        let n = lines.iter().filter(|l| l.1).count();
        let left: Vec<String> = lines.iter().filter(|l| !l.1).map(|l| l.0.clone()).collect();
        let mut s = format!("完成 {n} / {} 项。\n", lines.len());
        if !left.is_empty() {
            s.push_str("没完成的：\n");
            s.push_str(&numbered(&left));
        }
        doc.add("周计划完成情况".into(), s);
    }
    let (mut n_wait, mut n_plan) = (0, 0);
    if current {
        let w = waiting(conn)?;
        n_wait = w.len();
        doc.add("等待反馈".into(), numbered(&w.iter().map(|x| waiting_line(x, now)).collect::<Vec<_>>()));
        let end = b + Duration::days(7);
        let todo: Vec<Todo> = todo_before(conn, end)?;
        n_plan = todo.len();
        let lines: Vec<String> = todo
            .iter()
            .map(|t| if t.due < b && t.due > now { format!("{}（本{}）", t.title, wd(t.due.date())) } else if t.due < b { format!("{}（本周没做完，顺延）", t.title) } else { format!("{} {}", wd(t.due.date()), t.title) })
            .collect();
        doc.add("下周计划".into(), numbered(&lines));
    }
    let title = format!("工作周报 · {}—{}", md(mon), md(sun));
    let empty = done.is_empty() && follows.is_empty() && lines.is_empty();
    Ok(Report {
        kind: "week".into(),
        date: mon.format("%Y-%m-%d").to_string(),
        label: format!("{}—{}", md(mon), md(sun)),
        current,
        prev: (mon - Duration::days(7)).format("%Y-%m-%d").to_string(),
        next: (!current && mon < today).then(|| (mon + Duration::days(7)).format("%Y-%m-%d").to_string()),
        text: doc.text(&title, "这一周还没有完成或跟进的记录。"),
        empty,
        done: done.len(),
        follows: follows.len(),
        waiting: n_wait,
        planned: n_plan,
    })
}

pub fn build(conn: &Connection, kind: Kind, d: NaiveDate, categories: &[String], now: NaiveDateTime) -> rusqlite::Result<Report> {
    match kind {
        Kind::Day => day(conn, d, now),
        Kind::Week => week(conn, d, categories, now),
    }
}

// ---------- AI 改写 ----------

pub fn prompt(kind: Kind, text: &str) -> (String, String) {
    let name = kind.name();
    let (done, plan) = match kind {
        Kind::Day => ("今日完成", "明日计划"),
        Kind::Week => ("本周完成", "下周计划"),
    };
    let sys = format!(
        r#"你帮一位外贸业务员写发给领导或客户经理的中文工作{name}。用户给你的是从他的待办软件里整理出来的记录。请改写成一份通顺、专业、简洁的{name}：
- 只用记录里有的事实，不要编造数字、进度、结论和原因；记录里没有的就不写。
- 单号、型号、客户代号、人名一字不改地保留。
- 结构：{done} / 跟进进展 / 等待反馈 / {plan}，没有内容的部分省略；周报可以保留周计划完成情况。每部分用"一、二、三"编号，每条一行，用"1. 2. 3."编号。
- 相近的事可以合并成一条；口语改成书面语，"跟进了一次"这种空话结合标题写清楚在跟进什么。
- 第一行是标题（保留原来的日期）。纯文本，不要用 Markdown 符号（# * ** 等），不要客套话、不要署名。"#
    );
    (sys, text.chars().take(8000).collect())
}

/// AI 回复：去掉代码块、Markdown 粗体和标题符号
pub fn clean_ai(text: &str) -> Option<String> {
    let mut s = text.trim().to_string();
    if s.starts_with("```") {
        s = s.lines().skip(1).filter(|l| !l.trim_start().starts_with("```")).collect::<Vec<_>>().join("\n");
    }
    let s = s.replace("**", "");
    let s: Vec<String> = s.lines().map(|l| l.trim_start_matches('#').trim_start_matches(' ').trim_end().to_string()).collect();
    let s = s.join("\n").trim().to_string();
    (s.chars().count() >= 10).then_some(s)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AiText {
    pub text: String,
    pub at: String,
    /// 写的时候依据的本地版本（之后记录变了就提示）
    pub base: String,
}

fn ai_key(kind: Kind, date: &str) -> String {
    format!("report:{}:{date}", kind.as_str())
}

pub fn load_ai(conn: &Connection, kind: Kind, date: &str) -> Option<AiText> {
    kv_get(conn, &ai_key(kind, date)).ok().flatten().and_then(|s| serde_json::from_str(&s).ok())
}

pub fn save_ai(conn: &Connection, kind: Kind, date: &str, a: &AiText) -> rusqlite::Result<()> {
    kv_set(conn, &ai_key(kind, date), &serde_json::to_string(a).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::follow;
    use crate::timeparse::{plan_for, Kind as TKind};

    fn dt(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }

    fn add(c: &Connection, title: &str, due: Option<&str>, at: NaiveDateTime) -> i64 {
        let plan = plan_for(if due.is_some() { TKind::Remind } else { TKind::None }, due.map(dt), at);
        db::insert(c, title, title, &plan, at).unwrap()
    }

    fn setup() -> (Connection, NaiveDateTime) {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        // 2026-12-02 周三 18:00
        (c, dt("2026-12-02 18:00:00"))
    }

    #[test]
    fn day_report_has_done_follow_waiting_and_plan() {
        let (c, now) = setup();
        let morning = dt("2026-12-02 09:00:00");
        let a = add(&c, "给 GB-LC 报价", Some("2026-12-02 10:00:00"), morning);
        db::complete(&c, a, dt("2026-12-02 11:00:00")).unwrap();
        db::set_category(&c, a, "重点跟进").unwrap();
        let b = add(&c, "BY-AV-261127-DL 发货", Some("2026-12-02 15:00:00"), morning);
        follow::follow_up(&c, b, dt("2026-12-05 09:00:00"), "采购说三天后到仓", "", dt("2026-12-02 15:30:00")).unwrap();
        let w = add(&c, "BE-DOU-261201-CIS 核价", Some("2026-12-02 09:00:00"), morning);
        follow::follow_up(&c, w, dt("2026-12-04 09:00:00"), "", "内部", dt("2026-11-30 10:00:00")).unwrap();
        add(&c, "找采购确认 Dell 价格", Some("2026-12-03 09:00:00"), morning);
        add(&c, "发 FR-NICO PI", Some("2026-12-02 16:00:00"), morning);
        add(&c, "下周的事", Some("2026-12-09 09:00:00"), morning);
        add(&c, "研究 WhatsApp 导出", None, morning);
        // 昨天完成的不算
        let y = add(&c, "昨天的事", Some("2026-12-01 09:00:00"), dt("2026-12-01 08:00:00"));
        db::complete(&c, y, dt("2026-12-01 10:00:00")).unwrap();

        let r = day(&c, now.date(), now).unwrap();
        assert!(r.current && !r.empty);
        assert_eq!((r.done, r.follows, r.waiting, r.planned), (1, 1, 1, 2));
        let t = &r.text;
        assert!(t.starts_with("工作日报 · 2026年12月2日 周三"), "{t}");
        assert!(t.contains("一、今日完成（1 件）\n1. 给 GB-LC 报价"), "{t}");
        assert!(t.contains("二、跟进进展\n1. BY-AV-261127-DL 发货：采购说三天后到仓（下次跟进 12月5日）"), "{t}");
        // 等的那条是 11-30 开始等的，今天的跟进记录里没有它
        assert!(t.contains("三、等待反馈\n1. BE-DOU-261201-CIS 核价：等内部回复，已等 2 天，12月4日再问"), "{t}");
        assert!(t.contains("四、明日计划\n1. 发 FR-NICO PI（没做完，顺延）\n2. 找采购确认 Dell 价格"), "{t}");
        // 白天写：今天还没到点的单独列「今天还要做」
        let noon = dt("2026-12-02 12:00:00");
        let t = day(&c, noon.date(), noon).unwrap().text;
        assert!(t.contains("今天还要做\n1. 发 FR-NICO PI（16:00）"), "{t}");
        assert!(t.contains("明日计划\n1. 找采购确认 Dell 价格"), "{t}");
        assert!(!t.contains("下周的事") && !t.contains("WhatsApp") && !t.contains("昨天的事"), "{t}");
        assert_eq!(r.prev, "2026-12-01");
        assert!(r.next.is_none());

        // 往前翻：昨天的日报只有完成的，没有计划
        let r = day(&c, dt("2026-12-01 00:00:00").date(), now).unwrap();
        assert!(!r.current);
        assert_eq!(r.next.as_deref(), Some("2026-12-02"));
        assert!(r.text.contains("当日完成（1 件）\n1. 昨天的事"), "{}", r.text);
        assert!(!r.text.contains("计划"));
        // 什么都没有的一天
        let r = day(&c, dt("2026-11-20 00:00:00").date(), now).unwrap();
        assert!(r.empty);
        assert!(r.text.contains("还没有完成或跟进的记录"));
    }

    #[test]
    fn friday_plans_for_monday() {
        let (c, _) = setup();
        let fri = dt("2026-12-04 18:00:00");
        add(&c, "周一给 IL-SLA 回电话", Some("2026-12-07 10:00:00"), fri);
        let r = day(&c, fri.date(), fri).unwrap();
        assert!(r.text.contains("周一计划\n1. 周一给 IL-SLA 回电话"), "{}", r.text);
    }

    #[test]
    fn week_report_groups_by_category_and_counts_plan() {
        let (c, now) = setup();
        let mon = dt("2026-11-30 09:00:00");
        for (t, cat) in [("给 GB-LC 报价", "重点跟进"), ("BY-AV 发货", "待发货"), ("交报销", "")] {
            let id = add(&c, t, Some("2026-11-30 10:00:00"), mon);
            db::set_category(&c, id, cat).unwrap();
            db::complete(&c, id, dt("2026-12-01 10:00:00")).unwrap();
        }
        let f = add(&c, "跟进 IL-SLA", Some("2026-12-01 10:00:00"), mon);
        follow::follow_up(&c, f, dt("2026-12-02 09:00:00"), "", "", dt("2026-12-01 11:00:00")).unwrap();
        follow::follow_up(&c, f, dt("2026-12-08 09:00:00"), "客户说下周下单", "", dt("2026-12-02 11:00:00")).unwrap();
        add(&c, "下周三给 TR-OK 报价", Some("2026-12-09 09:00:00"), mon);
        let week_key = "2026-11-30";
        crate::plan::add(&c, week_key, "重点跟进客户", &["GB-LC 报价".to_string(), "IL-SLA 下单".to_string()], None, mon).unwrap();
        let l = plan_lines(&c, week_key).unwrap();
        assert_eq!(l.len(), 2);
        let id: i64 = c.query_row("SELECT id FROM plan_lines WHERE text = 'GB-LC 报价'", [], |r| r.get(0)).unwrap();
        crate::plan::set_done(&c, id, true, now).unwrap();

        let cats: Vec<String> = ["待发货", "重点跟进"].iter().map(|s| s.to_string()).collect();
        let r = week(&c, now.date(), &cats, now).unwrap();
        let t = &r.text;
        assert!(t.starts_with("工作周报 · 11月30日—12月6日"), "{t}");
        // 分类按设置的顺序，没分类的叫「其他」放最后
        let a = t.find("【待发货】").unwrap();
        let b = t.find("【重点跟进】").unwrap();
        let o = t.find("【其他】").unwrap();
        assert!(a < b && b < o, "{t}");
        // 一周跟进两次：只写有内容的那句
        assert!(t.contains("1. 跟进 IL-SLA：客户说下周下单（跟进 2 次，下次跟进 12月8日）"), "{t}");
        assert!(t.contains("周计划完成情况\n完成 1 / 2 项。\n没完成的：\n1. IL-SLA 下单"), "{t}");
        assert!(t.contains("下周计划\n1. 周二 跟进 IL-SLA\n2. 周三 下周三给 TR-OK 报价"), "{t}");
        assert_eq!(r.prev, "2026-11-23");
        assert!(r.next.is_none());
        let r = week(&c, dt("2026-11-26 00:00:00").date(), &cats, now).unwrap();
        assert_eq!(r.next.as_deref(), Some("2026-11-30"));
        assert!(r.empty);
    }

    #[test]
    fn ai_text_cleanup_and_store() {
        assert_eq!(clean_ai("```\n## 工作日报\n**一、今日完成**\n1. 报价\n```").as_deref(), Some("工作日报\n一、今日完成\n1. 报价"));
        assert!(clean_ai("好的").is_none());
        let (c, _) = setup();
        assert!(load_ai(&c, Kind::Day, "2026-12-02").is_none());
        let a = AiText { text: "x".into(), at: "2026-12-02 18:00:00".into(), base: "b".into() };
        save_ai(&c, Kind::Day, "2026-12-02", &a).unwrap();
        assert_eq!(load_ai(&c, Kind::Day, "2026-12-02"), Some(a));
        assert!(load_ai(&c, Kind::Week, "2026-12-02").is_none());
        let (s, u) = prompt(Kind::Week, "工作周报");
        assert!(s.contains("周报") && s.contains("下周计划"));
        assert_eq!(u, "工作周报");
    }
}
