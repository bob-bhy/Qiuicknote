//! 语音记一条：界面录好 16kHz 单声道 WAV，交给支持语音的 AI 服务转成文字，填回输入框。
//! - OpenAI、智谱 GLM：/audio/transcriptions（上传文件）
//! - 通义千问：qwen-asr 模型，走对话接口，音频放在 input_audio 里
//! - Gemini：用设置里的对话模型，音频放在 input_audio 里，让它逐字转写
//! - DeepSeek 不支持语音
//! 主服务商不支持语音时，用其他填了 Key 的服务商。

use crate::settings::{ProviderCfg, Settings};
use base64::Engine;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// 支持语音的服务商，按顺序：当前的、备用的、其他填了 Key 的
pub fn targets(s: &Settings) -> Vec<(String, ProviderCfg)> {
    let mut order = vec![s.provider.clone(), s.fallback.clone()];
    for k in ["openai", "glm", "qwen", "gemini"] {
        order.push(k.to_string());
    }
    let mut out: Vec<(String, ProviderCfg)> = Vec::new();
    for k in order {
        if k.is_empty() || !supports(&k) || out.iter().any(|(x, _)| *x == k) {
            continue;
        }
        if let Some(c) = s.providers.get(&k).filter(|c| !c.api_key.trim().is_empty()) {
            out.push((k, c.clone()));
        }
    }
    out
}

pub fn supports(key: &str) -> bool {
    matches!(key, "openai" | "glm" | "qwen" | "gemini")
}

pub fn name(key: &str) -> &'static str {
    match key {
        "openai" => "OpenAI",
        "glm" => "智谱 GLM",
        "qwen" => "通义千问",
        "gemini" => "Gemini",
        "deepseek" => "DeepSeek",
        _ => "AI",
    }
}

pub const NO_VOICE: &str = "语音转文字要用 OpenAI、智谱、通义千问或 Gemini 的 Key（DeepSeek 不支持语音），在设置里填一家就行。也可以用系统自带的听写：Windows 按 Win+H，Mac 按两下 Fn 键。";

fn client(secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder().timeout(Duration::from_secs(secs)).build().map_err(|e| e.to_string())
}

fn base(cfg: &ProviderCfg) -> String {
    cfg.base_url.trim().trim_end_matches('/').to_string()
}

/// 手工拼 multipart/form-data（只有一个文件和几个文字字段）
fn multipart(fields: &[(&str, &str)], wav: &[u8]) -> (String, Vec<u8>) {
    let boundary = format!(
        "----quicknote{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    );
    let mut b: Vec<u8> = Vec::new();
    for (k, v) in fields {
        b.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    b.extend(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n")
            .as_bytes(),
    );
    b.extend(wav);
    b.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), b)
}

/// 出错时是不是因为模型名不对（换下一个模型再试）
fn model_problem(status: u16, body: &str) -> bool {
    let l = body.to_lowercase();
    status == 404 || (status == 400 && (l.contains("model") || body.contains("模型")))
}

async fn post(req: reqwest::RequestBuilder) -> Result<String, (u16, String)> {
    let resp = req.send().await.map_err(|e| (0, format!("连不上 AI 服务：{e}")))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| (0, e.to_string()))?;
    if status.is_success() {
        Ok(text)
    } else {
        Err((status.as_u16(), text.chars().take(300).collect()))
    }
}

/// 服务商的模型列表里找语音转文字的模型（找不到就用默认的几个）。结果按地址缓存。
async fn models_like(cfg: &ProviderCfg, pats: &[&str], defaults: &[&str]) -> Vec<String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = format!("{}|{}", base(cfg), pats.join(","));
    if let Some(v) = cache.lock().unwrap().get(&key) {
        return v.clone();
    }
    let mut found: Vec<String> = Vec::new();
    if let Ok(c) = client(15) {
        if let Ok(text) = post(c.get(format!("{}/models", base(cfg))).bearer_auth(cfg.api_key.trim())).await {
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            found = v["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str())
                .map(|s| s.trim_start_matches("models/").to_string())
                .filter(|id| {
                    let l = id.to_lowercase();
                    pats.iter().any(|p| l.contains(p)) && !l.contains("realtime") && !l.contains("tts")
                })
                .collect();
            // 便宜、快的（mini、flash）排前面，同类里新的排前面
            found.sort_by_key(|id| {
                let l = id.to_lowercase();
                (!(l.contains("mini") || l.contains("flash")), std::cmp::Reverse(id.clone()))
            });
        }
    }
    for d in defaults {
        if !found.iter().any(|f| f == d) {
            found.push(d.to_string());
        }
    }
    found.truncate(4);
    cache.lock().unwrap().insert(key, found.clone());
    found
}

/// OpenAI、智谱：上传文件
async fn by_upload(cfg: &ProviderCfg, models: &[String], wav: &[u8], hint: &str, glm: bool) -> Result<String, String> {
    let c = client(60)?;
    let mut last = String::from("没有可用的语音模型");
    for m in models {
        let mut fields: Vec<(&str, &str)> = vec![("model", m.as_str())];
        if glm {
            fields.push(("stream", "false"));
        } else {
            fields.extend([("language", "zh"), ("response_format", "json")]);
        }
        if !hint.is_empty() {
            fields.push(("prompt", hint));
        }
        let (ct, body) = multipart(&fields, wav);
        let req = c
            .post(format!("{}/audio/transcriptions", base(cfg)))
            .bearer_auth(cfg.api_key.trim())
            .header("Content-Type", ct)
            .body(body);
        match post(req).await {
            Ok(text) => {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                return Ok(v["text"].as_str().unwrap_or_default().to_string());
            }
            Err((s, e)) => {
                last = format!("{} 转文字失败（{s}）：{e}", if glm { "智谱" } else { "OpenAI" });
                if !model_problem(s, &e) {
                    break;
                }
            }
        }
    }
    Err(last)
}

/// 通义千问、Gemini：对话接口里带音频
async fn by_chat(cfg: &ProviderCfg, model: &str, audio: serde_json::Value, prompt: Option<&str>) -> Result<String, (u16, String)> {
    let c = client(60).map_err(|e| (0, e))?;
    let mut content = vec![];
    if let Some(p) = prompt {
        content.push(serde_json::json!({"type": "text", "text": p}));
    }
    content.push(serde_json::json!({"type": "input_audio", "input_audio": audio}));
    let body = serde_json::json!({
        "model": model,
        "stream": false,
        "messages": [{"role": "user", "content": content}],
    });
    let text = post(c.post(format!("{}/chat/completions", base(cfg))).bearer_auth(cfg.api_key.trim()).json(&body)).await?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| (0, e.to_string()))?;
    let msg = &v["choices"][0]["message"]["content"];
    // 有的服务商 content 是数组
    Ok(match msg {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join(""),
        _ => String::new(),
    })
}

async fn one(key: &str, cfg: &ProviderCfg, wav: &[u8], b64: &str, hint: &str) -> Result<String, String> {
    match key {
        "openai" => {
            let models = models_like(cfg, &["transcribe", "whisper"], &["gpt-4o-mini-transcribe", "whisper-1"]).await;
            by_upload(cfg, &models, wav, hint, false).await
        }
        "glm" => {
            let models = models_like(cfg, &["asr"], &["glm-asr-2512", "glm-asr"]).await;
            by_upload(cfg, &models, wav, hint, true).await
        }
        "qwen" => {
            let models = models_like(cfg, &["asr"], &["qwen3-asr-flash"]).await;
            let mut last = String::new();
            for m in &models {
                let audio = serde_json::json!({"data": format!("data:audio/wav;base64,{b64}")});
                match by_chat(cfg, m, audio, None).await {
                    Ok(t) => return Ok(t),
                    Err((s, e)) => {
                        last = format!("通义千问转文字失败（{s}）：{e}");
                        if !model_problem(s, &e) {
                            break;
                        }
                    }
                }
            }
            Err(last)
        }
        "gemini" => {
            let prompt = format!(
                "把这段录音逐字转写成文字。只输出转写结果，不要加解释、引号或标点以外的符号。{hint}"
            );
            let audio = serde_json::json!({"data": b64, "format": "wav"});
            by_chat(cfg, cfg.model.trim(), audio, Some(&prompt)).await.map_err(|(s, e)| format!("Gemini 转文字失败（{s}）：{e}"))
        }
        _ => Err(NO_VOICE.into()),
    }
}

/// 转写的提示：最近常用的客户代号，帮助认准「GB-LC」这种字母
pub fn hint(codes: &[String]) -> String {
    if codes.is_empty() {
        return "这是一条待办备忘，可能有客户代号（如 GB-LC）、单号和时间。".into();
    }
    format!("这是一条待办备忘，可能有时间和这些客户代号、单号：{}。", codes.join("、"))
}

pub fn clean(text: &str) -> String {
    text.trim()
        .trim_matches(|c| c == '"' || c == '“' || c == '”' || c == '「' || c == '」')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches('。')
        .to_string()
}

pub async fn transcribe(targets: &[(String, ProviderCfg)], b64: &str, hint: &str) -> Result<String, String> {
    if targets.is_empty() {
        return Err(NO_VOICE.into());
    }
    let wav = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| format!("录音数据不对：{e}"))?;
    if wav.len() < 44 + 16000 / 2 {
        return Err("录音太短了，按住说完一句再结束".into());
    }
    let mut last = String::new();
    for (k, cfg) in targets {
        match one(k, cfg, &wav, b64.trim(), hint).await {
            Ok(t) if !clean(&t).is_empty() => return Ok(clean(&t)),
            Ok(_) => last = "没听清，再说一遍试试".into(),
            Err(e) => {
                eprintln!("语音转文字失败（{k}）：{e}");
                last = e;
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_voice_providers() {
        let mut s = Settings::default();
        assert!(targets(&s).is_empty());
        s.providers.get_mut("deepseek").unwrap().api_key = "k".into();
        assert!(targets(&s).is_empty(), "DeepSeek 不支持语音");
        s.providers.get_mut("gemini").unwrap().api_key = "g".into();
        s.providers.get_mut("glm").unwrap().api_key = "z".into();
        let t: Vec<String> = targets(&s).into_iter().map(|t| t.0).collect();
        assert_eq!(t, vec!["glm", "gemini"]);
        s.provider = "gemini".into();
        let t: Vec<String> = targets(&s).into_iter().map(|t| t.0).collect();
        assert_eq!(t, vec!["gemini", "glm"]);
    }

    #[test]
    fn multipart_body() {
        let (ct, b) = multipart(&[("model", "whisper-1")], b"RIFF");
        let boundary = ct.split("boundary=").nth(1).unwrap();
        let s = String::from_utf8(b).unwrap();
        assert!(s.starts_with(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n")));
        assert!(s.contains("filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF\r\n"));
        assert!(s.ends_with(&format!("--{boundary}--\r\n")));
    }

    #[test]
    fn cleans_text() {
        assert_eq!(clean("“明天下午三点跟进 GB-LC。”\n"), "明天下午三点跟进 GB-LC");
        assert_eq!(clean("提醒我\n周五前发货。"), "提醒我 周五前发货");
    }
}
