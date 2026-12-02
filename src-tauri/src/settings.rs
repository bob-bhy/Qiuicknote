//! 设置：AI 服务商、分类、快捷键。保存在本机应用数据目录的 settings.json。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProviderCfg {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 当前使用的服务商
    pub provider: String,
    /// 备用服务商：主的调不通时自动改用它，空字符串表示不用
    pub fallback: String,
    pub providers: BTreeMap<String, ProviderCfg>,
    pub categories: Vec<String>,
    pub hotkey: String,
    pub autostart: bool,
    /// 主窗口固定在最前面
    pub main_on_top: bool,
    /// 没写时间的待办：false 放进「待安排」不提醒（默认）；true 按今天 17:00 提醒
    pub no_time_today: bool,
    /// 周计划的栏目（每周都用这一套）
    pub plan_sections: Vec<String>,
    /// 周一 9:00 提醒定本周计划
    pub plan_monday: bool,
    /// 周五 17:00 提醒回顾这一周
    pub plan_friday: bool,
    /// 分类和周计划栏目名字对得上的（待发货、待付款…），本周有日期的待办自动同步进去
    pub plan_sync: bool,
    /// 每天早上弹出今日简报和 AI 洞察
    pub brief_on: bool,
    /// 几点弹，「10:00」
    pub brief_time: String,
    /// 列表上标优先级（高 / 中 / 低）
    pub prio_on: bool,
    /// 一天排了超过几件就提醒挪一些（0 是不提醒）
    pub overload_max: i64,
    /// 客户超过几天没动静就提醒跟进
    pub stale_days: i64,
    /// 备份放在哪个文件夹；空的是数据目录下的 backups
    pub backup_dir: String,
    /// 第一次关掉主窗口时提示过「还在后台运行」了
    pub close_hint_done: bool,
    /// 桌面小窗：显示今天的待办，能直接记一条
    pub widget_on: bool,
    /// 桌面小窗钉在最前面
    pub widget_top: bool,
    /// 桌面小窗上次的位置和大小（屏幕像素 x, y, 宽, 高）；空的放在右上角
    pub widget_rect: Vec<i32>,
    /// 桌面小窗收成了一条竖边（点一下再展开）
    pub widget_folded: bool,
    /// 小窗底色：空的跟随浅色/深色；yellow / green / blue / pink / purple / dark
    pub widget_color: String,
    /// 小窗底色不透明度，30–100（%）；字不跟着变淡
    pub widget_opacity: i64,
    /// 下班收尾：到点把今天没做完的列出来
    pub wrapup_on: bool,
    /// 几点弹，「18:00」
    pub wrapup_time: String,
    /// 周末也弹
    pub wrapup_weekend: bool,
    /// 打开主窗口的快捷键；空的是不用
    pub hotkey_main: String,
    /// 显示 / 收起桌面小窗的快捷键；空的是不用
    pub hotkey_widget: String,
    /// 外观：system 跟随系统 / light 浅色 / dark 深色
    pub theme: String,
    /// 主题色：blue / green / purple / orange / pink / graphite
    pub accent: String,
    /// 字号：s 小 / m 标准 / l 大 / xl 特大
    pub font_size: String,
    /// 各优先级整行的底色（high / mid / low → #rrggbb，空的是不加底色）
    pub prio_colors: BTreeMap<String, String>,
    /// 底色浓淡：s 淡 / m 标准 / l 明显
    pub prio_tint: String,
    /// 自己挑的分类颜色（分类名 → #rrggbb）；没挑的按顺序用默认颜色
    pub cat_colors: BTreeMap<String, String>,
    /// 0.23.0：「等回复」里除了「客户」「其他部门」，还能一键选的细分（采购、财务、货代……）
    pub wait_tags: Vec<String>,
}

/// 默认：高优先级淡红、中优先级淡琥珀，低的不加底色（重点一眼能看出来）
pub fn default_prio_colors() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("high".into(), "#ef4444".into()),
        ("mid".into(), "#f59e0b".into()),
        ("low".into(), String::new()),
    ])
}

pub fn is_hex_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

/// 小窗能选的底色（空的是跟随浅色/深色）
pub const WIDGET_COLORS: [&str; 7] = ["", "yellow", "green", "blue", "pink", "purple", "dark"];

/// 字号对应的缩放
pub fn zoom_of(size: &str) -> f64 {
    match size {
        "s" => 0.9,
        "l" => 1.12,
        "xl" => 1.25,
        _ => 1.0,
    }
}

/// 默认的周计划栏目，照 Excel「本周工作台」
pub fn default_plan_sections() -> Vec<String> {
    ["重点跟进客户", "待付款客户", "待发货", "开发 & 激活"].iter().map(|s| s.to_string()).collect()
}

/// 各家都提供 OpenAI 兼容格式的接口。默认用各家最新一代里又快又便宜的模型（整理一句话足够），
/// 设置里可以换成旗舰模型，或者点「获取模型列表」从服务商那里选。（2026-11 更新）
pub fn presets() -> BTreeMap<String, ProviderCfg> {
    let p = |url: &str, model: &str| ProviderCfg { base_url: url.into(), model: model.into(), api_key: String::new() };
    BTreeMap::from([
        ("deepseek".into(), p("https://api.deepseek.com/v1", "deepseek-flash")),
        ("qwen".into(), p("https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen3.8-flash")),
        ("glm".into(), p("https://open.bigmodel.cn/api/paas/v4", "glm-5.3-flash")),
        ("openai".into(), p("https://api.openai.com/v1", "gpt-6.2-sol")),
        ("gemini".into(), p("https://generativelanguage.googleapis.com/v1beta/openai", "gemini-4-hydrogen")),
    ])
}

/// 以前版本的默认模型（有的已经下线）。用户没改过的，升级时换成新的默认。
const OLD_DEFAULTS: [&str; 5] = ["deepseek-chat", "qwen-plus", "glm-4-flash", "gpt-4o-mini", "gemini-2.0-flash"];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: "deepseek".into(),
            fallback: String::new(),
            providers: presets(),
            categories: ["客户订单", "客户跟进", "内部事务", "学习研究", "个人生活"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            hotkey: "CommandOrControl+Shift+Space".into(),
            autostart: true,
            main_on_top: false,
            no_time_today: false,
            plan_sections: default_plan_sections(),
            plan_monday: true,
            plan_friday: true,
            plan_sync: true,
            brief_on: true,
            brief_time: "10:00".into(),
            prio_on: true,
            overload_max: 8,
            stale_days: 7,
            backup_dir: String::new(),
            close_hint_done: false,
            widget_on: true,
            widget_top: false,
            widget_rect: Vec::new(),
            widget_folded: false,
            widget_color: String::new(),
            widget_opacity: 100,
            wrapup_on: true,
            wrapup_time: "18:00".into(),
            wrapup_weekend: false,
            hotkey_main: String::new(),
            hotkey_widget: String::new(),
            theme: "system".into(),
            accent: "blue".into(),
            font_size: "m".into(),
            prio_colors: default_prio_colors(),
            prio_tint: "m".into(),
            cat_colors: BTreeMap::new(),
            wait_tags: crate::follow::default_wait_tags(),
        }
    }
}

pub fn load(path: &Path) -> Settings {
    let mut s: Settings = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    // 新版本加了服务商时补上预设；还在用旧默认模型的换成新的
    for (k, v) in presets() {
        let cfg = s.providers.entry(k).or_insert_with(|| v.clone());
        if cfg.model.trim().is_empty() || OLD_DEFAULTS.contains(&cfg.model.trim()) {
            cfg.model = v.model.clone();
        }
        if cfg.base_url.trim().is_empty() {
            cfg.base_url = v.base_url.clone();
        }
    }
    if s.categories.is_empty() {
        s.categories = Settings::default().categories;
    }
    if s.plan_sections.is_empty() {
        s.plan_sections = default_plan_sections();
    }
    if s.hotkey.trim().is_empty() {
        s.hotkey = Settings::default().hotkey;
    }
    s.wrapup_time = crate::wrapup::parse_time(&s.wrapup_time).format("%H:%M").to_string();
    s.brief_time = chrono::NaiveTime::parse_from_str(s.brief_time.trim(), "%H:%M")
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_else(|_| "10:00".into());
    if !(0..=50).contains(&s.overload_max) {
        s.overload_max = 8;
    }
    if !["system", "light", "dark"].contains(&s.theme.as_str()) {
        s.theme = "system".into();
    }
    if !["blue", "green", "purple", "orange", "pink", "graphite"].contains(&s.accent.as_str()) {
        s.accent = "blue".into();
    }
    if !["s", "m", "l", "xl"].contains(&s.font_size.as_str()) {
        s.font_size = "m".into();
    }
    let defaults = default_prio_colors();
    s.prio_colors.retain(|k, v| defaults.contains_key(k) && (v.is_empty() || is_hex_color(v)));
    for (k, v) in defaults {
        s.prio_colors.entry(k).or_insert(v);
    }
    if !["s", "m", "l"].contains(&s.prio_tint.as_str()) {
        s.prio_tint = "m".into();
    }
    let cats = s.categories.clone();
    s.cat_colors.retain(|k, v| cats.contains(k) && is_hex_color(v));
    if !WIDGET_COLORS.contains(&s.widget_color.as_str()) {
        s.widget_color = String::new();
    }
    s.widget_opacity = s.widget_opacity.clamp(30, 100);
    if !(1..=90).contains(&s.stale_days) {
        s.stale_days = 7;
    }
    s
}

pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("保存设置失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_default_models_are_upgraded() {
        let dir = std::env::temp_dir().join(format!("qn-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"provider":"deepseek","providers":{
                "deepseek":{"base_url":"https://api.deepseek.com/v1","model":"deepseek-chat","api_key":"k"},
                "openai":{"base_url":"https://api.openai.com/v1","model":"my-custom-model","api_key":""}
            },"categories":["客户订单"]}"#,
        )
        .unwrap();
        let s = load(&path);
        assert_eq!(s.providers["deepseek"].model, "deepseek-flash");
        assert_eq!(s.providers["deepseek"].api_key, "k");
        // 用户自己填的模型不动
        assert_eq!(s.providers["openai"].model, "my-custom-model");
        // 新加的服务商补上
        assert_eq!(s.providers["gemini"].model, "gemini-4-hydrogen");
        // 老设置文件没有这一项：默认放进待安排
        assert!(!s.no_time_today);
        // 老设置文件没有桌面小窗：升级后默认打开
        assert!(s.widget_on && !s.widget_top && s.widget_rect.is_empty());
        assert!(!s.widget_folded && s.widget_color.is_empty() && s.widget_opacity == 100);
        assert!(s.wrapup_on && s.wrapup_time == "18:00" && !s.wrapup_weekend);
        assert_eq!((s.theme.as_str(), s.accent.as_str(), s.font_size.as_str()), ("system", "blue", "m"));
        assert!(s.hotkey_main.is_empty() && s.hotkey_widget.is_empty());
        // 老设置文件没有底色：高、中有淡淡的底色，低的没有
        assert_eq!(s.prio_colors["high"], "#ef4444");
        assert!(s.prio_colors["low"].is_empty() && s.prio_tint == "m" && s.cat_colors.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
