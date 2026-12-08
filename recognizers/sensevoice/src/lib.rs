mod asr;
mod text;

use nowsub_module_api::{AsrApi, Bytes, Emit, Handle, ABI};
use serde::Deserialize;
use std::{mem::size_of, ptr, slice};

#[derive(Deserialize)]
struct Config {
    model: String,
    tokens: String,
    /// Whisper 系模型：给出 encoder/decoder 时走 Whisper，否则走 SenseVoice
    #[serde(default)]
    encoder: Option<String>,
    #[serde(default)]
    decoder: Option<String>,
    language: String,
    threads: i32,
    use_itn: bool,
    debug: bool,
}

struct Session {
    recognizer: asr::Recognizer,
    language: Option<String>,
}

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(config) = serde_json::from_slice::<Config>(config.as_slice()) else {
        return ptr::null_mut();
    };
    let Ok(recognizer) = asr::Recognizer::create(&config) else {
        return ptr::null_mut();
    };
    let language = (config.language != "auto").then_some(config.language);
    Box::into_raw(Box::new(Session {
        recognizer,
        language,
    }))
    .cast()
}

unsafe extern "C" fn close(handle: Handle) {
    drop(Box::from_raw(handle.cast::<Session>()));
}

unsafe extern "C" fn decode(
    handle: Handle,
    samples: *const f32,
    frames: usize,
    rate: u32,
    emit: Emit,
    context: Handle,
) -> i32 {
    if samples.is_null() || frames == 0 || frames > i32::MAX as usize {
        return 0;
    }
    let session = &*handle.cast::<Session>();
    let Some(caption) = session.recognizer.transcribe(
        rate as i32,
        slice::from_raw_parts(samples, frames),
        &session.language,
    ) else {
        return 0;
    };
    if text::is_hallucination(&caption.text) {
        return 0;
    }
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
