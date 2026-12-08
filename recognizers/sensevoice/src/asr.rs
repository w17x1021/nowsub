use crate::text::{self, Processed};
use crate::Config;
use sherpa_onnx_sys as sys;
use std::ffi::{CStr, CString};

pub struct Recognizer {
    ptr: *const sys::OfflineRecognizer,
}

impl Recognizer {
    pub fn create(args: &Config) -> anyhow::Result<Self> {
        Self::try_create(args).ok_or_else(|| anyhow::anyhow!("SenseVoice 初始化失败"))
    }

    fn try_create(args: &Config) -> Option<Self> {
        // 这些 CString 只需在创建期间存活（C-API 创建时会拷贝字符串）
        let model = CString::new(args.model.as_str()).ok()?;
        let tokens = CString::new(args.tokens.as_str()).ok()?;
        // Whisper 不接受 "auto"，留空表示自动检测；其它无效值同样回退为空
        let whisper_language = {
            let value = args.language.trim();
            let valid = matches!(
                value,
                "en" | "zh" | "ja" | "ko" | "yue" | "ru" | "fr" | "de" | "es" | "it"
                    | "pt" | "vi" | "th" | "id" | "ar" | "tr" | "nl" | "pl" | "uk" | "hi"
            );
            if value.is_empty() || !valid { String::new() } else { value.to_owned() }
        };
        let whisper_language_c = CString::new(whisper_language.as_str()).ok()?;
        let language = CString::new(args.language.as_str()).ok()?;

        // provider 可通过环境变量指定：cuda / cpu。
        // 默认先尝试 cuda（装了 GPU 引擎时生效），失败自动回退 cpu。
        let requested = std::env::var("NOWSUB_ASR_PROVIDER").unwrap_or_else(|_| "cuda".into());
        let mut order = vec![requested.as_str()];
        if requested != "cpu" {
            order.push("cpu");
        }

        // Whisper 系：encoder + decoder 都给出时使用 Whisper 配置
        let whisper = match (&args.encoder, &args.decoder) {
            (Some(encoder), Some(decoder)) => Some((
                CString::new(encoder.as_str()).ok()?,
                CString::new(decoder.as_str()).ok()?,
            )),
            _ => None,
        };
        let task = CString::new("transcribe").ok()?;

        for provider in order {
            let provider_c = match CString::new(provider) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let mut config: sys::OfflineRecognizerConfig = unsafe { std::mem::zeroed() };
            config.feat_config.sample_rate = 16000;
            config.feat_config.feature_dim = 80;
            match &whisper {
                Some((encoder, decoder)) => {
                    config.model_config.whisper.encoder = encoder.as_ptr();
                    config.model_config.whisper.decoder = decoder.as_ptr();
                    config.model_config.whisper.language = whisper_language_c.as_ptr();
                    config.model_config.whisper.task = task.as_ptr();
                    config.model_config.whisper.tail_paddings = -1;
                }
                None => {
                    config.model_config.sense_voice.model = model.as_ptr();
                    config.model_config.sense_voice.language = language.as_ptr();
                    config.model_config.sense_voice.use_itn = args.use_itn as i32;
                }
            }
            config.model_config.tokens = tokens.as_ptr();
            config.model_config.num_threads = args.threads;
            config.model_config.provider = provider_c.as_ptr();
            config.model_config.debug = args.debug as i32;
            config.max_active_paths = 4;

            let kind = if whisper.is_some() { "whisper" } else { "sensevoice" };
            eprintln!(
                "[asr] loading {kind} ({}) provider={provider} ...",
                args.model
            );
            let ptr = unsafe { sys::SherpaOnnxCreateOfflineRecognizer(&config) };
            if !ptr.is_null() {
                eprintln!("[asr] {kind} ready (provider={provider})");
                return Some(Recognizer { ptr });
            }
            eprintln!("[asr] provider={provider} 初始化失败，尝试下一个");
        }
        None
    }

    /// 对一段单声道 f32 跑识别，返回后处理结果。空文本返回 None。
    /// forced_lang：识别结果缺少语言标签时使用的单语模式。
    pub fn transcribe(
        &self,
        sample_rate: i32,
        samples: &[f32],
        forced_lang: &Option<String>,
    ) -> Option<Processed> {
        let json = unsafe {
            let stream = sys::SherpaOnnxCreateOfflineStream(self.ptr);
            sys::SherpaOnnxAcceptWaveformOffline(
                stream,
                sample_rate,
                samples.as_ptr(),
                samples.len() as i32,
            );
            sys::SherpaOnnxDecodeOfflineStream(self.ptr, stream);
            let json_ptr = sys::SherpaOnnxGetOfflineStreamResultAsJson(stream);
            let json = if json_ptr.is_null() {
                None
            } else {
                let s = CStr::from_ptr(json_ptr).to_string_lossy().into_owned();
                sys::SherpaOnnxDestroyOfflineStreamResultJson(json_ptr);
                Some(s)
            };
            sys::SherpaOnnxDestroyOfflineStream(stream);
            json
        }?;

        if std::env::var("SV_DUMP").is_ok() {
            eprintln!("[dump] json={json}");
        }

        let v: serde_json::Value = serde_json::from_str(&json).ok()?;
        let raw_text = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
        let lang = v.get("lang").and_then(|x| x.as_str()).unwrap_or("");
        let emotion = v.get("emotion").and_then(|x| x.as_str()).unwrap_or("");
        let event = v.get("event").and_then(|x| x.as_str()).unwrap_or("");

        let p = text::process(raw_text, lang, forced_lang.as_deref(), emotion, event);
        if p.text.is_empty() {
            return None;
        }
        Some(p)
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { sys::SherpaOnnxDestroyOfflineRecognizer(self.ptr) }
    }
}
