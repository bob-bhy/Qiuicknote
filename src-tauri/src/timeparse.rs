//! 本地时间识别与提醒排期规则。
//!
//! 不依赖网络：先用这里的规则识别「下周三」「明天下午三点」之类的说法，
//! AI 整理结果回来后再用同一套排期规则（`plan`）算出提醒时间。

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const DT_FMT: &str = "%Y-%m-%d %H:%M:%S";

pub fn fmt_dt(d: NaiveDateTime) -> String {
    d.format(DT_FMT).to_string()
}

pub fn parse_dt(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    for f in [DT_FMT, "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(s, f) {
            return Some(d);
        }
    }
    None
}

fn hm(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

fn at(d: NaiveDate, h: u32, m: u32) -> NaiveDateTime {
    d.and_time(hm(h, m))
}

/// 待办的时间类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// 在某个时刻提醒（「下午三点打电话」）
    Remind,
    /// 某时间之前要完成（「周五前报价」），会提前一天提醒
    Deadline,
    /// 没有时间的想法，不提醒
    None,
}

impl Kind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::Remind => "remind",
            Kind::Deadline => "deadline",
            Kind::None => "none",
        }
    }
    pub fn parse(s: &str) -> Kind {
        match s {
            "deadline" => Kind::Deadline,
            "none" => Kind::None,
            _ => Kind::Remind,
        }
    }
}

/// 从一句话里识别出的时间信息。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub date: Option<NaiveDate>,
    pub time: Option<NaiveTime>,
    pub deadline: bool,
    pub idea: bool,
    /// 重复规则（见 repeat.rs），比如「每月 5 号对账」是 monthly:5
    pub repeat: Option<String>,
}

/// 排期结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub kind: Kind,
    pub due_at: Option<NaiveDateTime>,
    pub next_remind_at: Option<NaiveDateTime>,
    /// 原话没说时间、用了默认时间（需要用户确认）
    pub defaulted: bool,
}

const NUM: &str = "[0-9零〇一二两三四五六七八九十]{1,3}";
const PERIOD: &str = "早上|早晨|上午|中午|下午|傍晚|晚上|今晚|明晚|今早|明早";

static RE_YMD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{4})[-/年.](\d{1,2})[-/月.](\d{1,2})[日号]?").unwrap());
static RE_MD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"({NUM})\s*月\s*({NUM})\s*[日号]?")).unwrap());
static RE_NDAYS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"({NUM})\s*天[以之]?后")).unwrap());
static RE_REL_TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("({NUM}|半)个?(小时|分钟)[以之]?后")).unwrap());
static RE_WEEK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(下下个?|下个?|本|这个?)?(?:周|星期|礼拜)([一二三四五六日天七1-7])").unwrap()
});
static RE_WEEKEND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(下下个?|下个?|本|这个?)?周末").unwrap());
static RE_NEXT_WEEK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(下下个?|下个?)(?:周|星期|礼拜)").unwrap());
static RE_REL_DAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(大后天|后天|明天|明日|明早|明晚|今天|今日|今早|今晚)").unwrap()
});
static RE_MONTH_END: LazyLock<Regex> = LazyLock::new(|| Regex::new("(下个?)?月[底末]").unwrap());
static RE_DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"({NUM})\s*[号日]")).unwrap());
static RE_COLON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{1,2})[:：](\d{2})").unwrap());
static RE_CN_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!("({PERIOD})?\\s*({NUM})\\s*点(半|整|\\s*{NUM}\\s*分?)?")).unwrap()
});
static RE_PERIOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("({PERIOD})")).unwrap());
static RE_DEADLINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(截止|最晚|最迟|(?i:ddl)|(?i:deadline)|到期)").unwrap());
static RE_IDEA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(研究一下|研究下|想法|以后可以|有空|看看|也许|或许|考虑一下|可以试试|灵感|点子|以后再说)")
        .unwrap()
});

fn cn_digit(c: char) -> Option<u32> {
    Some(match c {
        '零' | '〇' => 0,
        '一' => 1,
        '二' | '两' => 2,
        '三' => 3,
        '四' => 4,
        '五' => 5,
        '六' => 6,
        '七' => 7,
        '八' => 8,
        '九' => 9,
        _ => return None,
    })
}

/// 解析阿拉伯数字或「三」「十二」「二十三」这样的中文数字。
pub fn cn_num(s: &str) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let chars: Vec<char> = s.chars().collect();
    match chars.iter().position(|&c| c == '十') {
        None => {
            if chars.len() == 1 {
                cn_digit(chars[0])
            } else {
                None
            }
        }
        Some(p) => {
            let tens = match p {
                0 => 1,
                1 => cn_digit(chars[0])?,
                _ => return None,
            };
            let ones = match chars.len() - p - 1 {
                0 => 0,
                1 => cn_digit(chars[p + 1])?,
                _ => return None,
            };
            Some(tens * 10 + ones)
        }
    }
}

fn weekday_num(s: &str) -> u32 {
    match s {
        "一" | "1" => 1,
        "二" | "2" => 2,
        "三" | "3" => 3,
        "四" | "4" => 4,
        "五" | "5" => 5,
        "六" | "6" => 6,
        _ => 7,
    }
}

fn weeks_ahead(prefix: &str) -> i64 {
    if prefix.starts_with("下下") {
        2
    } else if prefix.starts_with('下') {
        1
    } else {
        0
    }
}

fn last_day_of_month(y: i32, m: u32) -> NaiveDate {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).unwrap() - Duration::days(1)
}

fn find_date(text: &str, today: NaiveDate) -> Option<(NaiveDate, usize)> {
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);

    if let Some(c) = RE_YMD.captures(text) {
        let d = NaiveDate::from_ymd_opt(
            c[1].parse().ok()?,
            c[2].parse().ok()?,
            c[3].parse().ok()?,
        );
        if let Some(d) = d {
            return Some((d, c.get(0)?.end()));
        }
    }
    if let Some(c) = RE_MD.captures(text) {
        if let (Some(m), Some(d)) = (cn_num(&c[1]), cn_num(&c[2])) {
            if let Some(mut dd) = NaiveDate::from_ymd_opt(today.year(), m, d) {
                if dd < today {
                    dd = NaiveDate::from_ymd_opt(today.year() + 1, m, d).unwrap_or(dd);
                }
                return Some((dd, c.get(0)?.end()));
            }
        }
    }
    if let Some(c) = RE_NDAYS.captures(text) {
        if let Some(n) = cn_num(&c[1]) {
            return Some((today + Duration::days(n as i64), c.get(0)?.end()));
        }
    }
    if let Some(c) = RE_WEEK.captures(text) {
        let prefix = c.get(1).map(|m| m.as_str()).unwrap_or("");
        let wd = weekday_num(&c[2]) as i64;
        let mut d = monday + Duration::days(weeks_ahead(prefix) * 7 + wd - 1);
        if prefix.is_empty() && d < today {
            d += Duration::days(7);
        }
        return Some((d, c.get(0)?.end()));
    }
    if let Some(c) = RE_WEEKEND.captures(text) {
        let prefix = c.get(1).map(|m| m.as_str()).unwrap_or("");
        let mut d = monday + Duration::days(weeks_ahead(prefix) * 7 + 5);
        if prefix.is_empty() && d < today {
            d += Duration::days(7);
        }
        return Some((d, c.get(0)?.end()));
    }
    if let Some(c) = RE_NEXT_WEEK.captures(text) {
        let d = monday + Duration::days(weeks_ahead(&c[1]) * 7);
        return Some((d, c.get(0)?.end()));
    }
    if let Some(c) = RE_REL_DAY.captures(text) {
        let n = match &c[1] {
            "大后天" => 3,
            "后天" => 2,
            "明天" | "明日" | "明早" | "明晚" => 1,
            _ => 0,
        };
        return Some((today + Duration::days(n), c.get(0)?.end()));
    }
    if let Some(c) = RE_MONTH_END.captures(text) {
        let next = c.get(1).is_some();
        let (y, m) = if next {
            if today.month() == 12 {
                (today.year() + 1, 1)
            } else {
                (today.year(), today.month() + 1)
            }
        } else {
            (today.year(), today.month())
        };
        return Some((last_day_of_month(y, m), c.get(0)?.end()));
    }
    if let Some(c) = RE_DAY.captures(text) {
        if let Some(n) = cn_num(&c[1]) {
            if let Some(mut d) = NaiveDate::from_ymd_opt(today.year(), today.month(), n) {
                if d < today {
                    let (y, m) = if today.month() == 12 {
                        (today.year() + 1, 1)
                    } else {
                        (today.year(), today.month() + 1)
                    };
                    d = NaiveDate::from_ymd_opt(y, m, n).unwrap_or(d);
                }
                return Some((d, c.get(0)?.end()));
            }
        }
    }
    None
}

fn period_default(p: &str) -> NaiveTime {
    match p {
        "中午" => hm(12, 0),
        "下午" => hm(14, 0),
        "傍晚" => hm(18, 0),
        "晚上" | "今晚" | "明晚" => hm(20, 0),
        _ => hm(9, 0),
    }
}

fn adjust_hour(h: u32, period: Option<&str>) -> u32 {
    match period {
        Some("下午" | "傍晚" | "晚上" | "今晚" | "明晚") if h < 12 => h + 12,
        Some("中午") if h <= 3 => h + 12,
        // 没说上午下午时，1~6 点按下午算（工作时间里的说法）
        None if (1..=6).contains(&h) => h + 12,
        _ => h,
    }
}

fn find_time(text: &str, period: Option<&str>) -> Option<(NaiveTime, usize)> {
    if let Some(c) = RE_COLON.captures(text) {
        let h: u32 = c[1].parse().ok()?;
        let m: u32 = c[2].parse().ok()?;
        let h = adjust_hour(h, period.or(Some("_")));
        return Some((NaiveTime::from_hms_opt(h, m, 0)?, c.get(0)?.end()));
    }
    for c in RE_CN_TIME.captures_iter(text) {
        let whole = c.get(0)?;
        let own_period = c.get(1).map(|m| m.as_str());
        // 「快一点」「早点」之类不是时间
        let prev = text[..whole.start()].chars().last();
        if own_period.is_none()
            && matches!(prev, Some('快' | '慢' | '早' | '晚' | '多' | '少' | '好' | '有' | '差' | '再'))
        {
            continue;
        }
        let Some(h) = cn_num(&c[2]) else { continue };
        let m = match c.get(3).map(|m| m.as_str()) {
            Some("半") => 30,
            Some("整") | None => 0,
            Some(s) => cn_num(s.trim().trim_end_matches('分').trim()).unwrap_or(0),
        };
        let h = adjust_hour(h, own_period.or(period));
        if let Some(t) = NaiveTime::from_hms_opt(h, m, 0) {
            return Some((t, whole.end()));
        }
    }
    period.map(|p| (period_default(p), 0))
}

/// 从一句话里识别时间。`now` 是记录的时刻（本地时间）。
pub fn parse(text: &str, now: NaiveDateTime) -> Parsed {
    let today = now.date();
    let mut p = Parsed::default();
    let mut ends: Vec<usize> = Vec::new();

    if let Some(c) = RE_REL_TIME.captures(text) {
        let minutes: i64 = if &c[1] == "半" {
            if &c[2] == "小时" {
                30
            } else {
                1
            }
        } else {
            let n = cn_num(&c[1]).unwrap_or(0) as i64;
            if &c[2] == "小时" {
                n * 60
            } else {
                n
            }
        };
        let dt = now + Duration::minutes(minutes);
        p.date = Some(dt.date());
        p.time = Some(hm(dt.hour(), dt.minute()));
        ends.push(c.get(0).unwrap().end());
    } else {
        let period = RE_PERIOD.find(text).map(|m| m.as_str());
        if let Some((d, e)) = find_date(text, today) {
            p.date = Some(d);
            ends.push(e);
        }
        if let Some((t, e)) = find_time(text, period) {
            p.time = Some(t);
            if e > 0 {
                ends.push(e);
            }
        }
    }

    p.deadline = RE_DEADLINE.is_match(text)
        || ends.iter().any(|&e| {
            let rest = text[e..].trim_start();
            rest.starts_with('前') || rest.starts_with("之前") || rest.starts_with("以前")
        });
    p.idea = RE_IDEA.is_match(text);
    // 重复的：第一次排在今天或以后第一个符合规则的日子
    if let Some(rule) = crate::repeat::detect(text) {
        let time = p.time.unwrap_or(if p.deadline { hm(18, 0) } else { hm(9, 0) });
        p.date = Some(crate::repeat::first_date(rule, time, now));
        p.repeat = Some(rule.as_string());
        p.idea = false;
    }
    p
}

/// 第一次提醒截止类待办：提前一天 9:00，或当天 9:00；都来不及就在截止前提醒。
pub fn first_deadline_reminder(due: NaiveDateTime, now: NaiveDateTime) -> NaiveDateTime {
    let d = due.date();
    let candidates = [
        at(d - Duration::days(1), 9, 0),
        at(d, 9, 0),
        due - Duration::hours(2),
        due - Duration::minutes(30),
    ];
    candidates
        .into_iter()
        .find(|&c| c > now && c < due)
        .unwrap_or(now)
}

/// 根据识别结果排出截止时间和第一次提醒时间。没说时间的按今天 17:00 提醒。
#[cfg(test)]
pub fn plan(p: &Parsed, now: NaiveDateTime) -> Plan {
    plan_with(p, now, true)
}

/// no_time_today：没说时间的待办是否按今天 17:00 提醒；false 就放进「稍后处理」不提醒。
pub fn plan_with(p: &Parsed, now: NaiveDateTime, no_time_today: bool) -> Plan {
    let today = now.date();
    if p.date.is_none() && p.time.is_none() {
        if p.idea || !no_time_today {
            return Plan { kind: Kind::None, due_at: None, next_remind_at: None, defaulted: false };
        }
        // 没说时间但要去做：今天 17:00，已过 17:00 就明天 9:00
        let due = if now.time() < hm(17, 0) {
            at(today, 17, 0)
        } else {
            at(today + Duration::days(1), 9, 0)
        };
        return Plan { kind: Kind::Remind, due_at: Some(due), next_remind_at: Some(due), defaulted: true };
    }
    let mut date = p.date.unwrap_or(today);
    if p.date.is_none() {
        if let Some(t) = p.time {
            if t <= now.time() {
                date += Duration::days(1);
            }
        }
    }
    if p.deadline {
        let due = date.and_time(p.time.unwrap_or(hm(18, 0)));
        Plan {
            kind: Kind::Deadline,
            due_at: Some(due),
            next_remind_at: Some(first_deadline_reminder(due, now)),
            defaulted: false,
        }
    } else {
        let due = date.and_time(p.time.unwrap_or(hm(9, 0)));
        Plan { kind: Kind::Remind, due_at: Some(due), next_remind_at: Some(due), defaulted: false }
    }
}

/// 用户手动改时间后重新排期。
pub fn plan_for(kind: Kind, due: Option<NaiveDateTime>, now: NaiveDateTime) -> Plan {
    match (kind, due) {
        (Kind::None, _) | (_, None) => {
            Plan { kind: Kind::None, due_at: None, next_remind_at: None, defaulted: false }
        }
        (Kind::Remind, Some(d)) => {
            Plan { kind, due_at: Some(d), next_remind_at: Some(d), defaulted: false }
        }
        (Kind::Deadline, Some(d)) => Plan {
            kind,
            due_at: Some(d),
            next_remind_at: Some(first_deadline_reminder(d, now)),
            defaulted: false,
        },
    }
}

/// 20:00 以后、9:00 以前不打扰，顺延到 9:00。
pub fn quiet(t: NaiveDateTime) -> NaiveDateTime {
    if t.hour() >= 20 {
        at(t.date() + Duration::days(1), 9, 0)
    } else if t.hour() < 9 {
        at(t.date(), 9, 0)
    } else {
        t
    }
}

/// 提醒弹出后还没完成：下一次什么时候再提醒。
pub fn repeat_after_fire(kind: Kind, due: Option<NaiveDateTime>, now: NaiveDateTime) -> NaiveDateTime {
    if kind == Kind::Deadline {
        if let Some(d) = due {
            if d.date() > now.date() {
                return at(d.date(), 9, 0);
            }
        }
    }
    quiet(now + Duration::hours(2))
}

pub fn snooze_hour(now: NaiveDateTime) -> NaiveDateTime {
    now + Duration::hours(1)
}


/// 给 AI 的提示：本地规则识别出的时间。
pub fn describe(p: &Parsed) -> String {
    let mut s = String::new();
    match (p.date, p.time) {
        (None, None) => s.push_str("没有识别到时间"),
        (d, t) => {
            if let Some(d) = d {
                s.push_str(&d.format("%Y-%m-%d").to_string());
            }
            if let Some(t) = t {
                if !s.is_empty() {
                    s.push(' ');
                }
                s.push_str(&t.format("%H:%M").to_string());
            }
        }
    }
    if p.deadline {
        s.push_str("（截止）");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-29 周日 15:49
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 29).unwrap().and_hms_opt(15, 49, 0).unwrap()
    }
    fn dt(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }
    fn plan_of(text: &str) -> Plan {
        plan(&parse(text, now()), now())
    }

    #[test]
    fn chinese_numbers() {
        assert_eq!(cn_num("三"), Some(3));
        assert_eq!(cn_num("十"), Some(10));
        assert_eq!(cn_num("十二"), Some(12));
        assert_eq!(cn_num("二十三"), Some(23));
        assert_eq!(cn_num("两"), Some(2));
        assert_eq!(cn_num("15"), Some(15));
        assert_eq!(cn_num("十二三"), None);
    }

    #[test]
    fn user_examples() {
        let p = plan_of("GB-LC 这个客户记得要下周三给报价");
        assert_eq!(p.kind, Kind::Remind);
        assert_eq!(p.due_at, Some(dt("2026-12-02 09:00")));
        assert!(!p.defaulted);

        let p = plan_of("IL-SLA 这个客户记得下周二 gen'j 跟进");
        assert_eq!(p.due_at, Some(dt("2026-12-01 09:00")));

        let p = plan_of("提醒我 L-SLA-261126-FT 得发货了");
        assert_eq!(p.kind, Kind::Remind);
        assert_eq!(p.due_at, Some(dt("2026-11-29 17:00")));
        assert!(p.defaulted);
    }

    #[test]
    fn no_time_after_five_goes_to_tomorrow_morning() {
        let late = dt("2026-11-29 18:10");
        let p = plan(&parse("记得发货", late), late);
        assert_eq!(p.due_at, Some(dt("2026-11-30 09:00")));
    }

    #[test]
    fn ideas_have_no_reminder() {
        let p = plan_of("研究一下这个 AI 报价工具");
        assert_eq!(p.kind, Kind::None);
        assert_eq!(p.next_remind_at, None);
    }

    #[test]
    fn times_of_day() {
        assert_eq!(plan_of("明天上午10点半开会").due_at, Some(dt("2026-11-30 10:30")));
        assert_eq!(plan_of("明天下午三点打电话").due_at, Some(dt("2026-11-30 15:00")));
        // 数字和「点」「月」「号」之间有空格（语音、输入法常这样）
        assert_eq!(plan_of("明天下午 5 点前给 GB-LC 报价").due_at, Some(dt("2026-11-30 17:00")));
        assert_eq!(plan_of("12 月 5 号 10 点 30 分开会").due_at, Some(dt("2026-12-05 10:30")));
        assert_eq!(parse("今天 23:59 前付尾款", now()).deadline, true);
        assert_eq!(plan_of("今晚八点回复邮件").due_at, Some(dt("2026-11-29 20:00")));
        assert_eq!(plan_of("周三 14:30 开会").due_at, Some(dt("2026-12-02 14:30")));
        // 只说了时刻且今天已过，算明天
        assert_eq!(plan_of("下午三点打电话给物流").due_at, Some(dt("2026-11-30 15:00")));
        assert_eq!(plan_of("半小时后打电话").due_at, Some(dt("2026-11-29 16:19")));
        assert_eq!(plan_of("2小时后看邮件").due_at, Some(dt("2026-11-29 17:49")));
    }

    #[test]
    fn not_a_time() {
        let p = parse("回复快一点", now());
        assert_eq!(p.time, None);
    }

    #[test]
    fn dates() {
        assert_eq!(plan_of("12月5号发货").due_at, Some(dt("2026-12-05 09:00")));
        assert_eq!(plan_of("十二月五日发货").due_at, Some(dt("2026-12-05 09:00")));
        assert_eq!(plan_of("3号交资料").due_at, Some(dt("2026-12-03 09:00")));
        assert_eq!(plan_of("月底对账").due_at, Some(dt("2026-11-30 09:00")));
        assert_eq!(plan_of("下周 开周会").due_at, Some(dt("2026-11-30 09:00")));
        assert_eq!(plan_of("后天交合同").due_at, Some(dt("2026-12-01 09:00")));
        assert_eq!(plan_of("3天后回访").due_at, Some(dt("2026-12-02 09:00")));
        assert_eq!(plan_of("2026-12-10 续约").due_at, Some(dt("2026-12-10 09:00")));
    }

    #[test]
    fn deadlines_remind_day_before() {
        let p = plan_of("周五前给王总报价");
        assert_eq!(p.kind, Kind::Deadline);
        assert_eq!(p.due_at, Some(dt("2026-12-04 18:00")));
        assert_eq!(p.next_remind_at, Some(dt("2026-12-03 09:00")));

        // 前一天的 9:00 已经过了，就当天 9:00
        let p = plan_of("明天截止提交投标文件");
        assert_eq!(p.due_at, Some(dt("2026-11-30 18:00")));
        assert_eq!(p.next_remind_at, Some(dt("2026-11-30 09:00")));
    }

    #[test]
    fn repeats_respect_quiet_hours() {
        assert_eq!(repeat_after_fire(Kind::Remind, None, dt("2026-11-30 15:00")), dt("2026-11-30 17:00"));
        assert_eq!(repeat_after_fire(Kind::Remind, None, dt("2026-11-30 18:30")), dt("2026-12-01 09:00"));
        assert_eq!(repeat_after_fire(Kind::Remind, None, dt("2026-11-30 06:00")), dt("2026-11-30 09:00"));
        // 截止类在截止日之前只提醒一次，截止日当天 9:00 再提醒
        assert_eq!(
            repeat_after_fire(Kind::Deadline, Some(dt("2026-12-04 18:00")), dt("2026-12-03 09:00")),
            dt("2026-12-04 09:00")
        );
        assert_eq!(
            repeat_after_fire(Kind::Deadline, Some(dt("2026-12-04 18:00")), dt("2026-12-04 09:00")),
            dt("2026-12-04 11:00")
        );
    }

    #[test]
    fn repeating_items() {
        let p = parse("每月 5 号对账", now());
        assert_eq!(p.repeat.as_deref(), Some("monthly:5"));
        assert_eq!(plan(&p, now()).due_at, Some(dt("2026-12-05 09:00")));
        // 今天 17 点还没到：今天就是第一次
        assert_eq!(plan_of("每天下午5点写日报").due_at, Some(dt("2026-11-29 17:00")));
        assert_eq!(plan_of("每周三下午开周会").due_at, Some(dt("2026-12-02 14:00")));
        assert_eq!(parse("下周三报价", now()).repeat, None);
    }

    #[test]
    fn snoozes() {
        assert_eq!(snooze_hour(dt("2026-11-30 19:30")), dt("2026-11-30 20:30"));
    }

    #[test]
    fn no_time_goes_to_later_by_default_setting() {
        let now = dt("2026-11-29 17:39");
        let p = plan_with(&parse("提醒我 L-SLA-261126-FT 得发货了", now), now, false);
        assert_eq!(p.kind, Kind::None);
        assert_eq!(p.due_at, None);
        assert!(!p.defaulted);
        // 说了时间的照常提醒
        let p = plan_with(&parse("AE-HPC 下周三提醒我跟进一下", now), now, false);
        assert_eq!(p.kind, Kind::Remind);
        assert_eq!(p.due_at, Some(dt("2026-12-02 09:00")));
        // 设置成按今天 17:00：已过 17:00 就是明天 9:00
        let p = plan_with(&parse("提醒我 L-SLA-261126-FT 得发货了", now), now, true);
        assert_eq!(p.due_at, Some(dt("2026-11-30 09:00")));
    }
}
