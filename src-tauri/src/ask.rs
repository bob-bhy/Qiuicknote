//! 一句话改待办（「把 IL-SLA 的跟进改到周五」）和随口问（「GB-LC 最近我都做了什么」）。
//! 先用本地规则判断这句话是新记一条、要改已有的、还是在提问；
//! 改和问都先在本地找出相关的待办，有 AI 时交给 AI 理解和回答，没有 AI 就用本地规则。
//! 改动一律先给用户确认，确认后才写进数据库。

use crate::assist::{clean_brief, codes_of, rel_day, WD};
use crate::db::Item;
use crate::plan;
use crate::timeparse::{self, cn_num, fmt_dt, parse_dt, Kind};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use regex::Regex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

// ---------- 判断这句话要做什么 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    New,
    Edit,
    Ask,
}

/// 开头是这些词的，一定是新记一条
static RE_NEW_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(提醒我?|记得|别忘了?|帮我记|记一下|记下)").unwrap());
/// 「问一下 GB-LC 要几台？」是要去做的事，不是在问软件：问句前面出现这些动作词就当成新的一条
static RE_TODO_VERB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(问|找|联系|打电话|打给|催|确认|告诉|通知|回复|核对|了解|研究|看看|查一下|查查)").unwrap()
});
static RE_ASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(做了|干了|记了|记过|跟进了|完成了|忙了|办了|聊了|谈了|搞定了)(些)?(什么|啥|哪些|几件|多少)",
        r"|(有|还有|剩|剩下)(什么|啥|哪些|几件|几个|几条|多少)",
        r"|(多久|几天|多长时间)没",
        r"|(进展|情况|进度)(怎么样|如何)",
        r"|(什么时候|哪天|几号|几点)",
        r"|怎么样了?$|(吗|么|呢|没有)$",
    ))
    .unwrap()
});
/// 「把……」后面跟着这些动作，就是要改已有的待办
static RE_BA_EDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[把将].{1,40}?(改到|改成|改为|改在|推到|推迟|推后|往后推|挪到|移到|延到|延后|延期|顺延|提前|调到|调整到|换到|删|去掉|完成|做完|搞定|标记|标成|放进|放到|设为|设成|打勾)").unwrap()
});
/// 不用「把」也能看出是改时间：「IL-SLA 跟进推到周五」「GB-LC 报价推迟一天」
static RE_MOVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(推迟到|推后到|往后推到|推到|延后到|延期到|顺延到|延到|挪到|移到|提前到|改到|改在|调整到|调到|(推迟|推后|往后推|延后|顺延|提前)了?\s*[0-9一二两三四五六七八九十]+\s*个?(天|日|周|星期|礼拜|小时|钟头))").unwrap()
});
/// 「GB-LC 报价搞定了」：说某件事做完了
static RE_DONE_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(做完了|搞定了|完成了|弄完了|办完了|已完成|已搞定|已做完|已处理|处理完了)[。！!]?$").unwrap()
});

pub fn intent(text: &str) -> Intent {
    let t = text.trim();
    if t.is_empty() || RE_NEW_PREFIX.is_match(t) {
        return Intent::New;
    }
    if RE_BA_EDIT.is_match(t) {
        return Intent::Edit;
    }
    if is_question(t) {
        return Intent::Ask;
    }
    if RE_MOVE.is_match(t) {
        return Intent::Edit;
    }
    if RE_DONE_END.is_match(t) && timeparse::parse(t, chrono::Local::now().naive_local()).date.is_none() {
        return Intent::Edit;
    }
    Intent::New
}

fn is_question(t: &str) -> bool {
    let body = t.replace("问题", "题");
    let pos = if body.ends_with('？') || body.ends_with('?') {
        Some(body.len())
    } else {
        RE_ASK.find(&body).map(|m| m.start())
    };
    match pos {
        Some(p) => !RE_TODO_VERB.is_match(&body[..p]),
        None => false,
    }
}

// ---------- 找出说的是哪条待办 ----------

const STOP: [&str; 16] = [
    "那条", "这条", "那个", "这个", "那件事", "这件事", "一下", "全部", "所有", "待办", "提醒", "事情", "事儿", "的", "都", "了",
];

fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

/// 去掉代号和虚词，剩下的中文按两个字一组拆开，英文数字按词，用来和待办标题比对
fn keys(text: &str) -> (Vec<String>, Vec<String>) {
    let mut s = text.to_string();
    for c in codes_of(text) {
        s = s.replace(&c, " ").replace(&c.to_lowercase(), " ");
    }
    for w in STOP {
        s = s.replace(w, " ");
    }
    let mut grams = Vec::new();
    let mut words = Vec::new();
    let mut run: Vec<char> = Vec::new();
    let mut word = String::new();
    let flush_run = |run: &mut Vec<char>, grams: &mut Vec<String>| {
        for w in run.windows(2) {
            let g: String = w.iter().collect();
            if !grams.contains(&g) {
                grams.push(g);
            }
        }
        run.clear();
    };
    for ch in s.chars() {
        if is_cjk(ch) {
            run.push(ch);
        } else {
            flush_run(&mut run, &mut grams);
        }
        if ch.is_ascii_alphanumeric() {
            word.push(ch.to_ascii_uppercase());
        } else {
            if word.len() >= 2 && !words.contains(&word) {
                words.push(word.clone());
            }
            word.clear();
        }
    }
    flush_run(&mut run, &mut grams);
    if word.len() >= 2 && !words.contains(&word) {
        words.push(word);
    }
    (grams, words)
}

fn hay(it: &Item) -> String {
    format!("{} {} {}", it.title, it.raw, it.note).to_uppercase()
}

/// 这条待办和这句话对得上几分：代号 3 分，英文词 2 分，两个字的词 1 分
fn score(it: &Item, codes: &[String], grams: &[String], words: &[String]) -> (bool, i64) {
    let h = hay(it);
    let code_hit = codes.iter().filter(|c| h.contains(c.as_str())).count() as i64;
    let w = words.iter().filter(|w| h.contains(w.as_str())).count() as i64;
    let g = grams.iter().filter(|g| h.contains(g.as_str())).count() as i64;
    (code_hit > 0, code_hit * 3 + w * 2 + g)
}

fn due_key(it: &Item) -> String {
    it.due_at.clone().unwrap_or_else(|| "9999".into())
}

// ---------- 改待办 ----------

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// 改之前的样子
    pub item: Item,
    /// due 改时间 / done 标记完成 / someday 放进待安排 / rename 改标题 / delete 删除
    pub action: String,
    pub kind: Kind,
    pub due_at: Option<String>,
    pub title: String,
    /// 默认勾上
    pub pick: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EditOut {
    pub changes: Vec<Change>,
    pub note: String,
    pub ai: bool,
}

/// 用户确认后要执行的改动
#[derive(Debug, Clone, Deserialize)]
pub struct Apply {
    pub id: i64,
    pub action: String,
    pub kind: Option<String>,
    pub due_at: Option<String>,
    pub title: Option<String>,
}

static RE_SHIFT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(推迟|推后|往后推|延后|顺延|延期|提前)了?\s*([0-9一二两三四五六七八九十]+)\s*个?(天|日|周|星期|礼拜|小时|钟头)").unwrap()
});
/// 「把 GB-LC 的订单取消」是要去做的事，所以「取消」不算删除待办
const DELETE: [&str; 4] = ["删掉", "删除", "删了", "去掉"];
const SOMEDAY: [&str; 10] = ["放进待安排", "放到待安排", "放待安排", "放进稍后处理", "放到稍后处理", "放稍后处理", "改成不定时间", "不定时间", "先放着", "以后再说"];
const MOVE: [&str; 20] = [
    "推迟到", "推后到", "往后推到", "推到", "延后到", "延期到", "顺延到", "延到", "挪到", "移到", "提前到", "改到", "改在",
    "调整到", "调到", "换到", "改成", "改为", "设为", "设成",
];
const DONE: [&str; 17] = [
    "标记为完成", "标记完成", "标成完成", "打勾", "做完了", "搞定了", "完成了", "弄完了", "办完了", "处理完了", "已完成", "已搞定",
    "已做完", "已处理", "完成", "做完", "搞定",
];

struct Said {
    action: &'static str,
    target: String,
    tail: String,
    shift: Option<Duration>,
}

fn first_of(text: &str, words: &[&str]) -> Option<(usize, usize)> {
    words.iter().filter_map(|w| text.find(w).map(|p| (p, p + w.len()))).min_by_key(|&(p, e)| (p, usize::MAX - e))
}

fn split(text: &str) -> Option<Said> {
    let t = text.trim().trim_end_matches(['。', '！', '!', '.']);
    let mk = |action, p: usize, e: usize, shift| Said {
        action,
        target: t[..p].to_string(),
        tail: t[e..].to_string(),
        shift,
    };
    if let Some(c) = RE_SHIFT.captures(t) {
        let m = c.get(0).unwrap();
        let n = cn_num(&c[2]).unwrap_or(1) as i64;
        let d = match &c[3] {
            "小时" | "钟头" => Duration::hours(n),
            "周" | "星期" | "礼拜" => Duration::days(7 * n),
            _ => Duration::days(n),
        };
        let d = if &c[1] == "提前" { -d } else { d };
        return Some(mk("due", m.start(), m.end(), Some(d)));
    }
    if let Some((p, e)) = first_of(t, &DELETE) {
        return Some(mk("delete", p, e, None));
    }
    if let Some((p, e)) = first_of(t, &SOMEDAY) {
        return Some(mk("someday", p, e, None));
    }
    if let Some((p, e)) = first_of(t, &MOVE) {
        return Some(mk("due", p, e, None));
    }
    if let Some((p, e)) = first_of(t, &DONE) {
        return Some(mk("done", p, e, None));
    }
    None
}

fn hm(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

/// 按用户说的新时间算出这条待办的新时间。只说日期就保留原来的时刻，只说时刻就保留原来的日期。
fn new_time(it: &Item, tail: &str, shift: Option<Duration>, now: NaiveDateTime) -> Option<(Kind, NaiveDateTime)> {
    let old = it.due_at.as_deref().and_then(parse_dt).filter(|_| it.kind != Kind::None);
    let keep = if it.kind == Kind::None { Kind::Remind } else { it.kind };
    if let Some(d) = shift {
        let base = old.unwrap_or_else(|| {
            timeparse::plan_with(&Default::default(), now, true).due_at.unwrap_or(now)
        });
        return Some((keep, base + d));
    }
    let p = timeparse::parse(tail, now);
    let kind = if p.deadline { Kind::Deadline } else { keep };
    let default_t = if kind == Kind::Deadline { hm(18, 0) } else { hm(9, 0) };
    let today = now.date();
    let due = match (p.date, p.time) {
        (Some(d), Some(t)) => d.and_time(t),
        (Some(d), None) => d.and_time(old.map(|o| o.time()).unwrap_or(default_t)),
        (None, Some(t)) => {
            let d = old.map(|o| o.date()).filter(|&d| d >= today).unwrap_or(today);
            if d == today && t <= now.time() {
                (d + Duration::days(1)).and_time(t)
            } else {
                d.and_time(t)
            }
        }
        (None, None) => return None,
    };
    Some((kind, due))
}

fn strip_quotes(s: &str) -> String {
    s.trim().trim_matches(|c: char| "「」『』“”\"'：:，, ".contains(c)).trim().to_string()
}

/// 本地规则：找出要改的待办和改法
pub fn edit_local(items: &[Item], text: &str, now: NaiveDateTime) -> EditOut {
    let none = |note: &str| EditOut { changes: vec![], note: note.into(), ai: false };
    let Some(said) = split(text) else {
        return none("没看懂要怎么改。可以这样说：把 IL-SLA 的跟进改到周五、GB-LC 报价推迟一天、把报销那条标记完成。");
    };
    let target = said.target.trim().trim_start_matches(['把', '将']).trim().to_string();
    let open: Vec<&Item> = items.iter().filter(|i| !i.done).collect();
    let all = ["都", "全部", "所有", "这些"].iter().any(|w| target.contains(w));
    let mut cands: Vec<(&Item, i64)> = Vec::new();
    if ["刚才", "刚记", "刚刚", "上一条", "最后一条", "最新一条"].iter().any(|w| target.contains(w)) {
        if let Some(it) = open.iter().max_by_key(|i| (i.created_at.clone(), i.id)) {
            cands.push((it, 1));
        }
    } else {
        let codes = codes_of(&target);
        let (grams, words) = keys(&target);
        for it in &open {
            let (code_hit, s) = score(it, &codes, &grams, &words);
            let ok = if codes.is_empty() { s > 0 } else { code_hit };
            if ok {
                cands.push((it, s));
            }
        }
    }
    if cands.is_empty() {
        return none("没找到对得上的待办。换个说法试试，比如带上客户代号或标题里的词。");
    }
    let best = cands.iter().map(|c| c.1).max().unwrap_or(0);
    if !all {
        cands.retain(|c| c.1 == best);
    }
    cands.sort_by_key(|(i, s)| (-s, due_key(i), i.id));
    cands.truncate(8);
    let mut changes = Vec::new();
    let mut bad_time = false;
    for (n, (it, _)) in cands.iter().enumerate() {
        let mut c = Change {
            item: (*it).clone(),
            action: said.action.into(),
            kind: it.kind,
            due_at: it.due_at.clone(),
            title: it.title.clone(),
            pick: all || n == 0,
        };
        match said.action {
            "due" => match new_time(it, &said.tail, said.shift, now) {
                Some((k, d)) => {
                    c.kind = k;
                    c.due_at = Some(fmt_dt(d));
                }
                None if text.trim().starts_with(['把', '将']) && !strip_quotes(&said.tail).is_empty() => {
                    c.action = "rename".into();
                    c.title = strip_quotes(&said.tail);
                }
                None => {
                    bad_time = true;
                    continue;
                }
            },
            "someday" => {
                c.kind = Kind::None;
                c.due_at = None;
            }
            _ => {}
        }
        changes.push(c);
    }
    if changes.is_empty() && bad_time {
        return none("没看懂要改到什么时候。可以这样说：改到周五、改到明天下午 3 点、推迟一天。");
    }
    let note = if changes.len() > 1 && !all {
        format!("有 {} 条都对得上，勾选要改的。", changes.len())
    } else {
        String::new()
    };
    EditOut { changes, note, ai: false }
}

fn when(it_kind: Kind, due: Option<&str>, today: NaiveDate) -> String {
    match (it_kind, due.and_then(parse_dt)) {
        (Kind::None, _) | (_, None) => "不定时间".into(),
        (k, Some(d)) => format!(
            "{} {}{}",
            rel_day(d.date(), today),
            d.format("%H:%M"),
            if k == Kind::Deadline { " 前" } else { "" }
        ),
    }
}

/// 给 AI 看的待办：和这句话对得上的排前面
fn ranked<'a>(items: &'a [Item], text: &str, open_only: bool, cap: usize) -> Vec<&'a Item> {
    let codes = codes_of(text);
    let (grams, words) = keys(text);
    let mut v: Vec<(&Item, i64)> = items
        .iter()
        .filter(|i| !open_only || !i.done)
        .map(|i| (i, score(i, &codes, &grams, &words).1))
        .collect();
    v.sort_by_key(|(i, s)| (-s, i.done, due_key(i), -i.id));
    v.into_iter().take(cap).map(|(i, _)| i).collect()
}

pub fn edit_prompt(items: &[Item], text: &str, now: NaiveDateTime) -> (String, String, Vec<i64>) {
    let system = "你帮用户用一句话修改已有的待办。根据用户的话，从下面的待办里找出要改的，以及怎么改。\n\
只输出一个 JSON 对象，不要输出其他文字，格式：\n\
{\"changes\":[{\"id\":12,\"action\":\"due\",\"datetime\":\"2026-12-04 10:00\",\"deadline\":false,\"title\":\"\"}],\"reply\":\"一句话说明改了什么\"}\n\
action 只能是：due（改时间，datetime 填新的时间，格式 YYYY-MM-DD HH:MM；「周五前」这类要在某时间前完成的 deadline 为 true）、\
done（标记完成）、someday（放进待安排，不定时间）、rename（改标题，新标题填在 title）、delete（删除）。\n\
规则：只说了日期没说时刻的，保留原来的时刻；「推迟一天」「提前两小时」按原来的时间推算；\
「刚才那条」指最近记的一条；只改用户说到的待办，用户说「都」才改多条；对不上就返回空的 changes，并在 reply 里说明。"
        .to_string();
    let today = now.date();
    let list = ranked(items, text, true, 80);
    let mut u = format!(
        "现在是 {}（{}）。\n用户现有的待办：\n",
        now.format("%Y-%m-%d %H:%M"),
        WD[today.weekday().num_days_from_monday() as usize]
    );
    for i in &list {
        let due = i.due_at.as_deref().and_then(parse_dt);
        let t = match (i.kind, due) {
            (Kind::None, _) | (_, None) => "不定时间".to_string(),
            (Kind::Deadline, Some(d)) => format!("{} 前完成", d.format("%Y-%m-%d %H:%M")),
            (_, Some(d)) => format!("{} 提醒", d.format("%Y-%m-%d %H:%M")),
        };
        u.push_str(&format!("- id={} | {} | {} | 记于 {}\n", i.id, i.title, t, &i.created_at[..16.min(i.created_at.len())]));
    }
    if list.is_empty() {
        u.push_str("（没有没完成的待办）\n");
    }
    u.push_str(&format!("\n用户说：{text}"));
    (system, u, list.iter().map(|i| i.id).collect())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AiChange {
    id: i64,
    action: String,
    datetime: Option<String>,
    deadline: Option<bool>,
    title: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AiEdit {
    changes: Vec<AiChange>,
    reply: String,
}

/// 解析 AI 的回复，只认给它看过的待办
pub fn parse_edit(content: &str, items: &[Item], shown: &[i64]) -> Option<EditOut> {
    let s = content.find('{')?;
    let e = content.rfind('}')?;
    let out: AiEdit = serde_json::from_str(content.get(s..=e)?).ok()?;
    let mut changes: Vec<Change> = Vec::new();
    for c in out.changes {
        if !shown.contains(&c.id) || changes.iter().any(|x| x.item.id == c.id) {
            continue;
        }
        let Some(it) = items.iter().find(|i| i.id == c.id && !i.done) else { continue };
        let mut ch = Change {
            item: it.clone(),
            action: c.action.clone(),
            kind: it.kind,
            due_at: it.due_at.clone(),
            title: it.title.clone(),
            pick: true,
        };
        match c.action.as_str() {
            "due" => {
                let Some(d) = c.datetime.as_deref().and_then(parse_dt) else { continue };
                ch.kind = match c.deadline {
                    Some(true) => Kind::Deadline,
                    Some(false) => Kind::Remind,
                    None if it.kind == Kind::None => Kind::Remind,
                    None => it.kind,
                };
                ch.due_at = Some(fmt_dt(d));
            }
            "someday" => {
                ch.kind = Kind::None;
                ch.due_at = None;
            }
            "rename" => {
                let t = strip_quotes(c.title.as_deref().unwrap_or(""));
                if t.is_empty() {
                    continue;
                }
                ch.title = t.chars().take(60).collect();
            }
            "done" | "delete" => {}
            _ => continue,
        }
        changes.push(ch);
    }
    let reply: String = out.reply.trim().chars().take(120).collect();
    Some(EditOut { changes, note: reply, ai: true })
}

// ---------- 随口问 ----------

#[derive(Debug, Clone, Serialize)]
pub struct PlanHit {
    pub week: String,
    pub section: String,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AskOut {
    pub answer: String,
    pub ai: bool,
    /// 相关的待办（界面上列在回答下面）
    pub items: Vec<Item>,
    pub lines: Vec<PlanHit>,
}

pub fn load_lines(conn: &Connection, now: NaiveDateTime) -> rusqlite::Result<Vec<PlanHit>> {
    let since = plan::week_key(now.date() - Duration::days(70));
    let mut st = conn.prepare(
        "SELECT week, section, text, done FROM plan_lines WHERE deleted = 0 AND week >= ?1 ORDER BY week DESC, pos, id",
    )?;
    let rows = st.query_map([since], |r| {
        Ok(PlanHit { week: r.get(0)?, section: r.get(1)?, text: r.get(2)?, done: r.get::<_, i64>(3)? != 0 })
    })?;
    rows.collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// 按时间：哪天有什么事
    Due,
    /// 做了什么
    Done,
    /// 记了什么
    Created,
}

/// 问的是哪段时间：[start, end)
fn range_of(text: &str, now: NaiveDateTime) -> Option<(NaiveDate, NaiveDate, String)> {
    let today = now.date();
    let mon = plan::monday(today);
    let has = |ws: &[&str]| ws.iter().any(|w| text.contains(w));
    if has(&["上周", "上个星期", "上星期", "上礼拜"]) {
        return Some((mon - Duration::days(7), mon, "上周".into()));
    }
    if has(&["下周", "下个星期", "下星期", "下礼拜"]) && !RE_DAY_IN_WEEK.is_match(text) {
        return Some((mon + Duration::days(7), mon + Duration::days(14), "下周".into()));
    }
    if has(&["这周", "本周", "这个星期", "这星期", "本星期", "这礼拜"]) && !RE_DAY_IN_WEEK.is_match(text) {
        return Some((mon, mon + Duration::days(7), "这周".into()));
    }
    if has(&["这个月", "本月", "这月"]) {
        let first = today.with_day(1).unwrap();
        let next = if first.month() == 12 {
            NaiveDate::from_ymd_opt(first.year() + 1, 1, 1).unwrap()
        } else {
            NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1).unwrap()
        };
        return Some((first, next, "这个月".into()));
    }
    if has(&["昨天", "昨日"]) {
        let d = today - Duration::days(1);
        return Some((d, today, "昨天".into()));
    }
    let p = timeparse::parse(text, now);
    if let Some(d) = p.date {
        return Some((d, d + Duration::days(1), rel_day(d, today)));
    }
    None
}

static RE_DAY_IN_WEEK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(周|星期|礼拜)[一二三四五六日天1-7]").unwrap());
static RE_Q_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(最近|近来|这几天|我|都|有|还有|剩下|剩|什么|啥|哪些|几件|几个|几条|多少|做了|干了|记了|记过|完成了|完成|忙了|办了|没做|没有|要做|要|该|吗|么|呢|的|了|事情|事儿|事|待办|情况|进展|进度|怎么样|如何|什么时候|哪天|几号|几点|多久|几天|一下|帮我|看看|查|问|今天|明天|后天|昨天|这周|本周|上周|下周|这个月|本月|[？?，,。！!\s])").unwrap()
});

fn mode_of(text: &str) -> Mode {
    if ["做了", "干了", "完成了", "完成", "忙了", "办了", "搞定", "做完"].iter().any(|w| text.contains(w)) {
        Mode::Done
    } else if ["记了", "记过", "记的"].iter().any(|w| text.contains(w)) {
        Mode::Created
    } else {
        Mode::Due
    }
}

fn day_of(s: Option<&str>) -> Option<NaiveDate> {
    s.and_then(parse_dt).map(|d| d.date())
}

fn quote_list(list: &[&Item], n: usize, today: NaiveDate, with_time: bool) -> String {
    let mut s: String = list
        .iter()
        .take(n)
        .map(|i| {
            if with_time && !i.done {
                format!("「{}」（{}）", i.title, when(i.kind, i.due_at.as_deref(), today))
            } else {
                format!("「{}」", i.title)
            }
        })
        .collect::<Vec<_>>()
        .join("");
    if list.len() > n {
        s.push('等');
    }
    s
}

/// 本地找出和问题相关的待办、周计划，再拼一个简单的回答
pub fn ask_local(items: &[Item], lines: &[PlanHit], text: &str, now: NaiveDateTime) -> AskOut {
    let today = now.date();
    let codes = codes_of(text);
    let range = range_of(text, now);
    let mode = mode_of(text);
    let in_range = |d: Option<NaiveDate>| match (&range, d) {
        (Some((s, e, _)), Some(d)) => d >= *s && d < *e,
        (Some(_), None) => false,
        (None, _) => true,
    };
    let by_mode = |i: &Item| match mode {
        Mode::Done => i.done && in_range(day_of(i.done_at.as_deref())),
        Mode::Created => in_range(day_of(Some(&i.created_at))),
        Mode::Due => in_range(if i.kind == Kind::None { None } else { day_of(i.due_at.as_deref()) }),
    };
    let keywords: Vec<String> = if codes.is_empty() {
        let mut t = text.to_string();
        for c in &codes {
            t = t.replace(c.as_str(), " ");
        }
        RE_Q_WORDS
            .replace_all(&t, " ")
            .split_whitespace()
            .filter(|w| w.chars().count() >= 2)
            .map(|w| w.to_uppercase())
            .collect()
    } else {
        vec![]
    };
    let about = |s: &str| {
        let h = s.to_uppercase();
        if !codes.is_empty() {
            codes.iter().any(|c| h.contains(c.as_str()))
        } else {
            keywords.iter().any(|k| h.contains(k.as_str()))
        }
    };
    let topic = !codes.is_empty() || !keywords.is_empty();
    let mut hits: Vec<&Item> = items
        .iter()
        .filter(|i| !topic || about(&hay(i)))
        .filter(|i| {
            if range.is_some() || !topic {
                by_mode(i)
            } else {
                // 只问某个客户、没说时间：最近 60 天的动静和还没做的
                !i.done || day_of(i.done_at.as_deref()).map(|d| d >= today - Duration::days(60)).unwrap_or(false)
            }
        })
        .collect();
    hits.sort_by_key(|i| (i.done, if i.done { std::cmp::Reverse(i.done_at.clone()) } else { std::cmp::Reverse(None) }, due_key(i)));
    let open: Vec<&Item> = hits.iter().copied().filter(|i| !i.done).collect();
    let done: Vec<&Item> = hits.iter().copied().filter(|i| i.done).collect();
    let this_week = plan::week_key(today);
    let plan_hits: Vec<PlanHit> = if topic {
        lines.iter().filter(|l| about(&l.text)).take(8).cloned().collect()
    } else {
        vec![]
    };

    let label = if !codes.is_empty() {
        codes.join("、")
    } else if !keywords.is_empty() {
        format!("「{}」", keywords.join(" "))
    } else {
        String::new()
    };
    let when_label = match (&range, mode) {
        (Some(r), _) => r.2.clone(),
        (None, Mode::Done) => "最近".into(),
        _ => String::new(),
    };
    let mut parts: Vec<String> = Vec::new();
    if !topic && range.is_none() {
        // 什么都没指明：说说整体情况
        let all_open: Vec<&Item> = items.iter().filter(|i| !i.done).collect();
        let over = all_open
            .iter()
            .filter(|i| i.kind != Kind::None && i.due_at.as_deref().and_then(parse_dt).map(|d| d < now).unwrap_or(false))
            .count();
        let tod = all_open
            .iter()
            .filter(|i| i.kind != Kind::None && day_of(i.due_at.as_deref()) == Some(today))
            .count();
        let answer = format!("现在还有 {} 件没做，其中 {over} 件已过期、{tod} 件今天要做。", all_open.len());
        let mut list = all_open;
        list.sort_by_key(|i| due_key(i));
        return AskOut { answer, ai: false, items: list.into_iter().take(8).cloned().collect(), lines: vec![] };
    }
    match (mode, range.is_some()) {
        (Mode::Done, _) => {
            if done.is_empty() {
                parts.push(format!("{when_label}还没有完成的记录"));
            } else {
                parts.push(format!("{when_label}完成了 {} 件：{}", done.len(), quote_list(&done, 3, today, false)));
            }
            if !open.is_empty() && range.is_none() {
                parts.push(format!("还有 {} 件没做：{}", open.len(), quote_list(&open, 2, today, true)));
            }
        }
        (Mode::Created, _) => {
            if hits.is_empty() {
                parts.push(format!("{when_label}没有记过"));
            } else {
                parts.push(format!("{when_label}记了 {} 条：{}", hits.len(), quote_list(&hits, 3, today, false)));
            }
        }
        (Mode::Due, true) => {
            if open.is_empty() && done.is_empty() {
                parts.push(format!("{when_label}没有排定的事"));
            } else {
                if !open.is_empty() {
                    parts.push(format!("{when_label}有 {} 件事：{}", open.len(), quote_list(&open, 3, today, true)));
                }
                if !done.is_empty() {
                    parts.push(format!("{}已经做完 {} 件", if open.is_empty() { when_label.as_str() } else { "" }, done.len()));
                }
            }
        }
        (Mode::Due, false) => {
            if hits.is_empty() && plan_hits.is_empty() {
                parts.push("最近没有相关的记录".into());
            } else {
                if !done.is_empty() {
                    parts.push(format!("最近完成了 {} 件：{}", done.len(), quote_list(&done, 3, today, false)));
                }
                if !open.is_empty() {
                    parts.push(format!("还有 {} 件没做：{}", open.len(), quote_list(&open, 2, today, true)));
                }
            }
        }
    }
    if let Some(l) = plan_hits.iter().find(|l| l.week == this_week) {
        parts.push(format!("本周计划里有「{}」{}", l.text, if l.done { "（已完成）" } else { "" }));
    }
    if !codes.is_empty() && range.is_none() {
        let last = items
            .iter()
            .filter(|i| about(&hay(i)))
            .flat_map(|i| [day_of(Some(&i.created_at)), day_of(i.done_at.as_deref())])
            .flatten()
            .max();
        if let Some(d) = last {
            let n = (today - d).num_days();
            parts.push(if n <= 0 { "今天刚有过动静".into() } else { format!("上次动静是 {n} 天前") });
        }
    }
    let lead = if label.is_empty() { String::new() } else { format!("{label}：") };
    let answer = format!("{lead}{}。", parts.join("；"));
    AskOut { answer, ai: false, items: hits.into_iter().take(12).cloned().collect(), lines: plan_hits }
}

fn fact_line(i: &Item, today: NaiveDate) -> String {
    let st = if i.done {
        format!("已完成 {}", i.done_at.as_deref().and_then(parse_dt).map(|d| format!("{}月{}日", d.month(), d.day())).unwrap_or_default())
    } else {
        format!("没做 · {}", when(i.kind, i.due_at.as_deref(), today))
    };
    let c = parse_dt(&i.created_at).map(|d| format!("{}月{}日记", d.month(), d.day())).unwrap_or_default();
    format!("- [{st}] {}（{c}）", i.title)
}

/// 让 AI 回答的提示词。local 是本地找出来的相关记录；找不到时给 AI 看最近的全部待办。
pub fn ask_prompt(items: &[Item], local: &AskOut, text: &str, now: NaiveDateTime) -> (String, String) {
    let system = "你是用户的销售助理，根据下面这些待办和周计划记录回答用户的问题。\n\
要求：2 到 4 句话，不超过 150 个字；只根据给出的记录回答，没有相关记录就直说没有，不要编造；\
客户代号和单号原样保留；说到日期用「周三」「12月2日」这样的说法；不要用 Markdown、列表或表情符号；直接输出回答。"
        .to_string();
    let today = now.date();
    let mut u = format!(
        "现在是 {}（{}）。\n用户问：{text}\n\n",
        now.format("%Y-%m-%d %H:%M"),
        WD[today.weekday().num_days_from_monday() as usize]
    );
    let list: Vec<&Item> = if local.items.len() >= 2 {
        u.push_str("相关的待办：\n");
        local.items.iter().collect()
    } else {
        u.push_str("用户最近的待办（没完成的和最近 30 天的）：\n");
        let since = fmt_dt(now - Duration::days(30));
        let mut v: Vec<&Item> = items
            .iter()
            .filter(|i| !i.done || i.created_at >= since || i.done_at.as_deref().map(|d| d >= since.as_str()).unwrap_or(false))
            .collect();
        v.sort_by_key(|i| (i.done, due_key(i)));
        v.truncate(100);
        v
    };
    for i in &list {
        u.push_str(&fact_line(i, today));
        u.push('\n');
    }
    if list.is_empty() {
        u.push_str("（没有）\n");
    }
    if !local.lines.is_empty() {
        u.push_str("相关的周计划：\n");
        for l in &local.lines {
            u.push_str(&format!("- {} {}：{}{}\n", l.week, l.section, l.text, if l.done { "（已完成）" } else { "" }));
        }
    }
    u.push_str(&format!("\n本地规则的初步回答（仅供参考）：{}", local.answer));
    (system, u)
}

pub fn clean_answer(text: &str) -> Option<String> {
    clean_brief(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::timeparse::plan_for;

    fn t(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }
    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        c
    }
    fn add(c: &Connection, title: &str, kind: Kind, due: Option<&str>, created: &str) -> i64 {
        let p = plan_for(kind, due.map(t), t(created));
        db::insert(c, title, title, &p, t(created)).unwrap()
    }

    #[test]
    fn intents() {
        use Intent::*;
        for (s, want) in [
            ("把 IL-SLA 的跟进改到周五", Edit),
            ("IL-SLA 跟进推到下周一", Edit),
            ("GB-LC 报价推迟一天", Edit),
            ("把报销那条标记完成", Edit),
            ("GB-LC 报价搞定了", Edit),
            ("把刚才那条删掉", Edit),
            ("GB-LC 最近我都做了什么", Ask),
            ("明天有什么事？", Ask),
            ("这周完成了哪些", Ask),
            ("IL-SLA 多久没跟进了", Ask),
            ("GB-LC 的报价发了吗", Ask),
            ("下周三给 GB-LC 报价", New),
            ("问一下 GB-LC 要几台？", New),
            ("明天问 IL-SLA 什么时候发货", New),
            ("提醒我把报价单改到新版", New),
            ("研究一下有什么新的服务器方案", New),
            ("周五前 L-SLA-261126-FT 要发货", New),
            ("下周把报价单改成新版", New),
            ("把报价单调整一下发给 GB-LC", New),
            ("把 GB-LC 的订单取消", New),
        ] {
            assert_eq!(intent(s), want, "{s}");
        }
    }

    #[test]
    fn edit_rules() {
        let c = mem();
        let now = t("2026-11-30 10:00:00"); // 周一
        let a = add(&c, "跟进 IL-SLA", Kind::Remind, Some("2026-12-01 10:30:00"), "2026-11-28 09:00:00");
        let b = add(&c, "GB-LC 报价", Kind::Deadline, Some("2026-12-02 18:00:00"), "2026-11-28 09:10:00");
        let r = add(&c, "交 11 月报销", Kind::None, None, "2026-11-29 09:00:00");
        let items = db::recent(&c, now - Duration::days(120)).unwrap();

        // 只说了日期：保留原来的时刻
        let o = edit_local(&items, "把 IL-SLA 的跟进改到周五", now);
        assert_eq!(o.changes.len(), 1);
        assert_eq!(o.changes[0].item.id, a);
        assert_eq!(o.changes[0].due_at.as_deref(), Some("2026-12-04 10:30:00"));
        assert_eq!(o.changes[0].kind, Kind::Remind);

        // 推迟一天：按原来的时间推
        let o = edit_local(&items, "GB-LC 报价推迟一天", now);
        assert_eq!(o.changes[0].item.id, b);
        assert_eq!(o.changes[0].due_at.as_deref(), Some("2026-12-03 18:00:00"));
        assert_eq!(o.changes[0].kind, Kind::Deadline);

        // 不定时间的改成有时间：变成提醒
        let o = edit_local(&items, "把报销改到明天下午3点", now);
        assert_eq!(o.changes[0].item.id, r);
        assert_eq!(o.changes[0].due_at.as_deref(), Some("2026-12-01 15:00:00"));
        assert_eq!(o.changes[0].kind, Kind::Remind);

        let o = edit_local(&items, "GB-LC 报价搞定了", now);
        assert_eq!((o.changes[0].item.id, o.changes[0].action.as_str()), (b, "done"));

        let o = edit_local(&items, "把刚才那条删掉", now);
        assert_eq!((o.changes[0].item.id, o.changes[0].action.as_str()), (r, "delete"));

        let o = edit_local(&items, "把 GB-LC 报价放进稍后处理", now);
        assert_eq!((o.changes[0].action.as_str(), o.changes[0].kind, o.changes[0].due_at.clone()), ("someday", Kind::None, None));

        let o = edit_local(&items, "把「交 11 月报销」改成「交 11 月和 12 月报销」", now);
        assert_eq!((o.changes[0].action.as_str(), o.changes[0].title.as_str()), ("rename", "交 11 月和 12 月报销"));

        let o = edit_local(&items, "把 XX-YY 的跟进改到周五", now);
        assert!(o.changes.is_empty() && o.note.contains("没找到"));

        // 两条都对得上：都列出来，只勾第一条；说「都」就全勾
        add(&c, "IL-SLA 寄样品", Kind::Remind, Some("2026-12-03 09:00:00"), "2026-11-29 10:00:00");
        let items = db::recent(&c, now - Duration::days(120)).unwrap();
        let o = edit_local(&items, "把 IL-SLA 改到下周一", now);
        assert_eq!(o.changes.len(), 2);
        assert_eq!(o.changes.iter().filter(|c| c.pick).count(), 1);
        let o = edit_local(&items, "把 IL-SLA 的都推迟一天", now);
        assert_eq!(o.changes.iter().filter(|c| c.pick).count(), 2);
    }

    #[test]
    fn parse_ai_edit() {
        let c = mem();
        let now = t("2026-11-30 10:00:00");
        let a = add(&c, "跟进 IL-SLA", Kind::Remind, Some("2026-12-01 10:30:00"), "2026-11-28 09:00:00");
        let items = db::recent(&c, now - Duration::days(120)).unwrap();
        let (_, u, shown) = edit_prompt(&items, "把 IL-SLA 的跟进改到周五", now);
        assert!(u.contains(&format!("id={a} | 跟进 IL-SLA | 2026-12-01 10:30 提醒")));
        let reply = format!(
            "```json\n{{\"changes\":[{{\"id\":{a},\"action\":\"due\",\"datetime\":\"2026-12-04 10:30\"}},{{\"id\":999,\"action\":\"done\"}}],\"reply\":\"改到周五 10:30\"}}\n```"
        );
        let o = parse_edit(&reply, &items, &shown).unwrap();
        assert_eq!(o.changes.len(), 1);
        assert_eq!(o.changes[0].due_at.as_deref(), Some("2026-12-04 10:30:00"));
        assert_eq!(o.note, "改到周五 10:30");
        assert!(parse_edit("没有 JSON", &items, &shown).is_none());
    }

    #[test]
    fn ask_rules() {
        let c = mem();
        let now = t("2026-11-30 10:00:00");
        add(&c, "GB-LC 报价", Kind::Deadline, Some("2026-12-02 18:00:00"), "2026-11-28 09:00:00");
        let d = add(&c, "给 GB-LC 寄样品", Kind::Remind, Some("2026-11-27 10:00:00"), "2026-11-26 09:00:00");
        db::complete(&c, d, t("2026-11-27 11:00:00")).unwrap();
        add(&c, "跟进 IL-SLA", Kind::Remind, Some("2026-12-01 10:30:00"), "2026-11-29 09:00:00");
        let items = db::recent(&c, now - Duration::days(120)).unwrap();

        let o = ask_local(&items, &[], "GB-LC 最近我都做了什么", now);
        assert_eq!(
            o.answer,
            "GB-LC：最近完成了 1 件：「给 GB-LC 寄样品」；还有 1 件没做：「GB-LC 报价」（后天 18:00 前）；上次动静是 2 天前。"
        );
        assert_eq!(o.items.len(), 2);

        let o = ask_local(&items, &[], "明天有什么事？", now);
        assert_eq!(o.answer, "明天有 1 件事：「跟进 IL-SLA」（明天 10:30）。");

        let o = ask_local(&items, &[], "上周完成了哪些", now);
        assert_eq!(o.answer, "上周完成了 1 件：「给 GB-LC 寄样品」。");

        let o = ask_local(&items, &[], "还有什么没做？", now);
        assert!(o.answer.starts_with("现在还有 2 件没做"), "{}", o.answer);

        let o = ask_local(&items, &[], "报价的事情怎么样了", now);
        assert!(o.answer.contains("「GB-LC 报价」"), "{}", o.answer);

        let (_, u) = ask_prompt(&items, &o, "报价的事情怎么样了", now);
        assert!(u.contains("用户问：报价的事情怎么样了"));
    }
}
