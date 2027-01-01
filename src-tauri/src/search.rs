//! 全局搜索：待办（标题、原话、备注、分类、子任务、附件名）、已完成的历史、周计划。
//!
//! 空格分开的几个词要同时出现（不分大小写），比如「GB-LC 报价」。

use crate::db::{self, Item};
use rusqlite::{params_from_iter, Connection};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ItemHit {
    #[serde(flatten)]
    pub item: Item,
    /// 标题以外在哪里找到的：「备注：……」「子任务：……」「附件：报价单.pdf」
    pub found: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlanHit {
    pub id: i64,
    /// 那周周一
    pub week: String,
    pub section: String,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Results {
    pub words: Vec<String>,
    pub open: Vec<ItemHit>,
    pub done: Vec<ItemHit>,
    pub plans: Vec<PlanHit>,
}

/// 拆成几个词，最多 6 个
pub fn words(q: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in q.split_whitespace() {
        let w: String = w.chars().take(40).collect();
        if !out.iter().any(|x| x.to_lowercase() == w.to_lowercase()) {
            out.push(w);
        }
    }
    out.truncate(6);
    out
}

fn like(w: &str) -> String {
    let e = w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{e}%")
}

fn has(hay: &str, w: &str) -> bool {
    hay.to_lowercase().contains(&w.to_lowercase())
}

/// 找到的词前后各留一点字
fn snippet(text: &str, w: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = flat.to_lowercase();
    let Some(pos) = low.find(&w.to_lowercase()) else {
        return flat.chars().take(40).collect();
    };
    let chars: Vec<char> = flat.chars().collect();
    // 位置按小写后的文字数（有的字母变小写后字节数会变，直接拿去切原文会出错）
    let at = low[..pos].chars().count().min(chars.len());
    let start = at.saturating_sub(14);
    let end = (at + w.chars().count() + 22).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s = format!("…{s}");
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

const ITEM_MATCH: &str = "(title LIKE ? ESCAPE '\\' OR raw LIKE ? ESCAPE '\\' OR note LIKE ? ESCAPE '\\' OR category LIKE ? ESCAPE '\\'
    OR EXISTS (SELECT 1 FROM subtasks s WHERE s.item_id = items.id AND s.text LIKE ? ESCAPE '\\')
    OR EXISTS (SELECT 1 FROM attachments a WHERE a.item_id = items.id AND a.name LIKE ? ESCAPE '\\'))";

fn item_ids(conn: &Connection, ws: &[String], done: bool, limit: i64) -> rusqlite::Result<Vec<i64>> {
    let mut cond = vec![format!("done = {}", done as i64)];
    let mut args: Vec<String> = Vec::new();
    for w in ws {
        cond.push(ITEM_MATCH.to_string());
        args.extend(std::iter::repeat_n(like(w), 6));
    }
    let order = if done { "done_at DESC" } else { "pinned DESC, COALESCE(due_at, '9999') ASC, id DESC" };
    let sql = format!("SELECT id FROM items WHERE {} ORDER BY {order} LIMIT {limit}", cond.join(" AND "));
    let mut st = conn.prepare(&sql)?;
    let ids = st.query_map(params_from_iter(args), |r| r.get(0))?.collect();
    ids
}

/// 标题里没有、但在别处找到的地方
fn found_in(conn: &Connection, it: &Item, ws: &[String]) -> rusqlite::Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: String| {
        if out.len() < 3 && !out.contains(&s) {
            out.push(s);
        }
    };
    let subs = crate::detail::subtasks(conn, it.id)?;
    let mut st = conn.prepare("SELECT name FROM attachments WHERE item_id = ?1 ORDER BY id")?;
    let atts: Vec<String> = st.query_map([it.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for w in ws.iter().filter(|w| !has(&it.title, w)) {
        if has(&it.note, w) {
            push(format!("备注：{}", snippet(&it.note, w)));
        } else if let Some(s) = subs.iter().find(|s| has(&s.text, w)) {
            push(format!("子任务：{}", snippet(&s.text, w)));
        } else if let Some(a) = atts.iter().find(|a| has(a, w)) {
            push(format!("附件：{a}"));
        } else if has(&it.raw, w) {
            push(format!("原话：{}", snippet(&it.raw, w)));
        }
    }
    Ok(out)
}

fn hits(conn: &Connection, ids: Vec<i64>, ws: &[String]) -> rusqlite::Result<Vec<ItemHit>> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(item) = db::get(conn, id)? {
            let found = found_in(conn, &item, ws)?;
            out.push(ItemHit { item, found });
        }
    }
    Ok(out)
}

fn plan_hits(conn: &Connection, ws: &[String]) -> rusqlite::Result<Vec<PlanHit>> {
    let mut cond = vec!["deleted = 0".to_string()];
    let mut args: Vec<String> = Vec::new();
    for w in ws {
        cond.push("(text LIKE ? ESCAPE '\\' OR section LIKE ? ESCAPE '\\')".into());
        args.extend([like(w), like(w)]);
    }
    let sql = format!(
        "SELECT id, week, section, text, done FROM plan_lines WHERE {} ORDER BY week DESC, section, pos LIMIT 200",
        cond.join(" AND ")
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(args), |r| {
        Ok(PlanHit { id: r.get(0)?, week: r.get(1)?, section: r.get(2)?, text: r.get(3)?, done: r.get::<_, i64>(4)? != 0 })
    })?;
    rows.collect()
}

pub fn search(conn: &Connection, q: &str) -> rusqlite::Result<Results> {
    let ws = words(q);
    if ws.is_empty() {
        return Ok(Results::default());
    }
    let open = hits(conn, item_ids(conn, &ws, false, 300)?, &ws)?;
    let done = hits(conn, item_ids(conn, &ws, true, 300)?, &ws)?;
    let plans = plan_hits(conn, &ws)?;
    Ok(Results { words: ws, open, done, plans })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan};

    #[test]
    fn snippet_survives_odd_letters() {
        // İ 变小写后多一个字节、K（开尔文）变小写后少两个字节
        assert!(snippet("İİİİ中文备注 报价单", "报价").contains("报价"));
        assert!(snippet("KKKK中文备注 报价单", "报价").contains("报价"));
    }

    #[test]
    fn finds_everywhere_with_all_words() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        let add = |raw: &str| {
            let p = plan(&parse(raw, t0), t0);
            db::insert(&c, raw, raw, &p, t0).unwrap()
        };
        let a = add("下周三给 GB-LC 报价");
        let b = add("IL-SLA 跟进样品");
        let d = add("整理发票");
        db::set_note(&c, b, "客户说要看 gb-lc 那款的报价单").unwrap();
        crate::detail::sub_add(&c, d, &["核对 L-SLA-261126-FT 的金额".into()], None, t0).unwrap();
        db::complete(&c, a, t0).unwrap();
        crate::plan::add(&c, &crate::plan::week_key(t0.date()), "客户跟进", &["GB-LC 报价跟进".into()], None, t0).unwrap();

        let r = search(&c, "gb-lc").unwrap();
        assert_eq!(r.open.len(), 1);
        assert_eq!(r.open[0].item.id, b);
        assert!(r.open[0].found[0].starts_with("备注："), "{:?}", r.open[0].found);
        assert_eq!(r.done.len(), 1);
        assert_eq!(r.done[0].item.id, a);
        assert_eq!(r.plans.len(), 1);

        // 两个词都要有
        let r = search(&c, "GB-LC  报价单").unwrap();
        assert_eq!(r.open.len(), 1);
        assert!(r.done.is_empty());

        // 子任务里的单号
        let r = search(&c, "261126").unwrap();
        assert_eq!(r.open[0].item.id, d);
        assert!(r.open[0].found[0].starts_with("子任务："));

        // % 和 _ 按字面找
        assert!(search(&c, "%").unwrap().open.is_empty());
        assert!(search(&c, "   ").unwrap().open.is_empty());
    }

    #[test]
    fn snippets_are_short() {
        let s = snippet("这是一段很长很长的备注，前面还有很多字很多字很多字，客户 GB-LC 说下周要样品，后面也有很多很多很多很多很多字", "gb-lc");
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert!(s.contains("GB-LC"));
        assert!(s.chars().count() < 50);
        assert_eq!(words("a  b A"), vec!["a", "b"]);
    }
}
