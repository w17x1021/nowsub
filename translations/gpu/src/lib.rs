//! GPU 翻译引擎（方案二）：ONNX Runtime + NLLB-200 多语言模型。
//!
//! 支持 日→中、中→日、英→中、中→英，运行在显卡（CUDA），失败自动回退 CPU provider。
//!
//! 配置 JSON：
//! {
//!   "target": "zh" | "ja" | "en",
//!   "model_dir": "C:/.../models/nllb",
//!   "encoder": "encoder_model_fp16.onnx",
//!   "decoder": "decoder_model_fp16.onnx",
//!   "tokenizer": "tokenizer.json",
//!   "max_tokens": 64
//! }

use nowsub_module_api::{Bytes, Emit, Handle, TranslationApi, ABI};
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::ptr;
use tokenizers::Tokenizer;

const MAX_CHARS: usize = 500;

#[derive(Deserialize, Clone)]
struct Config {
    #[serde(default = "default_target")]
    target: String,
    #[serde(default)]
    model_dir: Option<String>,
    #[serde(default)]
    directions: Option<Vec<String>>,
    #[serde(default = "default_encoder")]
    encoder: String,
    #[serde(default = "default_decoder")]
    decoder: String,
    #[serde(default = "default_tokenizer")]
    tokenizer: String,
    #[serde(default = "default_max_tokens")]
    max_tokens: usize,
}

fn resolve_model_dir(configured: Option<&str>) -> PathBuf {
    if let Some(value) = configured {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    if let Ok(value) = std::env::var("NOWSUB_GPU_TR_MODEL") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    // 默认：当前进程 exe 所在目录/models/nllb
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("models").join("nllb");
        }
    }
    PathBuf::from("models/nllb")
}

fn default_target() -> String {
    String::from("auto")
}

fn default_encoder() -> String {
    String::from("encoder_model_fp16.onnx")
}
fn default_decoder() -> String {
    String::from("decoder_model_fp16.onnx")
}
fn default_tokenizer() -> String {
    String::from("tokenizer.json")
}
fn default_max_tokens() -> usize {
    64
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Target {
    Zh,
    Ja,
    En,
}

impl Target {
    fn code(&self) -> &'static str {
        match self {
            Target::Zh => "zho_Hans",
            Target::Ja => "jpn_Jpan",
            Target::En => "eng_Latn",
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

struct Engine {
    target: Target,
    directions: Vec<String>,
    encoder: Mutex<Session>,
    decoder: Mutex<Session>,
    tokenizer: Tokenizer,
    max_tokens: usize,
    eos_ids: Vec<u32>,
    pad_id: u32,
}

impl Engine {
    fn new(config: Config) -> Option<Self> {
        let dir = resolve_model_dir(config.model_dir.as_deref());
        eprintln!("[gpu-tr] model_dir={}", dir.display());
        let target = match config.target.as_str() {
            "zh" => Target::Zh,
            "ja" => Target::Ja,
            "en" => Target::En,
            _ => Target::Zh,
        };
        let directions = config.directions.clone().unwrap_or_default();
        let tokenizer_path = dir.join(&config.tokenizer);
        if !tokenizer_path.is_file() {
            eprintln!("[gpu-tr] 缺少 tokenizer: {}", tokenizer_path.display());
            return None;
        }
        let tokenizer = Tokenizer::from_file(&tokenizer_path).ok()?;

        let encoder = build_session(&dir.join(&config.encoder))?;
        let decoder = build_session(&dir.join(&config.decoder))?;

        let mut eos_ids = Vec::new();
        for token in ["</s>", "<s>"] {
            if let Some(id) = tokenizer.token_to_id(token) {
                eos_ids.push(id);
            }
        }
        if eos_ids.is_empty() {
            eos_ids.push(2);
        }
        let pad_id = tokenizer.token_to_id("<pad>").unwrap_or(1);

        eprintln!(
            "[gpu-tr] ready target={:?} encoder={} decoder={}",
            config.target, config.encoder, config.decoder
        );
        Some(Self {
            target,
            directions,
            encoder: Mutex::new(encoder),
            decoder: Mutex::new(decoder),
            tokenizer,
            max_tokens: config.max_tokens.max(8),
            eos_ids,
            pad_id,
        })
    }

    /// 按路由/源语言决定目标语言（支持 日→中、中→日、英→中、中→英）
    fn resolve_target(&self, src: &str) -> Target {
        for direction in &self.directions {
            let mut parts = direction.split('-');
            let (from, to) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            if !from.is_empty() && from != "auto" && from == src {
                return match to {
                    "ja" => Target::Ja,
                    "en" => Target::En,
                    _ => Target::Zh,
                };
            }
        }
        match src {
            "ja" | "ko" | "yue" => Target::Zh,
            "en" => Target::Zh,
            "zh" => match self.directions.iter().find_map(|d| d.strip_prefix("zh-")) {
                Some("en") => Target::En,
                _ => Target::Ja,
            },
            _ => self.target,
        }
    }

    fn target_token(&self, target: Target) -> Option<u32> {
        self.tokenizer.token_to_id(target.code())
    }

    fn translate(&self, text: &str, src: &str) -> Option<String> {
        let target = self.resolve_target(src);
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_CHARS {
            return None;
        }

        let encoding = self.tokenizer.encode(text, false).ok()?;
        let mut ids: Vec<i64> = encoding.get_ids().iter().map(|id| *id as i64).collect();
        if ids.is_empty() {
            return None;
        }
        // NLLB 要求编码器输入前置源语言标记，否则解码会退化重复
        let src_code = match src {
            "ja" => "jpn_Jpan",
            "zh" => "zho_Hans",
            "en" => "eng_Latn",
            "ko" => "kor_Hang",
            "yue" => "yue_Hant",
            _ => "jpn_Jpan",
        };
        if let Some(id) = self.tokenizer.token_to_id(src_code) {
            ids.insert(0, id as i64);
        }
        // NLLB 需要 src 语言标记在前
        let len = ids.len();

        let debug = std::env::var("NOWSUB_GPU_TR_DEBUG").is_ok();
        if debug {
            eprintln!("[gpu-tr] src_len={len} target={:?}", target);
        }
        let input_ids = Tensor::from_array((vec![1i64, len as i64], ids.clone())).ok()?;
        let attention = Tensor::from_array((vec![1i64, len as i64], vec![1i64; len])).ok()?;

        let hidden = {
            let mut session = self.encoder.lock().ok()?;
            let outputs = session
                .run(ort::inputs!["input_ids" => input_ids, "attention_mask" => attention])
                .ok()?;
            if debug {
                let names: Vec<String> = outputs.keys().map(|k| k.to_string()).collect();
                eprintln!("[gpu-tr] encoder outputs={names:?}");
            }
            match hidden_of(&outputs) {
                Some(value) => value,
                None => {
                    eprintln!("[gpu-tr] 取不到 encoder 隐状态");
                    return None;
                }
            }
        };

        let start = self.tokenizer.token_to_id("</s>").unwrap_or(2) as i64;
        let forced = match self.target_token(target) {
            Some(id) => id as i64,
            None => {
                eprintln!("[gpu-tr] 找不到目标语言 token: {}", target.code());
                return None;
            }
        };
        if debug {
            eprintln!("[gpu-tr] start={start} forced={forced}");
        }
        let mut sequence: Vec<i64> = vec![start, forced];
        let mut produced: Vec<i64> = Vec::new();

        for _ in 0..self.max_tokens {
            let seq_len = sequence.len();
            let dec_ids = Tensor::from_array((vec![1i64, seq_len as i64], sequence.clone())).ok()?;
            let enc_att = Tensor::from_array((vec![1i64, len as i64], vec![1i64; len])).ok()?;
            let enc_hidden = Tensor::from_array((
                vec![1i64, len as i64, hidden.1 as i64],
                hidden.0.clone(),
            ))
            .ok()?;

            let next = {
                let mut session = self.decoder.lock().ok()?;
                let outputs = session
                    .run(ort::inputs![
                        "input_ids" => dec_ids,
                        "encoder_attention_mask" => enc_att,
                        "encoder_hidden_states" => enc_hidden
                    ])
                    .ok()?;
                let (logits, dims) = logits_of(&outputs)?;
                if debug && produced.len() < 2 {
                    eprintln!("[gpu-tr] logits shape={dims:?} len={}", logits.len());
                }
                let vocab = *dims.last().unwrap_or(&0) as usize;
                if vocab == 0 || logits.len() < vocab {
                    eprintln!("[gpu-tr] logits 形状异常: {dims:?}");
                    return None;
                }
                let last = logits.len() - vocab;
                let slice = &logits[last..];
                argmax(slice)? as i64
            };

            if debug && produced.len() < 5 {
                eprintln!("[gpu-tr] step {} -> token {next}", produced.len());
            }
            if self.eos_ids.iter().any(|id| *id as i64 == next) {
                break;
            }
            sequence.push(next);
            produced.push(next);
        }

        if produced.is_empty() {
            eprintln!("[gpu-tr] 没有产出 token（立即遇到 EOS）");
            return None;
        }
        if self.max_tokens > 0 && produced.len() >= self.max_tokens {
            return None;
        }
        let ids: Vec<u32> = produced.iter().map(|id| *id as u32).collect();
        let out = self.tokenizer.decode(&ids, true).ok()?;
        let out = out.trim().to_owned();
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }
}

fn environment() -> &'static ort::environment::Environment {
    static ENV: OnceLock<ort::environment::Environment> = OnceLock::new();
    ENV.get_or_init(|| ort::init().build().expect("onnxruntime 环境初始化失败"))
}

fn build_session(path: &PathBuf) -> Option<Session> {
    if !path.is_file() {
        eprintln!("[gpu-tr] 缺少模型文件: {}", path.display());
        return None;
    }
    let cuda = {
        let mut builder = Session::builder(environment())
            .ok()
            .and_then(|builder| {
                builder
                    .with_execution_providers([ort::ep::CUDA::default().build()])
                    .ok()
            });
        builder.as_mut().and_then(|builder| builder.commit_from_file(path).ok())
    };
    if let Some(session) = cuda {
        eprintln!("[gpu-tr] CUDA provider 可用: {}", path.display());
        return Some(session);
    }
    eprintln!("[gpu-tr] CUDA 不可用，回退 CPU: {}", path.display());
    let mut builder = Session::builder(environment()).ok()?;
    builder.commit_from_file(path).ok()
}

fn logits_of(outputs: &ort::session::SessionOutputs<'_>) -> Option<(Vec<f32>, Vec<i64>)> {
    let value = outputs.get("logits")?;
    let (shape, data) = value.try_extract_tensor::<f32>().ok()?;
    let dims: Vec<i64> = shape.iter().copied().collect();
    Some((data.to_vec(), dims))
}

fn hidden_of(outputs: &ort::session::SessionOutputs<'_>) -> Option<(Vec<f32>, usize)> {
    let value = outputs
        .get("last_hidden_state")
        .or_else(|| outputs.get("encoder_outputs"))?;
    let (shape, data) = value.try_extract_tensor::<f32>().ok()?;
    let dims: Vec<i64> = shape.iter().copied().collect();
    let hidden = *dims.last()? as usize;
    Some((data.to_vec(), hidden))
}

fn argmax(values: &[f32]) -> Option<u32> {
    let mut best = 0usize;
    let mut best_value = f32::NEG_INFINITY;
    for (index, value) in values.iter().enumerate() {
        if *value > best_value {
            best_value = *value;
            best = index;
        }
    }
    Some(best as u32)
}

// ---- ABI ----

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(text) = config.text() else {
        return ptr::null_mut();
    };
    let Ok(cfg) = serde_json::from_str::<Config>(text) else {
        return ptr::null_mut();
    };
    match Engine::new(cfg) {
        Some(engine) => Box::into_raw(Box::new(engine)).cast(),
        None => ptr::null_mut(),
    }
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
    if let Some(translated) = engine.translate(&caption.text, src) {
        let result = Translation {
            text: &translated,
            lang: "GPU",
        };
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
