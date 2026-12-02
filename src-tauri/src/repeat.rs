//! 重复待办：「每天」「每个工作日」「每周三」「每月 5 号」「每月底」「每年 12 月 5 日」。
//!
//! 规则存成字符串：daily / weekdays / weekly:3 / monthly:5 / monthly:last / yearly:12-05。
//! 每次完成一条重复待办，就按规则排出下一次（新的一条），完成过的留在「已完成」里。

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Daily,
    /// 周一到周五
    Weekdays,
    /// 每周几：1 = 周一 … 7 = 周日
    Weekly(u32),
    /// 每月几号；32 表示每月最后一天。没有这一天的月份（比如 2 月 30 号）按月底算
    Monthly(u32),
    Yearly(u32, u32),
}

const LAST: u32 = 32;

impl Rule {
    pub fn parse(s: &str) -> Option<Rule> {
        let s = s.trim();
        let (k, v) = s.split_once(':').unwrap_or((s, ""));
        Some(match k {
            "daily" => Rule::Daily,
            "weekdays" => Rule::Weekdays,
            "weekly" => {
                let n: u32 = v.parse().ok()?;
                if !(1..=7).contains(&n) {
                    return None;
                }
                Rule::Weekly(n)
            }
            "monthly" => {
                if v == "last" {
                    Rule::Monthly(LAST)
                } else {
                    let n: u32 = v.parse().ok()?;
                    if !(1..=31).contains(&n) {
                        return None;
                    }
                    Rule::Monthly(n)
                }
            }
            "yearly" => {
                let (m, d) = v.split_once('-')?;
                let (m, d): (u32, u32) = (m.parse().ok()?, d.parse().ok()?);
                NaiveDate::from_ymd_opt(2024, m, d)?;
                Rule::Yearly(m, d)
            }
            _ => return None,
        })
    }

    pub fn as_string(&self) -> String {
        match *self {
            Rule::Daily => "daily".into(),
            Rule::Weekdays => "weekdays".into(),
            Rule::Weekly(n) => format!("weekly:{n}"),
            Rule::Monthly(LAST) => "monthly:last".into(),
            Rule::Monthly(n) => format!("monthly:{n}"),
            Rule::Yearly(m, d) => format!("yearly:{m:02}-{d:02}"),
        }
    }

    /// 给人看的说法：每天 / 每个工作日 / 每周三 / 每月 5 号 / 每月最后一天 / 每年 12 月 5 日
    pub fn label(&self) -> String {
        const WD: [&str; 8] = ["", "一", "二", "三", "四", "五", "六", "日"];
        match *self {
            Rule::Daily => "每天".into(),
            Rule::Weekdays => "每个工作日".into(),
            Rule::Weekly(n) => format!("每周{}", WD[n as usize]),
            Rule::Monthly(LAST) => "每月最后一天".into(),
            Rule::Monthly(n) => format!("每月 {n} 号"),
            Rule::Yearly(m, d) => format!("每年 {m} 月 {d} 日"),
        }
    }

    fn matches(&self, d: NaiveDate) -> bool {
        match *self {
            Rule::Daily => true,
            Rule::Weekdays => d.weekday().number_from_monday() <= 5,
            Rule::Weekly(n) => d.weekday().number_from_monday() == n,
            Rule::Monthly(n) => {
                let last = last_day(d.year(), d.month()).day();
                d.day() == n.min(last)
            }
            Rule::Yearly(m, dd) => {
                d.month() == m && (d.day() == dd || (dd > d.day() && d.day() == last_day(d.year(), m).day()))
            }
        }
    }

    /// d 当天或之后第一个符合规则的日子
    pub fn first_on_or_after(&self, d: NaiveDate) -> NaiveDate {
        let mut x = d;
        // 最多找一年多一点（每年一次的也够了）
        for _ in 0..400 {
            if self.matches(x) {
                return x;
            }
            x += Duration::days(1);
        }
        d
    }

    /// d 之后（不含 d）第一个符合规则的日子
    pub fn next_after(&self, d: NaiveDate) -> NaiveDate {
        self.first_on_or_after(d + Duration::days(1))
    }

    /// 完成以后下一次的时间：从这一次的时间往后排，排到现在以后为止（过期好几天才完成的不补以前的）
    pub fn next_time(&self, due: NaiveDateTime, now: NaiveDateTime) -> NaiveDateTime {
        let mut d = self.next_after(due.date());
        while d.and_time(due.time()) <= now {
            d = self.next_after(d);
        }
        d.and_time(due.time())
    }
}

fn last_day(y: i32, m: u32) -> NaiveDate {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).unwrap() - Duration::days(1)
}

const NUM: &str = "[0-9零〇一二两三四五六七八九十]{1,3}";

static RE_DAILY: LazyLock<Regex> = LazyLock::new(|| Regex::new("(每天|每日|天天|每晚|每早|每个?早上|每个?晚上)").unwrap());
static RE_WORKDAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(每个?工作日|工作日每天|周一到周五每天|每周一到周五)").unwrap());
static RE_WEEKLY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("每个?(?:周|星期|礼拜)([一二三四五六日天七1-7])?").unwrap());
static RE_MONTH_LAST: LazyLock<Regex> = LazyLock::new(|| Regex::new("每个?月(?:底|末|最后一天)").unwrap());
static RE_MONTH_FIRST: LazyLock<Regex> = LazyLock::new(|| Regex::new("每个?月初").unwrap());
static RE_MONTHLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"每个?月\s*({NUM})\s*[号日]")).unwrap());
static RE_YEARLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"每年\s*({NUM})\s*月\s*({NUM})\s*[号日]?")).unwrap());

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

/// 从一句话里认出重复规则。只说「每周」没说周几的按周一。
pub fn detect(text: &str) -> Option<Rule> {
    use crate::timeparse::cn_num;
    if let Some(c) = RE_YEARLY.captures(text) {
        let (m, d) = (cn_num(&c[1])?, cn_num(&c[2])?);
        NaiveDate::from_ymd_opt(2024, m, d)?;
        return Some(Rule::Yearly(m, d));
    }
    if RE_MONTH_LAST.is_match(text) {
        return Some(Rule::Monthly(LAST));
    }
    if RE_MONTH_FIRST.is_match(text) {
        return Some(Rule::Monthly(1));
    }
    if let Some(c) = RE_MONTHLY.captures(text) {
        let n = cn_num(&c[1])?;
        return (1..=31).contains(&n).then_some(Rule::Monthly(n));
    }
    if RE_WORKDAY.is_match(text) {
        return Some(Rule::Weekdays);
    }
    if let Some(c) = RE_WEEKLY.captures(text) {
        return Some(Rule::Weekly(c.get(1).map(|m| weekday_num(m.as_str())).unwrap_or(1)));
    }
    if RE_DAILY.is_match(text) {
        return Some(Rule::Daily);
    }
    None
}

/// 去掉重复的说法（标题里不再留「每月 5 号」，列表上有重复标记）
pub fn remove(text: &str) -> String {
    let mut s = text.to_string();
    for re in [&*RE_YEARLY, &*RE_MONTH_LAST, &*RE_MONTH_FIRST, &*RE_MONTHLY, &*RE_WORKDAY, &*RE_WEEKLY, &*RE_DAILY] {
        s = re.replace_all(&s, " ").into_owned();
    }
    s
}

/// 第一次的日期：今天或以后第一个符合规则的日子；如果是今天而那个时刻已经过了，就下一次。
pub fn first_date(rule: Rule, time: NaiveTime, now: NaiveDateTime) -> NaiveDate {
    let d = rule.first_on_or_after(now.date());
    if d == now.date() && time <= now.time() {
        rule.next_after(d)
    } else {
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::parse_dt;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn detects_rules() {
        assert_eq!(detect("每月 5 号对账"), Some(Rule::Monthly(5)));
        assert_eq!(detect("每月5号对账"), Some(Rule::Monthly(5)));
        assert_eq!(detect("每个月十五号交报表"), Some(Rule::Monthly(15)));
        assert_eq!(detect("每月底对账"), Some(Rule::Monthly(LAST)));
        assert_eq!(detect("每周三下午开周会"), Some(Rule::Weekly(3)));
        assert_eq!(detect("每周交周报"), Some(Rule::Weekly(1)));
        assert_eq!(detect("每个工作日 9 点看邮件"), Some(Rule::Weekdays));
        assert_eq!(detect("每天下午5点写日报"), Some(Rule::Daily));
        assert_eq!(detect("每年12月5号续约 GB-LC"), Some(Rule::Yearly(12, 5)));
        assert_eq!(detect("下周三给 GB-LC 报价"), None);
        assert_eq!(detect("提醒我 L-SLA-261126-FT 得发货了"), None);
    }

    #[test]
    fn rule_strings_round_trip() {
        for r in [Rule::Daily, Rule::Weekdays, Rule::Weekly(7), Rule::Monthly(5), Rule::Monthly(LAST), Rule::Yearly(2, 29)] {
            assert_eq!(Rule::parse(&r.as_string()), Some(r));
        }
        assert_eq!(Rule::parse("weekly:9"), None);
        assert_eq!(Rule::parse(""), None);
        assert_eq!(Rule::Monthly(5).label(), "每月 5 号");
        assert_eq!(Rule::Weekly(3).label(), "每周三");
    }

    #[test]
    fn next_dates() {
        // 2026-11-29 是周日
        assert_eq!(Rule::Weekdays.next_after(d("2026-11-27")), d("2026-11-30"));
        assert_eq!(Rule::Weekly(3).next_after(d("2026-12-02")), d("2026-12-09"));
        assert_eq!(Rule::Monthly(5).next_after(d("2026-11-29")), d("2026-12-05"));
        // 没有 31 号的月份按月底
        assert_eq!(Rule::Monthly(31).next_after(d("2027-01-31")), d("2027-02-28"));
        assert_eq!(Rule::Monthly(31).next_after(d("2027-02-28")), d("2027-03-31"));
        assert_eq!(Rule::Monthly(LAST).next_after(d("2026-11-30")), d("2026-12-31"));
        assert_eq!(Rule::Yearly(12, 5).next_after(d("2026-12-05")), d("2027-12-05"));
    }

    #[test]
    fn next_time_skips_missed_days() {
        let now = parse_dt("2026-12-03 10:00").unwrap();
        // 每天 9 点的，拖到 12-03 10 点才完成 12-01 那次：下一次是 12-04 9 点
        assert_eq!(Rule::Daily.next_time(parse_dt("2026-12-01 09:00").unwrap(), now), parse_dt("2026-12-04 09:00").unwrap());
        // 每月 5 号：下一次 12-05
        assert_eq!(Rule::Monthly(5).next_time(parse_dt("2026-11-05 09:00").unwrap(), now), parse_dt("2026-12-05 09:00").unwrap());
    }

    #[test]
    fn first_date_today_or_later() {
        let now = parse_dt("2026-11-29 15:49").unwrap();
        let t9 = NaiveTime::from_hms_opt(9, 0, 0).unwrap();
        let t17 = NaiveTime::from_hms_opt(17, 0, 0).unwrap();
        assert_eq!(first_date(Rule::Daily, t17, now), d("2026-11-29"));
        assert_eq!(first_date(Rule::Daily, t9, now), d("2026-11-30"));
        assert_eq!(first_date(Rule::Monthly(5), t9, now), d("2026-12-05"));
        assert_eq!(first_date(Rule::Weekly(7), t17, now), d("2026-11-29"));
    }
}
