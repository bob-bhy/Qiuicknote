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
}

/// 各家都提供 OpenAI 兼容格式的接口。模型名可以在设置里改。
pub fn presets() -> BTreeMap<String, ProviderCfg> {
    let p = |url: &str, model: &str| ProviderCfg { base_url: url.into(), model: model.into(), api_key: String::new() };
    BTreeMap::from([
        ("deepseek".into(), p("https://api.deepseek.com/v1", "deepseek-chat")),
        ("qwen".into(), p("https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen-plus")),
        ("glm".into(), p("https://open.bigmodel.cn/api/paas/v4", "glm-4-flash")),
        ("openai".into(), p("https://api.openai.com/v1", "gpt-4o-mini")),
        ("gemini".into(), p("https://generativelanguage.googleapis.com/v1beta/openai", "gemini-2.0-flash")),
    ])
}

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
        }
    }
}

pub fn load(path: &Path) -> Settings {
    let mut s: Settings = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    // 新版本加了服务商时补上预设
    for (k, v) in presets() {
        s.providers.entry(k).or_insert(v);
    }
    if s.categories.is_empty() {
        s.categories = Settings::default().categories;
    }
    if s.hotkey.trim().is_empty() {
        s.hotkey = Settings::default().hotkey;
    }
    s
}

pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("保存设置失败：{e}"))
}
