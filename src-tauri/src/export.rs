//! 导出成 Excel（两张表：待办、周计划）或 CSV（待办）。

use crate::db::Item;
use rusqlite::Connection;
use std::path::Path;

const HEAD: [&str; 10] = ["标题", "状态", "时间", "方式", "重复", "分类", "原话", "补充", "记录时间", "完成时间"];
const WIDTH: [f64; 10] = [40.0, 8.0, 18.0, 10.0, 14.0, 10.0, 40.0, 30.0, 18.0, 18.0];

fn short(s: &Option<String>) -> String {
    s.as_deref().map(|v| v.get(..16).unwrap_or(v).to_string()).unwrap_or_default()
}

fn row(it: &Item) -> [String; 10] {
    let kind = match it.kind.as_str() {
        "deadline" => "截止",
        "none" => "没有时间",
        _ => "到点提醒",
    };
    [
        it.title.clone(),
        if it.done { "已完成".into() } else { "待办".into() },
        if it.kind.as_str() == "none" { String::new() } else { short(&it.due_at) },
        kind.into(),
        crate::repeat::Rule::parse(&it.repeat).map(|r| r.label()).unwrap_or_default(),
        it.category.clone(),
        it.raw.clone(),
        it.note.clone(),
        short(&Some(it.created_at.clone())),
        short(&it.done_at),
    ]
}

pub fn all_items(conn: &Connection) -> rusqlite::Result<Vec<Item>> {
    let mut st = conn.prepare("SELECT id FROM items ORDER BY done ASC, COALESCE(due_at, '9999') ASC, id ASC")?;
    let ids: Vec<i64> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(it) = crate::db::get(conn, id)? {
            out.push(it);
        }
    }
    Ok(out)
}

/// 周计划每一行：周（那周周一的日期）、栏目、内容、状态
fn plan_rows(conn: &Connection) -> rusqlite::Result<Vec<[String; 4]>> {
    let mut st = conn.prepare(
        "SELECT week, section, text, done FROM plan_lines WHERE deleted = 0 ORDER BY week DESC, section, pos",
    )?;
    let rows = st.query_map([], |r| {
        Ok([
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            if r.get::<_, i64>(3)? != 0 { "已划掉".to_string() } else { String::new() },
        ])
    })?;
    rows.collect()
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// 返回导出了几条待办
pub fn write_csv(conn: &Connection, path: &Path) -> Result<usize, String> {
    let items = all_items(conn).map_err(|e| e.to_string())?;
    // 开头加 BOM，Excel 打开不会乱码
    let mut s = String::from("\u{feff}");
    s.push_str(&HEAD.join(","));
    s.push_str("\r\n");
    for it in &items {
        s.push_str(&row(it).iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
        s.push_str("\r\n");
    }
    std::fs::write(path, s).map_err(|e| format!("保存失败：{e}"))?;
    Ok(items.len())
}

pub fn write_xlsx(conn: &Connection, path: &Path) -> Result<usize, String> {
    use rust_xlsxwriter::{Color, Format, Workbook};
    let e = |e: rust_xlsxwriter::XlsxError| format!("导出失败：{e}");
    let items = all_items(conn).map_err(|e| e.to_string())?;
    let plans = plan_rows(conn).map_err(|e| e.to_string())?;
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold().set_background_color(Color::RGB(0xEEF2FF));
    let grey = Format::new().set_font_color(Color::RGB(0x888888));

    let ws = wb.add_worksheet();
    ws.set_name("待办").map_err(e)?;
    for (c, h) in HEAD.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, *h, &bold).map_err(e)?;
        ws.set_column_width(c as u16, WIDTH[c]).map_err(e)?;
    }
    for (r, it) in items.iter().enumerate() {
        for (c, v) in row(it).iter().enumerate() {
            if it.done {
                ws.write_string_with_format(r as u32 + 1, c as u16, v, &grey).map_err(e)?;
            } else {
                ws.write_string(r as u32 + 1, c as u16, v).map_err(e)?;
            }
        }
    }
    ws.set_freeze_panes(1, 0).map_err(e)?;
    ws.autofilter(0, 0, items.len() as u32, HEAD.len() as u16 - 1).map_err(e)?;

    let ws = wb.add_worksheet();
    ws.set_name("周计划").map_err(e)?;
    for (c, (h, w)) in [("周（周一）", 12.0), ("栏目", 16.0), ("内容", 40.0), ("状态", 8.0)].iter().enumerate() {
        ws.write_string_with_format(0, c as u16, *h, &bold).map_err(e)?;
        ws.set_column_width(c as u16, *w).map_err(e)?;
    }
    for (r, line) in plans.iter().enumerate() {
        for (c, v) in line.iter().enumerate() {
            ws.write_string(r as u32 + 1, c as u16, v).map_err(e)?;
        }
    }
    ws.set_freeze_panes(1, 0).map_err(e)?;
    wb.save(path).map_err(e)?;
    Ok(items.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{parse, parse_dt, plan};

    #[test]
    fn exports_csv_and_xlsx() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init(&c).unwrap();
        let t0 = parse_dt("2026-11-29 15:49").unwrap();
        for raw in ["下周三给 GB-LC 报价", "每月 5 号对账, \"月结\""] {
            let p = plan(&parse(raw, t0), t0);
            let id = crate::db::insert(&c, raw, raw, &p, t0).unwrap();
            if let Some(r) = parse(raw, t0).repeat {
                crate::db::set_repeat(&c, id, &r).unwrap();
            }
        }
        crate::plan::add(&c, &crate::plan::week_key(t0.date()), "待发货", &["W2-ES-NORV-261019-JNP".into()], None, t0).unwrap();
        let dir = std::env::temp_dir().join(format!("qn-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(write_csv(&c, &dir.join("a.csv")).unwrap(), 2);
        let csv = std::fs::read_to_string(dir.join("a.csv")).unwrap();
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("每月 5 号"));
        assert!(csv.contains("\"每月 5 号对账, \"\"月结\"\"\""));
        assert_eq!(write_xlsx(&c, &dir.join("a.xlsx")).unwrap(), 2);
        assert!(std::fs::metadata(dir.join("a.xlsx")).unwrap().len() > 1000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
