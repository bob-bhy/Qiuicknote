//! 0.24.0：AI 收件箱。
//!
//! 一次贴进来一大段：脑子里想到的好几件事、一封客户邮件、一段 WhatsApp / 微信聊天。
//! 拆成一条条待办（标题、单号、分类、建议时间、优先级），在列表里确认、改一改，再一次保存。
//! - 设置了 AI：让 AI 找出里面「我要做的事」，寒暄、签名、已经办完的不记；没说时间的给个建议时间。
//! - 没设置 AI（或者调不通）：按句子拆，每句照「记一条」的本地规则识别时间、优先级、分类。

use crate::ai::{self, AiOut};
use crate::assist::codes_of;
use crate::timeparse::{self, fmt_dt, parse_dt, Kind, Plan};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use regex::Regex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// 一次最多拆多少条、最多给 AI 看多少字
pub const MAX_ITEMS: usize = 30;
pub const MAX_CHARS: usize = 8000;

/// 拆出来的一条（还没保存）
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Draft {
    pub title: String,
    /// 原话里对应的那一句（保存成待办的「原话」）
    pub source: String,
    /// 单号、客户代号（显示用，标题里也有）
    pub order: String,
    pub kind: Kind,
    pub due_at: Option<String>,
    /// 原话没说时间，是 AI 建议的
    pub suggested: bool,
    pub category: String,
    /// high / mid / low，空的是没说
    pub prio: String,
    /// 重复规则（「每月 5 号对账」），空的是不重复
    pub repeat: String,
}

/// 前端确认后要保存的一条
#[derive(Debug, Clone, Deserialize)]
pub struct Save {
    pub title: String,
    #[serde(default)]
    pub source: String,
    /// remind / deadline / none
    #[serde(default)]
    pub kind: String,
    /// YYYY-MM-DD HH:MM[:SS]，没有就是不定时间
    #[serde(default)]
    pub due_at: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub prio: String,
    #[serde(default)]
    pub repeat: String,
}

// ---------- 本地规则：按句子拆 ----------

/// WhatsApp / 微信导出的聊天记录行首：「[2026/12/2 10:21] Kevin: 」「12/2/26, 10:21 - Kevin: 」「Kevin 10:21」
static RE_CHAT_HEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\[?\d{1,4}[/.\-年]\d{1,2}[/.\-月]\d{1,4}日?[,，]?\s*(?:上午|下午)?\d{1,2}:\d{2}(?::\d{2})?\s*(?:[AaPp]\.?[Mm]\.?)?\]?\s*(?:-\s*)?(?:[^:：\s][^:：]{0,30}[:：]\s*)?").unwrap()
});
/// 行首的编号、项目符号：「1.」「2、」「- 」「• 」「（3）」
static RE_BULLET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d{1,2}[.、)）]\s*|[（(]\d{1,2}[)）]\s*|[-*•·●○▪]\s*|[一二三四五六七八九十][、.]\s*)").unwrap());
/// 不是待办的寒暄、签名、客套
static RE_CHATTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^((?:hi|hello|hey|dear)(?:\s+[a-z\u4e00-\u9fff.]+){0,3}|thanks?( you)?( very much| so much)?|many thanks|best( regards)?|kind regards|regards|br|cheers|sincerely|yours.*|ok|okay|noted|sure|好的|好|嗯|收到|谢谢|多谢|感谢|您好|你好|早上好|下午好|晚上好|辛苦了|在吗)[\s,，.。!！~～]*$").unwrap()
});

fn clean_piece(s: &str) -> String {
    let s = RE_CHAT_HEAD.replace(s.trim(), "");
    let s = RE_BULLET.replace(s.trim(), "");
    s.trim().trim_matches(|c: char| "，,、:：".contains(c)).trim().to_string()
}

/// 「Mr.」「Dr.」「No.」「Co.」这类缩写后面的点不算句号
fn abbrev(before: &[char]) -> bool {
    let w: String = before.iter().rev().take_while(|c| c.is_ascii_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
    ["mr", "mrs", "ms", "dr", "no", "co", "ltd", "inc", "vs", "etc", "prof"].contains(&w.to_lowercase().as_str())
}

/// 把一大段话拆成一句一句：先按行，再按句号、问号、分号、感叹号
pub fn sentences(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = clean_piece(line);
        if line.is_empty() {
            continue;
        }
        let mut buf = String::new();
        let mut flush = |buf: &mut String| {
            let s = clean_piece(buf);
            buf.clear();
            if s.chars().filter(|c| c.is_alphanumeric()).count() >= 2 && !RE_CHATTER.is_match(&s) && !out.contains(&s) {
                out.push(s);
            }
        };
        let cs: Vec<char> = line.chars().collect();
        for (i, &c) in cs.iter().enumerate() {
            // 英文句号：只有后面是空格或结尾才算断句（「v2.1」「U.S.」不拆）
            let stop = "。！？；!?;\n".contains(c) || (c == '.' && cs.get(i + 1).map_or(true, |n| n.is_whitespace()) && !abbrev(&cs[..i]));
            if stop {
                flush(&mut buf);
            } else {
                buf.push(c);
            }
        }
        flush(&mut buf);
    }
    out.truncate(MAX_ITEMS);
    out
}

fn first_code(text: &str) -> String {
    codes_of(text).into_iter().next().unwrap_or_default()
}

/// 一句话照「记一条」的本地规则整理
pub fn draft_of(sentence: &str, now: NaiveDateTime, categories: &[String], no_time_today: bool) -> Draft {
    let parsed = timeparse::parse(sentence, now);
    let plan = timeparse::plan_with(&parsed, now, no_time_today);
    Draft {
        title: timeparse::clean_title(sentence, now).chars().take(60).collect(),
        source: sentence.chars().take(300).collect(),
        order: first_code(sentence),
        kind: plan.kind,
        due_at: plan.due_at.map(fmt_dt),
        suggested: false,
        category: timeparse::category_of(sentence, categories).unwrap_or_default(),
        prio: timeparse::prio_of(sentence).unwrap_or_default().to_string(),
        repeat: parsed.repeat.unwrap_or_default(),
    }
}

pub fn split_local(text: &str, now: NaiveDateTime, categories: &[String], no_time_today: bool) -> Vec<Draft> {
    sentences(text).iter().map(|s| draft_of(s, now, categories, no_time_today)).collect()
}

/// 粘进来的东西像不像好几件事（输入框里提示「拆成多条」用）
pub fn looks_multi(text: &str) -> bool {
    let t = text.trim();
    if t.lines().filter(|l| !l.trim().is_empty()).count() >= 2 {
        return true;
    }
    t.chars().count() >= 40 && sentences(t).len() >= 2
}

// ---------- AI ----------

const WEEKDAYS: [&str; 7] = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];

pub fn prompt(text: &str, now: NaiveDateTime, categories: &[String]) -> (String, String) {
    let wd = WEEKDAYS[now.weekday().num_days_from_monday() as usize];
    let sys = format!(
        r#"你是外贸业务员的待办整理助手。用户会贴进来一段随口说的话、一封客户邮件，或者一段 WhatsApp / 微信聊天记录。找出里面用户自己需要去做、要跟进、要等回复的事，每件事整理成一条待办。只输出一个 JSON 对象，不要输出任何其他文字。

现在是 {now}（{wd}）。一周从周一开始，"下周三"指下一个自然周的周三，"周三"指最近的一个还没过去的周三。

规则：
1. 只记"我"要做的事。邮件、聊天里对方请我做的事、我答应对方的事也要记。寒暄、签名、广告、已经办完的事、纯介绍性的信息不记。同一件事只记一条，最多 20 条。
2. title：20 字以内，以动作开头，只写要做的事。单号、型号、客户代号、人名（例如 FR-NICO-261202-FT、GB-LC、Kevin）一字不改地保留。标题里不要出现时间日期，也不要"提醒我""记得""比较重要"这类词。
3. order：这件事涉及的单号或客户代号，原样照抄；没有就是空字符串。
4. category：从这些分类里选一个最合适的：{cats}。都不合适就是空字符串。
5. time_kind："deadline" 表示要在某时间之前完成；"remind" 表示在某个时刻做或提醒；"none" 表示不定时间。
6. datetime：格式 "YYYY-MM-DD HH:MM"。原话说了时间就按原话（"上午"按 09:00，"中午"按 12:00，"下午"按 14:00，"晚上"按 20:00，"周末"按周六）；只说了日期没说时刻时填当天 09:00 并把 date_only 设为 true。原话没说时间但这件事要尽快办（客户在催、要回复、要报价、要发货），建议一个日子（今天或明天），date_only 设为 true、suggested 设为 true；不急的、只是想法的，time_kind 为 "none"、datetime 为 null。
7. priority：说了"重要""紧急""急""尽快"或客户在催的是 "high"；说了"不急""有空再"的是 "low"；其他是 ""。
8. source：这条待办对应的原文，照抄一句（40 字以内）。

输出格式示例：
{{"items":[{{"title":"核实 Nicolas 许可激活","order":"FR-NICO","category":"客户跟进","time_kind":"remind","datetime":"2026-12-04 09:00","date_only":true,"suggested":false,"priority":"","source":"法国客户Nicolas的许可周五跟进激活情况"}}]}}"#,
        now = now.format("%Y-%m-%d %H:%M"),
        cats = categories.join("、"),
    );
    let text: String = text.chars().take(MAX_CHARS).collect();
    (sys, text)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AiItem {
    title: String,
    order: String,
    category: String,
    time_kind: String,
    datetime: Option<String>,
    date_only: bool,
    suggested: bool,
    is_idea: bool,
    priority: String,
    source: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AiList {
    items: Vec<AiItem>,
}

/// 读 AI 的回复：{"items":[...]}，或者直接一个数组
pub fn parse_ai(content: &str, raw: &str, now: NaiveDateTime, categories: &[String]) -> Option<Vec<Draft>> {
    let list: Vec<AiItem> = {
        let obj = content.find('{').zip(content.rfind('}')).filter(|(a, b)| a < b);
        let arr = content.find('[').zip(content.rfind(']')).filter(|(a, b)| a < b);
        let from_obj = obj.and_then(|(a, b)| serde_json::from_str::<AiList>(&content[a..=b]).ok()).filter(|l| !l.items.is_empty());
        match from_obj {
            Some(l) => l.items,
            None => arr.and_then(|(a, b)| serde_json::from_str::<Vec<AiItem>>(&content[a..=b]).ok())?,
        }
    };
    let mut out: Vec<Draft> = Vec::new();
    for it in list.into_iter().take(MAX_ITEMS) {
        let source: String = if it.source.trim().is_empty() { it.title.trim().to_string() } else { it.source.trim().to_string() };
        let order = it.order.trim().to_string();
        let mut title = match it.title.trim() {
            "" => timeparse::clean_title(&source, now),
            t => {
                // AI 的标题万一还带着时间、「提醒我」，再去一遍
                let p = timeparse::parse(&source, now);
                if p.date.is_some() || p.time.is_some() { timeparse::clean_title(t, now) } else { timeparse::strip_filler(t) }
            }
        };
        if title.trim().is_empty() {
            continue;
        }
        // 单号要留在标题里（搜索、客户跟进都靠它）
        if !order.is_empty() && !title.to_uppercase().contains(&order.to_uppercase()) && (raw.contains(&order) || source.contains(&order)) {
            title = format!("{order} {title}");
        }
        let out_ai = AiOut {
            title: title.clone(),
            time_kind: it.time_kind.clone(),
            datetime: it.datetime.clone(),
            date_only: it.date_only,
            is_idea: it.is_idea,
            confident: true,
            ..Default::default()
        };
        let (mut parsed, _) = ai::to_parsed(&out_ai);
        // 重复的（「每月 5 号对账」）按本地规则排
        let local = timeparse::parse(&source, now);
        if local.repeat.is_some() {
            parsed = local.clone();
        }
        // AI 已经给了建议时间；它说不定时间的就放进待安排
        let plan: Plan = timeparse::plan_with(&parsed, now, false);
        let category = if categories.contains(&it.category.trim().to_string()) { it.category.trim().to_string() } else { String::new() };
        let prio = timeparse::prio_of(&source).map(str::to_string).unwrap_or_else(|| match it.priority.trim() {
            "high" => "high".into(),
            "low" => "low".into(),
            _ => String::new(),
        });
        let order = if order.is_empty() { first_code(&format!("{title} {source}")) } else { order };
        out.push(Draft {
            title: title.chars().take(60).collect(),
            source: source.chars().take(300).collect(),
            order,
            kind: plan.kind,
            due_at: plan.due_at.map(fmt_dt),
            suggested: it.suggested && plan.due_at.is_some() && local.date.is_none() && local.time.is_none(),
            category,
            prio,
            repeat: local.repeat.unwrap_or_default(),
        });
    }
    Some(out)
}

// ---------- 保存 ----------

fn due_of(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim().replace('T', " ");
    parse_dt(&s).or_else(|| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(9, 0, 0)))
}

/// 一次保存确认过的几条，返回新待办的编号。已经整理好了，不再交给 AI 整理。
pub fn save(conn: &Connection, list: &[Save], categories: &[String], now: NaiveDateTime) -> rusqlite::Result<Vec<i64>> {
    let mut ids = Vec::new();
    for s in list {
        let title: String = s.title.trim().chars().take(200).collect();
        if title.is_empty() {
            continue;
        }
        let due = s.due_at.as_deref().and_then(due_of);
        let kind = match (s.kind.as_str(), due) {
            (_, None) | ("none", _) => Kind::None,
            ("deadline", Some(_)) => Kind::Deadline,
            _ => Kind::Remind,
        };
        let plan = timeparse::plan_for(kind, due, now);
        let raw = if s.source.trim().is_empty() { title.clone() } else { s.source.trim().chars().take(500).collect() };
        let id = crate::db::insert(conn, &raw, &title, &plan, now)?;
        let cat = if categories.contains(&s.category) { s.category.clone() } else { String::new() };
        let prio = if ["high", "mid", "low"].contains(&s.prio.as_str()) { s.prio.clone() } else { String::new() };
        let repeat = if plan.due_at.is_some() && crate::repeat::Rule::parse(&s.repeat).is_some() { s.repeat.clone() } else { String::new() };
        conn.execute(
            "UPDATE items SET ai_status = 'done', category = ?2, prio = ?3, repeat_rule = ?4 WHERE id = ?1",
            params![id, cat, prio, repeat],
        )?;
        ids.push(id);
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    // 2026-12-02 周三 10:00
    fn now() -> NaiveDateTime {
        parse_dt("2026-12-02 10:00:00").unwrap()
    }

    fn cats() -> Vec<String> {
        ["待发货", "待付款", "重点跟进", "个人学习"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_brain_dump_into_sentences() {
        let text = "Kevin 的美国项目还在等当地报价，明天找货代问一下DDP成本。法国客户Nicolas的许可周五跟进激活情况。约旦客户已经在和承包商谈判了，记得问他需要SR还是LR。周末有空研究一下WhatsApp的数据导出。";
        let d = split_local(text, now(), &cats(), false);
        assert_eq!(d.len(), 4);
        assert_eq!(d[0].due_at.as_deref(), Some("2026-12-03 09:00:00"));
        assert!(!d[0].title.contains("明天"), "{}", d[0].title);
        assert_eq!(d[1].due_at.as_deref(), Some("2026-12-04 09:00:00"));
        assert!(d[1].title.contains("Nicolas"));
        // 没说时间、设置是放进待安排
        assert_eq!(d[2].kind, Kind::None);
        // 周末 → 周六；「有空研究一下」是想法也给了日子（原话说了周末）
        assert_eq!(d[3].due_at.as_deref().map(|s| &s[..10]), Some("2026-12-05"));
    }

    #[test]
    fn strips_chat_heads_bullets_and_chatter() {
        let text = "Hi Amy,\nDear Mr. Smith,\n[2026/12/2 10:21] Kevin: Hi\n[2026/12/2 10:22] Kevin: 明天把 PI 发我，比较急\n12/2/26, 10:30 - Amy: 好的\n1. 周五前给 GB-LC 报价\n- 跟进 BY-AV-261127-DL 发货\nBest regards\nThanks";
        let d = split_local(text, now(), &cats(), true);
        let titles: Vec<&str> = d.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(d.len(), 3, "{titles:?}");
        assert!(titles[0].contains("PI") && !titles[0].contains("Kevin"), "{titles:?}");
        assert_eq!(d[0].prio, "high");
        assert_eq!(d[1].kind, Kind::Deadline);
        assert_eq!(d[1].order, "GB-LC");
        assert_eq!(d[2].order, "BY-AV-261127-DL");
        // 没说时间、设置是今天 17:00
        assert_eq!(d[2].due_at.as_deref(), Some("2026-12-02 17:00:00"));
    }

    #[test]
    fn english_dots_inside_words_do_not_split() {
        let s = sentences("Upgrade to v2.1 for U.S.A customer. Send the quote tomorrow.");
        assert_eq!(s.len(), 2, "{s:?}");
        assert!(s[0].contains("v2.1"));
    }

    #[test]
    fn category_named_in_text() {
        let d = split_local("BE-DOU-261201-CIS 待发货，周四问采购到仓时间", now(), &cats(), true);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].category, "待发货");
    }

    #[test]
    fn looks_multi_detects_dumps() {
        assert!(!looks_multi("下周三给 GB-LC 报价"));
        assert!(!looks_multi("FR-NICO-261202-FT 本周五中午提醒我"));
        assert!(looks_multi("一件事\n另一件事"));
        assert!(looks_multi("明天找货代问一下 Kevin 项目的 DDP 成本。法国客户 Nicolas 的许可周五跟进激活情况。"));
    }

    #[test]
    fn reads_ai_reply() {
        let reply = r#"```json
{"items":[
 {"title":"核算 Kevin 项目 DDP 成本","order":"","category":"重点跟进","time_kind":"remind","datetime":"2026-12-03 09:00","date_only":true,"suggested":false,"priority":"","source":"明天找货代问一下DDP成本"},
 {"title":"周五中午提醒我核实许可激活","order":"FR-NICO","category":"不存在的分类","time_kind":"remind","datetime":"2026-12-04 12:00","date_only":false,"priority":"high","source":"FR-NICO 周五中午跟进许可激活"},
 {"title":"确认约旦项目 SFP 型号","order":"","category":"重点跟进","time_kind":"remind","datetime":"2026-12-02 09:00","date_only":true,"suggested":true,"priority":"","source":"记得问他需要SR还是LR"},
 {"title":"研究 WhatsApp 数据导出","order":"","category":"个人学习","time_kind":"none","datetime":null,"priority":"low","source":"周末有空研究一下"},
 {"title":"","source":""}
]}
```"#;
        let raw = "…… FR-NICO 周五中午跟进许可激活 ……";
        let d = parse_ai(reply, raw, now(), &cats()).unwrap();
        assert_eq!(d.len(), 4);
        assert_eq!(d[0].due_at.as_deref(), Some("2026-12-03 09:00:00"));
        assert!(!d[0].suggested);
        // 标题去掉时间话、补上单号；分类不在列表里就不填
        assert_eq!(d[1].title, "FR-NICO 核实许可激活");
        assert_eq!(d[1].due_at.as_deref(), Some("2026-12-04 12:00:00"));
        assert_eq!(d[1].category, "");
        assert_eq!(d[1].prio, "high");
        assert_eq!(d[1].order, "FR-NICO");
        // 建议的时间：今天（原话没说时间）
        assert!(d[2].suggested);
        assert_eq!(d[2].due_at.as_deref().map(|s| &s[..10]), Some("2026-12-02"));
        // 不定时间的进待安排
        assert_eq!(d[3].kind, Kind::None);
        assert_eq!(d[3].due_at, None);
        assert_eq!(d[3].prio, "low");
        // 直接一个数组也认
        let d = parse_ai(r#"[{"title":"给 GB-LC 报价","time_kind":"none"}]"#, "", now(), &cats()).unwrap();
        assert_eq!(d.len(), 1);
        assert!(parse_ai("我不知道", "", now(), &cats()).is_none());
    }

    #[test]
    fn saves_confirmed_drafts() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let list = vec![
            Save { title: "核实 FR-NICO 许可激活".into(), source: "法国客户Nicolas的许可周五跟进激活情况".into(), kind: "remind".into(), due_at: Some("2026-12-04T12:00".into()), category: "重点跟进".into(), prio: "high".into(), repeat: String::new() },
            Save { title: "给 GB-LC 报价".into(), source: String::new(), kind: "deadline".into(), due_at: Some("2026-12-05 18:00:00".into()), category: "乱写的".into(), prio: "x".into(), repeat: String::new() },
            Save { title: "研究 WhatsApp 数据导出".into(), source: String::new(), kind: "remind".into(), due_at: None, category: String::new(), prio: "low".into(), repeat: String::new() },
            Save { title: "每月对账".into(), source: "每月 5 号对账".into(), kind: "remind".into(), due_at: Some("2026-12-05 09:00".into()), category: String::new(), prio: String::new(), repeat: "monthly:5".into() },
            Save { title: "  ".into(), source: String::new(), kind: String::new(), due_at: None, category: String::new(), prio: String::new(), repeat: String::new() },
        ];
        let ids = save(&c, &list, &cats(), now()).unwrap();
        assert_eq!(ids.len(), 4);
        let a = db::get(&c, ids[0]).unwrap().unwrap();
        assert_eq!(a.raw, "法国客户Nicolas的许可周五跟进激活情况");
        assert_eq!(a.due_at.as_deref(), Some("2026-12-04 12:00:00"));
        assert_eq!(a.category, "重点跟进");
        assert_eq!(a.prio, "high");
        assert_eq!(a.ai_status, "done");
        let b = db::get(&c, ids[1]).unwrap().unwrap();
        assert_eq!(b.kind, Kind::Deadline);
        assert_eq!(b.category, "");
        let p: String = c.query_row("SELECT prio FROM items WHERE id = ?1", [ids[1]], |r| r.get(0)).unwrap();
        assert_eq!(p, "");
        assert_eq!(b.raw, "给 GB-LC 报价");
        let x = db::get(&c, ids[2]).unwrap().unwrap();
        assert_eq!(x.kind, Kind::None);
        assert!(x.due_at.is_none());
        let r = db::get(&c, ids[3]).unwrap().unwrap();
        assert_eq!(r.repeat, "monthly:5");
        // 不会再交给 AI 整理
        assert!(db::pending_ai(&c, now()).unwrap().is_empty());
    }
}
