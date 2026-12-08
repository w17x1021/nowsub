//! silero VAD 封装（sherpa-onnx 内置）。对应原 vad.py。
//! 这里用 VoiceActivityDetector：accept_waveform(512) 喂帧，detected() 判当前是否在说话，
//! front()/pop() 取已完结的语音段（用于 final 切句）。
use crate::cli::Args;
use crate::segmentation::Segmentation;
use sherpa_onnx::{VadModelConfig, VoiceActivityDetector};

#[derive(Clone, Copy, PartialEq)]
pub struct Timing {
    pub silence_ms: u64,
    pub min_speech_ms: u64,
    pub max_speech_ms: u64,
    pub threshold: f32,
}

impl From<Segmentation> for Timing {
    fn from(options: Segmentation) -> Self {
        Self {
            silence_ms: options.silence_ms,
            min_speech_ms: options.min_speech_ms,
            max_speech_ms: options.max_speech_seconds * 1000,
            threshold: options.vad_threshold as f32,
        }
    }
}

pub fn create(args: &Args, timing: Timing) -> anyhow::Result<VoiceActivityDetector> {
    let mut config = VadModelConfig::default();
    config.silero_vad.model = Some(args.vad_model.clone());
    config.silero_vad.threshold = timing.threshold;
    config.silero_vad.min_silence_duration = timing.silence_ms as f32 / 1000.0;
    config.silero_vad.min_speech_duration = timing.min_speech_ms as f32 / 1000.0;
    config.silero_vad.max_speech_duration = timing.max_speech_ms as f32 / 1000.0;
    config.silero_vad.window_size = 512;
    config.sample_rate = 16000;
    // VAD 很小，固定走 CPU（即使 ASR 用 GPU）
    config.provider = Some("cpu".to_string());
    config.num_threads = 1;
    config.debug = args.debug;

    // buffer_size_in_seconds = 20s，足够缓冲一句
    let buffer_seconds = (timing.max_speech_ms as f32 / 1000.0 + 5.0).max(20.0);
    VoiceActivityDetector::create(&config, buffer_seconds)
        .ok_or_else(|| anyhow::anyhow!("创建 VAD 失败（检查 silero_vad.onnx 路径）"))
}
