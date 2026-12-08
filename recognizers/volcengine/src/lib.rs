mod protocol;

use anyhow::{bail, Context, Result};
use futures_util::{future::try_join, SinkExt, StreamExt};
use nowsub_module_api::{AsrApi, Bytes, Emit, Handle, ABI};
use serde::{Deserialize, Serialize};
use std::{
    env,
    mem::size_of,
    ptr, slice,
    time::{Duration, Instant},
};
use tokio::runtime::{Builder, Runtime};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        client::IntoClientRequest,
        http::{header::HeaderName, HeaderMap, HeaderValue},
        protocol::WebSocketConfig,
        Message,
    },
};

// 单次提交一段音频时，只有这个端点接受明确的 audio.language。
const ENDPOINT: &str = "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_nostream";
const DEFAULT_RESOURCE: &str = "volc.seedasr.sauc.duration";
const LEGACY_RESOURCE: &str = "volc.bigasr.sauc.duration";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_SAMPLES: usize = protocol::SAMPLE_RATE as usize * 120;

#[derive(Deserialize)]
struct Config {
    language: String,
    use_itn: bool,
}

#[derive(Clone, Copy)]
struct Language {
    tag: &'static str,
    provider: &'static str,
}

fn selected_language(language: &str) -> Result<Option<Language>> {
    let (tag, provider) = match language {
        "auto" | "mixed" => return Ok(None),
        "zh" => ("zh", "zh-CN"),
        "ja" => ("ja", "ja-JP"),
        "yue" => ("yue", "yue-CN"),
        "en" => ("en", "en-US"),
        "ko" => ("ko", "ko-KR"),
        _ => bail!("火山引擎不支持该识别语言"),
    };
    Ok(Some(Language { tag, provider }))
}

#[derive(Serialize)]
struct Caption<'a> {
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<&'static str>,
    ends_sentence: bool,
}

struct Session {
    runtime: Runtime,
    headers: HeaderMap,
    language: Option<Language>,
    start_frame: Vec<u8>,
    retry_at: Option<Instant>,
}

fn optional_header(name: &str, legacy: Option<&str>) -> Result<Option<HeaderValue>> {
    let value = env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| legacy.and_then(|legacy| env::var(legacy).ok()))
        .filter(|value| !value.is_empty());
    value
        .map(|value| HeaderValue::from_str(&value).with_context(|| format!("{name} 无效")))
        .transpose()
}

fn credentials() -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    let default_resource = if let Some(mut api_key) = optional_header("NOWSUB_VOLC_API_KEY", None)?
    {
        api_key.set_sensitive(true);
        headers.insert(HeaderName::from_static("x-api-key"), api_key);
        DEFAULT_RESOURCE
    } else {
        for (name, legacy, header) in [
            ("NOWSUB_VOLC_APP_KEY", "DOUBAO_APP_KEY", "x-api-app-key"),
            (
                "NOWSUB_VOLC_ACCESS_KEY",
                "DOUBAO_ACCESS_KEY",
                "x-api-access-key",
            ),
        ] {
            let mut value =
                optional_header(name, Some(legacy))?.with_context(|| format!("需设置 {name}"))?;
            value.set_sensitive(true);
            headers.insert(HeaderName::from_static(header), value);
        }
        LEGACY_RESOURCE
    };
    let resource = optional_header("NOWSUB_VOLC_RESOURCE_ID", Some("DOUBAO_RESOURCE_ID"))?
        .unwrap_or_else(|| HeaderValue::from_static(default_resource));
    headers.insert(HeaderName::from_static("x-api-resource-id"), resource);
    Ok(headers)
}

impl Session {
    fn create(config: Config) -> Result<Self> {
        let language = selected_language(&config.language)?;
        Ok(Self {
            headers: credentials()?,
            language,
            start_frame: protocol::start(language.map(|lang| lang.provider), config.use_itn)?,
            runtime: Builder::new_current_thread().enable_all().build()?,
            retry_at: None,
        })
    }
}

async fn exchange(
    headers: &HeaderMap,
    start_frame: &[u8],
    samples: &[f32],
) -> Result<Option<String>> {
    let mut request = ENDPOINT.into_client_request()?;
    request.headers_mut().extend(headers.clone());
    let request_id = HeaderValue::from_str(&uuid::Uuid::new_v4().to_string())?;
    request.headers_mut().insert(
        HeaderName::from_static("x-api-request-id"),
        request_id.clone(),
    );
    request
        .headers_mut()
        .insert(HeaderName::from_static("x-api-connect-id"), request_id);
    let mut ws_config = WebSocketConfig::default();
    ws_config.max_message_size = Some(protocol::MAX_RESPONSE_BYTES);
    ws_config.max_frame_size = Some(protocol::MAX_RESPONSE_BYTES);
    let (socket, _) = connect_async_with_config(request, Some(ws_config), false)
        .await
        .context("建立火山引擎连接失败")?;
    let (mut send, mut receive) = socket.split();

    // 服务端确认每个音频包，收发并行避免积压确认消息。
    let upload = async {
        send.send(Message::Binary(start_frame.to_vec())).await?;
        let chunks = samples.chunks(protocol::PACKET_SAMPLES);
        let total = chunks.len();
        for (index, chunk) in chunks.enumerate() {
            let is_last = index + 1 == total;
            send.send(Message::Binary(protocol::audio(chunk, is_last)?))
                .await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let download = async {
        let mut text = None;
        while let Some(message) = receive.next().await {
            match message? {
                Message::Binary(packet) => {
                    let response = protocol::response(&packet)?;
                    if response.text.is_some() {
                        text = response.text;
                    }
                    if response.last {
                        return Ok(text);
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        bail!("火山引擎连接在最终结果到达前关闭");
    };
    let (_, text) = try_join(upload, download).await?;
    Ok(text)
}

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let session = serde_json::from_slice(config.as_slice())
        .context("火山引擎识别配置无效")
        .and_then(Session::create);
    match session {
        Ok(session) => Box::into_raw(Box::new(session)).cast(),
        Err(error) => {
            eprintln!("[volcengine] {error}");
            ptr::null_mut()
        }
    }
}

unsafe extern "C" fn close(handle: Handle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle.cast::<Session>()));
    }
}

unsafe extern "C" fn decode(
    handle: Handle,
    samples: *const f32,
    frames: usize,
    rate: u32,
    emit: Emit,
    context: Handle,
) -> i32 {
    if handle.is_null()
        || samples.is_null()
        || rate != protocol::SAMPLE_RATE
        || frames > MAX_SAMPLES
    {
        return -1;
    }
    if frames == 0 {
        return 0;
    }
    let session = &mut *handle.cast::<Session>();
    if session.retry_at.is_some_and(|time| time > Instant::now()) {
        return -1;
    }
    let samples = slice::from_raw_parts(samples, frames);
    let result = session.runtime.block_on(async {
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            exchange(&session.headers, &session.start_frame, samples),
        )
        .await
        .context("火山引擎识别超时")?
    });
    let text = match result {
        Ok(text) => {
            session.retry_at = None;
            text.unwrap_or_default()
        }
        Err(error) => {
            session.retry_at = Some(Instant::now() + RETRY_DELAY);
            // 错误链可能含网络响应内容，只记录最外层错误。
            eprintln!("[volcengine] {error}");
            return -1;
        }
    };
    let text = text.trim();
    if text.is_empty() {
        return 0;
    }
    let caption = Caption {
        text,
        lang: session.language.map(|lang| lang.tag),
        ends_sentence: text.ends_with(['。', '！', '？', '.', '!', '?']),
    };
    let Ok(json) = serde_json::to_vec(&caption) else {
        return -1;
    };
    emit(context, Bytes::borrowed(&json));
    1
}

static API: AsrApi = AsrApi {
    size: size_of::<AsrApi>(),
    abi: ABI,
    open,
    close,
    decode,
};

#[no_mangle]
pub extern "C" fn nowsub_asr_v1() -> *const AsrApi {
    &API
}
