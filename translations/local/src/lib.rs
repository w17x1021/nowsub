use nowsub_module_api::{Bytes, Emit, Handle, TranslationApi, ABI};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{io::Read, mem::size_of, ptr, time::Duration};

const MAX_CHARS: usize = 1000;
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_BYTES: u64 = 32 * 1024;

#[derive(Deserialize)]
struct Config {
    target: Target,
    directions: Option<Vec<Route>>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Auto,
    Zh,
    Ja,
    En,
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

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
enum Route {
    #[serde(rename = "zh-ja")]
    ZhJa,
    #[serde(rename = "ja-zh")]
    JaZh,
    #[serde(rename = "yue-zh")]
    YueZh,
    #[serde(rename = "zh-en")]
    ZhEn,
    #[serde(rename = "en-zh")]
    EnZh,
}

impl Route {
    fn for_caption(target: Target, language: Option<&str>) -> Option<Self> {
        let source = language?.split('-').next()?;
        match (target, source) {
            (Target::Auto | Target::Ja, "zh") => Some(Self::ZhJa),
            (Target::Auto | Target::Zh, "ja") => Some(Self::JaZh),
            (Target::Auto | Target::Zh, "yue") => Some(Self::YueZh),
            (Target::En, "zh") => Some(Self::ZhEn),
            (Target::Auto | Target::Zh, "en") => Some(Self::EnZh),
            _ => None,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::ZhJa | Self::ZhEn => "zh",
            Self::JaZh => "ja",
            Self::YueZh => "yue",
            Self::EnZh => "en",
        }
    }

    fn target(self) -> &'static str {
        match self {
            Self::ZhJa => "ja",
            Self::JaZh | Self::YueZh | Self::EnZh => "zh",
            Self::ZhEn => "en",
        }
    }

    fn endpoint(self) -> (u16, &'static str) {
        let (variable, default_port, path) = match self {
            Self::ZhJa => ("NOWSUB_ZH_JA_PORT", 8090, "/v1/translate/ja"),
            Self::JaZh => ("NOWSUB_JA_ZH_PORT", 8091, "/v1/translate/zh"),
            Self::YueZh => ("NOWSUB_YUE_ZH_PORT", 8085, "/v1/chat/completions"),
            Self::ZhEn => ("NOWSUB_ZH_EN_PORT", 8092, "/v1/translate/en"),
            Self::EnZh => ("NOWSUB_EN_ZH_PORT", 8093, "/v1/translate/zh"),
        };
        let port = std::env::var(variable)
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .unwrap_or(default_port);
        (port, path)
    }

    fn request(self, text: &str, chars: usize) -> Value {
        if self == Self::YueZh {
            json!({
                "model": "local-small-chat",
                "messages": [{
                    "role": "user",
                    "content": format!("将下面粤语翻译成简体中文普通话，只输出译文。不要解释，不要扩写，不要省略，保持原句数量和信息量：

{text}")
                }],
                "temperature": 0.1,
                "top_p": 0.6,
                "max_tokens": (chars * 3).clamp(32, 256),
                "stream": false,
            })
        } else {
            json!({ "text": text })
        }
    }

    fn response(self, value: &Value) -> Option<Translation<'_>> {
        let text = match self {
            Self::YueZh => {
                let choice = value.get("choices")?.get(0)?;
                if choice.get("finish_reason")?.as_str()? != "stop" {
                    return None;
                }
                choice.get("message")?.get("content")?.as_str()?
            }
            _ => {
                if value.get("target_language")?.as_str()? != self.target() {
                    return None;
                }
                value.get("translation")?.as_str()?
            }
        }
        .trim();
        (!text.is_empty()).then_some(Translation {
            text,
            lang: self.target(),
        })
    }
}

struct LocalTranslator {
    config: Config,
    client: ureq::Agent,
}

fn client() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(300))
        .timeout(Duration::from_millis(1500))
        .redirects(0)
        .try_proxy_from_env(false)
        .build()
}

impl LocalTranslator {
    fn translate(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let caption = serde_json::from_slice::<Caption<'_>>(bytes).ok()?;
        let text = caption.text.trim();
        let chars = text.chars().count();
        if !(1..=MAX_CHARS).contains(&chars) {
            return None;
        }

        let language = caption.lang.as_deref()?.split('-').next()?;
        let fallback = Route::for_caption(self.config.target, Some(language));
        let routes = self
            .config
            .directions
            .as_deref()
            .unwrap_or(fallback.as_slice());
        let mut translations = routes
            .iter()
            .filter(|route| route.source() == language)
            .filter_map(|route| {
                let (port, path) = route.endpoint();
                let value = self.request(port, path, &route.request(text, chars))?;
                serde_json::to_value(route.response(&value)?).ok()
            });
        let mut primary = translations.next()?;
        let additional: Vec<_> = translations.collect();
        if !additional.is_empty() {
            primary["additional"] = json!(additional);
        }
        serde_json::to_vec(&primary).ok()
    }

    fn request(&self, port: u16, path: &str, body: &Value) -> Option<Value> {
        // 只向已知的回环接口发送字幕。禁止使用系统代理和重定向。
        let response = self
            .client
            .post(&format!("http://127.0.0.1:{port}{path}"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::to_string(body).ok()?)
            .ok()?;
        if response.status() != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }
}

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(config) = serde_json::from_slice::<Config>(config.as_slice()) else {
        return ptr::null_mut();
    };
    Box::into_raw(Box::new(LocalTranslator {
        config,
        client: client(),
    }))
    .cast()
}

unsafe extern "C" fn close(handle: Handle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle.cast::<LocalTranslator>()));
    }
}

unsafe extern "C" fn translate(handle: Handle, input: Bytes, emit: Emit, context: Handle) -> i32 {
    let Some(translator) = handle.cast::<LocalTranslator>().as_ref() else {
        return 0;
    };
    if input.len > MAX_REQUEST_BYTES {
        return 0;
    }
    let Some(output) = translator.translate(input.as_slice()) else {
        return 0;
    };
    emit(context, Bytes::borrowed(&output));
    1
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn auto_chooses_direction_and_manual_target_keeps_its_scope() {
        assert_eq!(
            Route::for_caption(Target::Auto, Some("zh")),
            Some(Route::ZhJa)
        );
        assert_eq!(
            Route::for_caption(Target::Auto, Some("ja")),
            Some(Route::JaZh)
        );
        assert_eq!(
            Route::for_caption(Target::Auto, Some("yue")),
            Some(Route::YueZh)
        );
        assert!(Route::for_caption(Target::Ja, Some("ja")).is_none());
        assert!(Route::for_caption(Target::Zh, Some("zh")).is_none());
        assert!(Route::for_caption(Target::Auto, None).is_none());
    }

    #[test]
    fn sends_and_reads_utf8_on_a_local_translation_service() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut stream = BufReader::new(&mut socket);
            let mut line = String::new();
            stream.read_line(&mut line).unwrap();
            assert_eq!(line, "POST /v1/translate/zh HTTP/1.1\r\n");
            let mut length = 0;
            loop {
                line.clear();
                assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = rest.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["text"],
                "ありがとう"
            );
            let body = r#"{"target_language":"zh","translation":"谢谢"}"#;
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let translator = LocalTranslator {
            config: Config {
                target: Target::Auto,
                directions: None,
            },
            client: client(),
        };
        let route = Route::JaZh;
        let response = translator
            .request(port, route.endpoint().1, &route.request("ありがとう", 5))
            .unwrap();
        assert_eq!(route.response(&response).unwrap().text, "谢谢");
        server.join().unwrap();
    }

    #[test]
    fn cantonese_matches_the_existing_guard_contract() {
        let body = Route::YueZh.request("我哋听日再倾", 7);
        assert_eq!(Route::YueZh.endpoint().1, "/v1/chat/completions");
        assert_eq!(body["model"], "local-small-chat");
        assert_eq!(body["stream"], false);
        assert!(body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .ends_with("我哋听日再倾"));
        let response =
            json!({"choices":[{"finish_reason":"stop","message":{"content":"我们明天再谈"}}]});
        assert_eq!(
            Route::YueZh.response(&response).unwrap().text,
            "我们明天再谈"
        );
        let blocked =
            json!({"choices":[{"finish_reason":"content_filter","message":{"content":"原字幕"}}]});
        assert!(Route::YueZh.response(&blocked).is_none());
    }
}
