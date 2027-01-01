//! AI 整理：把一句随手记整理成标题、分类和时间。
//! 所有服务商都走 OpenAI 兼容的 /chat/completions 接口。

use crate::settings::ProviderCfg;
use crate::timeparse::{parse_dt, Parsed};
use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime};
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AiOut {
    pub title: String,
    pub note: String,
    pub category: String,
    pub time_kind: String,
    pub datetime: Option<String>,
    pub date_only: bool,
    pub is_idea: bool,
    pub confident: bool,
    /// 原话里说的轻重：high / low，没说就是空的
    pub priority: String,
}

const WEEKDAYS: [&str; 7] = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];

pub fn system_prompt(now: NaiveDateTime, categories: &[String], examples: &[(String, String)]) -> String {
    let wd = WEEKDAYS[now.weekday().num_days_from_monday() as usize];
    let mut s = format!(
        r#"你是一个待办整理助手。用户随手记下一句话，你把它整理成一条待办。只输出一个 JSON 对象，不要输出任何其他文字。

现在是 {now}（{wd}）。一周从周一开始，"下周三"指下一个自然周的周三，"周三"指最近的一个还没过去的周三。

规则：
1. title：简短的待办标题，20 字以内，只写要做的事，以要做的动作或单号开头。原话里的单号、编号、型号、客户代号（例如 L-SLA-261126-FT、GB-LC）必须一字不改地保留。纠正明显的拼音输入错误（例如 "gen'j" 是 "跟进"）。标题里不要出现任何时间和日期（"本周五中午""明天""下周三"这些已经单独识别了），也不要"提醒我""记得""别忘了""比较重要"这类词。例如"FR-NICO-261202-FT 本周五中午提醒我" → "跟进 FR-NICO-261202-FT"；"周五中午提醒我跟进 FR-NICO 的 Fortinet 许可激活情况，比较重要" → "跟进 FR-NICO Fortinet 许可激活"。
2. note：原话里标题装不下、但有用的补充信息；没有就是空字符串。
3. category：从这些分类里选一个最合适的：{cats}。
4. time_kind："deadline" 表示要在某时间之前完成（如"周五前""截止"）；"remind" 表示在某个时刻做或提醒；"none" 表示原话里没有任何时间。
5. datetime：识别出的时间，格式 "YYYY-MM-DD HH:MM"；原话没有时间就是 null，不要自己编造时间。"上午"按 09:00，"中午"按 12:00，"下午"按 14:00，"晚上"按 20:00。只说了日期没说时刻时，填当天 09:00 并把 date_only 设为 true。
6. is_idea：只是想法、灵感、"以后可以研究"这类不急的事为 true；需要去做的事为 false。
7. confident：时间和分类都没有歧义为 true；有歧义（比如周日说"下周三"可能指 3 天后也可能指 10 天后）为 false。
8. priority：原话说了"重要""紧急""急""尽快"是 "high"，说了"不急""有空再"是 "low"，没说就是 ""。

输出格式示例：
{{"title":"给 GB-LC 报价","note":"","category":"客户订单","time_kind":"remind","datetime":"2026-12-02 09:00","date_only":true,"is_idea":false,"confident":true,"priority":""}}"#,
        now = now.format("%Y-%m-%d %H:%M"),
        cats = categories.join("、"),
    );
    if !examples.is_empty() {
        s.push_str("\n\n用户以前手动改过的结果如下，请参考用户的习惯（时间是相对当时记录时刻的）：");
        for (raw, result) in examples {
            s.push_str(&format!("\n原话：{raw}\n用户改成：{result}"));
        }
    }
    s
}

/// 从模型回复里取出 JSON（有的模型会包一层 ```json）。
pub fn extract_json(text: &str) -> Option<AiOut> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    from_json(&text[start..=end])
}

/// 读 AI 给的 JSON：有的模型会把空的字段写成 null，当成没写，免得整条都读不出来
pub fn from_json<T: serde::de::DeserializeOwned>(json: &str) -> Option<T> {
    fn drop_nulls(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => {
                m.retain(|_, x| !x.is_null());
                m.values_mut().for_each(drop_nulls);
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(drop_nulls),
            _ => {}
        }
    }
    let mut v: serde_json::Value = serde_json::from_str(json).ok()?;
    drop_nulls(&mut v);
    serde_json::from_value(v).ok()
}

pub async fn organize(
    cfg: &ProviderCfg,
    raw: &str,
    now: NaiveDateTime,
    categories: &[String],
    local_hint: &str,
    examples: &[(String, String)],
) -> Result<AiOut, String> {
    let user = format!("{raw}\n\n（本地规则识别的时间，仅供参考：{local_hint}）");
    let content = chat(cfg, &system_prompt(now, categories, examples), &user, 0.2, 40).await?;
    extract_json(&content).ok_or_else(|| {
        let short: String = content.chars().take(200).collect();
        format!("AI 没有按格式回复：{short}")
    })
}

/// 调一次对话接口，返回 AI 回复的文字
pub async fn chat(cfg: &ProviderCfg, system: &str, user: &str, temperature: f32, timeout_secs: u64) -> Result<String, String> {
    let url = format!("{}/chat/completions", cfg.base_url.trim().trim_end_matches('/'));
    let body = serde_json::json!({
        "model": cfg.model.trim(),
        "temperature": temperature,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
    });
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(&url)
        .bearer_auth(cfg.api_key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("连不上 AI 服务：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let short: String = text.chars().take(300).collect();
        return Err(format!("AI 服务返回错误 {status}：{short}"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("AI 回复格式不对：{e}"))?;
    Ok(v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string())
}

/// 按顺序试几家服务商（主的不通就用备用的），返回第一家的回复
pub async fn chat_any(cfgs: &[ProviderCfg], system: &str, user: &str, temperature: f32, timeout_secs: u64) -> Result<String, String> {
    let mut last = "还没设置 AI".to_string();
    for cfg in cfgs {
        match chat(cfg, system, user, temperature, timeout_secs).await {
            Ok(t) if !t.trim().is_empty() => return Ok(t),
            Ok(_) => last = "AI 没有回复内容".into(),
            Err(e) => {
                eprintln!("AI 调用失败（{}）：{e}", cfg.base_url);
                last = e;
            }
        }
    }
    Err(last)
}

/// 取服务商的模型列表，去掉明显不是聊天用的（向量、语音、画图等）。
pub async fn list_models(cfg: &ProviderCfg) -> Result<Vec<String>, String> {
    if cfg.api_key.trim().is_empty() {
        return Err("请先填写 API Key".into());
    }
    let url = format!("{}/models", cfg.base_url.trim().trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(&url)
        .bearer_auth(cfg.api_key.trim())
        .send()
        .await
        .map_err(|e| format!("连不上 AI 服务：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let short: String = text.chars().take(200).collect();
        return Err(format!("这家服务商不支持取模型列表，或 Key 不对（{status}）：{short}"));
    }
    Ok(model_ids(&text))
}

fn model_ids(json: &str) -> Vec<String> {
    const SKIP: [&str; 12] =
        ["embed", "tts", "whisper", "dall-e", "image", "audio", "moderation", "realtime", "transcribe", "rerank", "speech", "vision-exp"];
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let mut ids: Vec<String> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        // Gemini 返回的是 models/xxx
        .map(|id| id.trim_start_matches("models/").to_string())
        .filter(|id| {
            let l = id.to_lowercase();
            !SKIP.iter().any(|k| l.contains(k))
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// 把 AI 结果换成本地排期规则能用的格式。返回 (识别结果, AI 是否有把握)。
pub fn to_parsed(out: &AiOut) -> (Parsed, bool) {
    let mut p = Parsed { deadline: out.time_kind == "deadline", idea: out.is_idea, ..Default::default() };
    if out.time_kind != "none" {
        if let Some(s) = out.datetime.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(d) = parse_dt(s) {
                p.date = Some(d.date());
                if !out.date_only {
                    p.time = Some(d.time());
                }
            } else if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                p.date = Some(d);
            }
        }
    }
    if p.date.is_none() && p.time.is_none() {
        p.deadline = false;
    }
    // date_only 的截止按 18:00、提醒按 9:00，由排期规则决定
    if out.date_only {
        p.time = None::<NaiveTime>;
    }
    (p, out.confident)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeparse::{plan, Kind};

    #[test]
    fn parses_fenced_json() {
        let out = extract_json(
            "```json\n{\"title\":\"L-SLA-261126-FT 发货\",\"category\":\"客户订单\",\"time_kind\":\"none\",\"datetime\":null,\"confident\":true}\n```",
        )
        .unwrap();
        assert_eq!(out.title, "L-SLA-261126-FT 发货");
        let now = parse_dt("2026-11-29 15:49").unwrap();
        let (p, _) = to_parsed(&out);
        // AI 没给时间、又不是想法：默认今天 17:00
        let pl = plan(&p, now);
        assert_eq!(pl.kind, Kind::Remind);
        assert_eq!(pl.due_at, parse_dt("2026-11-29 17:00"));
    }

    #[test]
    fn null_fields_are_ok() {
        let out = extract_json(r#"{"title":"报价","note":null,"category":null,"datetime":null,"date_only":null,"priority":null}"#).unwrap();
        assert_eq!((out.title.as_str(), out.note.as_str(), out.date_only), ("报价", "", false));
    }

    #[test]
    fn deadline_date_only() {
        let out = AiOut {
            time_kind: "deadline".into(),
            datetime: Some("2026-12-04 09:00".into()),
            date_only: true,
            ..Default::default()
        };
        let (p, _) = to_parsed(&out);
        let pl = plan(&p, parse_dt("2026-11-29 15:49").unwrap());
        assert_eq!(pl.due_at, parse_dt("2026-12-04 18:00"));
        assert_eq!(pl.next_remind_at, parse_dt("2026-12-03 09:00"));
    }

    #[test]
    fn model_list_skips_non_chat_models() {
        let ids = model_ids(
            r#"{"data":[{"id":"gpt-6.2-sol"},{"id":"text-embedding-3-large"},{"id":"models/gemini-4-hydrogen"},{"id":"gpt-6-luna"},{"id":"tts-2"}]}"#,
        );
        assert_eq!(ids, ["gemini-4-hydrogen", "gpt-6-luna", "gpt-6.2-sol"]);
        assert!(model_ids("not json").is_empty());
    }

    #[test]
    fn prompt_mentions_weekday_and_categories() {
        let s = system_prompt(parse_dt("2026-11-29 15:49").unwrap(), &["客户订单".into()], &[]);
        assert!(s.contains("星期日"));
        assert!(s.contains("客户订单"));
    }
}
