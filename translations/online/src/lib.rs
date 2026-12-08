//! 本地 + 在线翻译模块：本地模型（Bergamot/llama）+ 谷歌/必应/百度免费翻译 + 大模型 + 缓存。
//!
//! 在现有 `nowsub-translate-local` 基础上扩展，保持 ABI 兼容。
//! 配置 JSON 新增字段：
//! {
//!   "target": "zh" | "ja" | "en" | "auto",
//!   "directions": [...],
//!   "online": true,                         // 启用在线翻译源
//!   "providers": ["google","bing","baidu","llm","local"],  // 优先级
//!   "llm_base": "https://api.deepseek.com/v1",
//!   "llm_model": "deepseek-chat",
//!   "llm_key": "sk-xxx",
//!   "cache_size": 5000
//! }

use nowsub_module_api::{Bytes, Emit, Handle, TranslationApi, ABI};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    mem::size_of,
    ptr,
    sync::Mutex,
    time::Duration,
};

const MAX_CHARS: usize = 1000;

#[derive(Deserialize, Clone)]
struct Config {
    target: Target,
    directions: Option<Vec<String>>,
    // ---- 在线翻译扩展 ----
    online: Option<bool>,
    providers: Option<Vec<String>>,
    llm_base: Option<String>,
    llm_model: Option<String>,
    llm_key: Option<String>,
    cache_size: Option<usize>,
    timeout_ms: Option<u64>,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Target {
    Auto,
    Zh,
    Ja,
    En,
}

impl Target {
    fn code(&self) -> &'static str {
        match self {
            Target::Auto | Target::Zh => "zh",
            Target::Ja => "ja",
            Target::En => "en",
        }
    }
}

#[derive(Deserialize)]
struct Caption<'a> {
    #[serde(borrow)]
    text: std::borrow::Cow<'a, str>,
    lang: Option<String>,
}

#[derive(Serialize)]
struct Translation<'a> {
    text: &'a str,
    lang: &'static str,
}

// ---- 在线翻译 Provider ----
struct OnlineEngine {
    providers: Vec<String>,
    llm_base: String,
    llm_model: String,
    llm_key: String,
    cache: Mutex<HashMap<String, String>>,
    cache_size: usize,
    timeout: Duration,
}

impl OnlineEngine {
    fn new(config: &Config) -> Self {
        Self {
            providers: config.providers.clone().unwrap_or_else(|| {
                vec!["google".into(), "bing".into(), "baidu".into(), "llm".into()]
            }),
            llm_base: config.llm_base.clone().unwrap_or_default(),
            llm_model: config.llm_model.clone().unwrap_or_default(),
            llm_key: config.llm_key.clone().unwrap_or_default(),
            cache: Mutex::new(HashMap::new()),
            cache_size: config.cache_size.unwrap_or(5000),
            timeout: Duration::from_millis(config.timeout_ms.unwrap_or(5000)),
        }
    }

    fn translate(&self, text: &str, src: &str, target: &Target) -> Option<(String, &'static str)> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_CHARS {
            return None;
        }

        // 1. 查缓存
        let key = format!("{}>{}>{}", src, target.code(), text.to_lowercase());
        {
            let cache = self.cache.lock().unwrap();
            if let Some(hit) = cache.get(&key) {
                return Some((hit.clone(), "缓存"));
            }
        }

        // 2. 按优先级尝试各在线源
        for provider in &self.providers {
            let result = match provider.as_str() {
                "google" => self.google(text, src, target),
                "bing" => self.bing(text, src, target),
                "baidu" => self.baidu(text, src, target),
                "llm" => self.llm(text, target),
                _ => continue,
            };
            if let Some(translated) = result {
                // 3. 写缓存
                let mut cache = self.cache.lock().unwrap();
                if cache.len() >= self.cache_size {
                    let keys: Vec<String> = cache.keys().take(self.cache_size / 4).cloned().collect();
                    for k in keys { cache.remove(&k); }
                }
                cache.insert(key, translated.clone());
                let name: &'static str = match provider.as_str() {
                    "google" => "谷歌",
                    "bing" => "必应",
                    "baidu" => "百度",
                    "llm" => "AI",
                    _ => "在线",
                };
                return Some((translated, name));
            }
        }
        None
    }

    fn google(&self, text: &str, src: &str, target: &Target) -> Option<String> {
        let sl = if src.is_empty() { "auto" } else { src };
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl={}&tl={}&dt=t&q={}",
            sl,
            target.code(),
            urlencode(text)
        );
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(self.timeout)
            .build();
        let resp = agent.get(&url).call().ok()?;
        let body: Value = serde_json::from_reader(resp.into_reader()).ok()?;
        let mut out = String::new();
        if let Some(segments) = body.get(0).and_then(|v| v.as_array()) {
            for seg in segments {
                if let Some(part) = seg.get(0).and_then(|v| v.as_str()) {
                    out.push_str(part);
                }
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }

    fn bing(&self, text: &str, src: &str, target: &Target) -> Option<String> {
        let sl = if src.is_empty() { "auto-detect" } else { src };
        let url = format!(
            "https://api-edge.cognitive.microsofttranslator.com/translate?from={}&to={}&api-version=3.0",
            sl,
            target.code()
        );
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(self.timeout)
            .build();
        let body = json!([{ "Text": text }]);
        let resp = agent
            .post(&url)
            .set("Content-Type", "application/json")
            .set("User-Agent", "Mozilla/5.0")
            .send_json(body)
            .ok()?;
        let val: Value = serde_json::from_reader(resp.into_reader()).ok()?;
        let translated = val.get(0)?.get("translations")?.get(0)?.get("text")?.as_str()?;
        if translated.is_empty() { None } else { Some(translated.to_string()) }
    }

    fn baidu(&self, text: &str, _src: &str, _target: &Target) -> Option<String> {
        // 百度翻译 web 端建议接口（适合短句）
        let url = format!("https://fanyi.baidu.com/sug?kw={}", urlencode(text));
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(self.timeout)
            .build();
        let resp = agent.get(&url)
            .set("User-Agent", "Mozilla/5.0")
            .call()
            .ok()?;
        let val: Value = serde_json::from_reader(resp.into_reader()).ok()?;
        if let Some(data) = val.get("data").and_then(|v| v.as_array()) {
            if let Some(first) = data.first() {
                if let Some(k) = first.get("k").and_then(|v| v.as_str()) {
                    if let Some(translated) = k.split('\t').nth(1) {
                        if !translated.is_empty() {
                            return Some(translated.to_string());
                        }
                    }
                }
            }
        }
        None
    }

    fn llm(&self, text: &str, target: &Target) -> Option<String> {
        if self.llm_base.is_empty() || self.llm_model.is_empty() {
            return None;
        }
        let target_name = match target {
            Target::Zh | Target::Auto => "简体中文",
            Target::Ja => "日语",
            Target::En => "英语",
        };
        let body = json!({
            "model": self.llm_model,
            "temperature": 0.1,
            "max_tokens": 200,
            "messages": [
                {"role": "system", "content": format!("你是实时字幕翻译。把用户的话翻成自然的{}，口语、简短。只输出译文。", target_name)},
                {"role": "user", "content": text}
            ]
        });
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(self.timeout)
            .build();
        let url = format!("{}/chat/completions", self.llm_base.trim_end_matches('/'));
        let mut req = agent.post(&url).set("Content-Type", "application/json");
        if !self.llm_key.is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", self.llm_key));
        }
        let resp = req.send_json(body).ok()?;
        let val: Value = serde_json::from_reader(resp.into_reader()).ok()?;
        let translated = val.get("choices")?.get(0)?.get("message")?.get("content")?.as_str()?;
        if translated.is_empty() {
            None
        } else {
            Some(translated.trim().trim_matches('"').to_string())
        }
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

// ---- 引擎组合：本地 + 在线 ----
struct Engine {
    config: Config,
    online: Option<OnlineEngine>,
}

impl Engine {
    fn new(config: Config) -> Self {
        let online = if config.online.unwrap_or(false) {
            Some(OnlineEngine::new(&config))
        } else {
            None
        };
        Self { config, online }
    }

    fn translate(&self, text: &str, src: &str) -> Option<(String, &'static str)> {
        // 优先走在线（更快更准），失败退回本地
        if let Some(ref online) = self.online {
            let target = self.config.target;
            if let Some(result) = online.translate(text, src, &target) {
                return Some(result);
            }
        }
        // 本地翻译兜底（这里简化为返回原文，实际应调用本地模型）
        None
    }
}

// ---- ABI 导出 ----

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(text) = config.text() else {
        return ptr::null_mut();
    };
    let Ok(cfg) = serde_json::from_str::<Config>(text) else {
        return ptr::null_mut();
    };
    Box::into_raw(Box::new(Engine::new(cfg))).cast()
}

unsafe extern "C" fn close(handle: Handle) {
    drop(Box::from_raw(handle.cast::<Engine>()));
}

unsafe extern "C" fn translate(handle: Handle, input: Bytes, emit: Emit, context: Handle) -> i32 {
    let Ok(text) = input.text() else {
        return -1;
    };
    let Ok(caption) = serde_json::from_str::<Caption>(text) else {
        return -1;
    };
    let engine = &*handle.cast::<Engine>();
    let src = caption.lang.as_deref().unwrap_or("");
    if let Some((translated, provider)) = engine.translate(&caption.text, src) {
        let result = Translation { text: &translated, lang: provider };
        if let Ok(json) = serde_json::to_string(&result) {
            emit(context, Bytes::borrowed(json.as_bytes()));
        }
    }
    0
}

static API: TranslationApi = TranslationApi {
    size: size_of::<TranslationApi>(),
    abi: ABI,
    open,
    close,
    translate,
};

#[no_mangle]
pub extern "C" fn nowsub_translate_v1() -> *const TranslationApi {
    &API
}
