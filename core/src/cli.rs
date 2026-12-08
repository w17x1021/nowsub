use clap::Parser;
use crate::segmentation::Segmentation;

pub const DEFAULT_DEVICE: &str = "";
pub const LIVE_LANGUAGES: [&str; 6] = ["auto", "zh", "ja", "yue", "en", "ko"];

#[derive(Parser, Debug, Clone)]
#[command(name = "NowSub --service", about = "NowSub 本机实时字幕服务")]
pub struct Args {
    /// 本机监听起始端口，占用时依次尝试更高的端口。0 由系统分配。
    #[arg(long, default_value_t = 45261)]
    pub port: u16,

    /// 预载六种识别模式，允许本机原生字幕客户端在识别期间切换语言。
    #[arg(long)]
    pub live_language: bool,

    /// 模块根目录。默认为可执行文件所在目录。
    #[arg(long)]
    pub runtime: Option<std::path::PathBuf>,

    /// 输入模块名，省略时由音频输入方式决定。
    #[arg(long)]
    pub input: Option<String>,

    /// 传给输入模块的 UTF-8 配置。
    #[arg(long, requires = "input")]
    pub input_config: Option<String>,

    /// 识别模块名，对应 .asr.nowsub 文件。
    #[arg(long, default_value = "sensevoice")]
    pub recognizer: String,

    /// 可选翻译模块名，对应 .tr.nowsub 文件。
    #[arg(long, requires = "target_language")]
    pub translator: Option<String>,

    /// 翻译目标，例如 en。
    #[arg(long, requires = "translator")]
    pub target_language: Option<String>,

    /// 字幕频道标签。
    #[arg(long, default_value = "speech")]
    pub channel: String,

    /// 输入设备名子串匹配；找不到则回退默认输入设备
    #[arg(long, default_value = DEFAULT_DEVICE, conflicts_with = "pcm_shared")]
    pub device: String,

    /// 强制从指定 PCM 共享内存读取；启用后绝不枚举或打开音频设备
    #[arg(long, conflicts_with = "device")]
    pub pcm_shared: Option<String>,

    /// 列出所有输入设备后退出
    #[arg(long, default_value_t = false)]
    pub list_devices: bool,

    /// 离线自检：对一个 wav 跑一次识别后退出（不需要麦克风，验证模型用）
    #[arg(long)]
    pub test_wav: Option<String>,

    /// SenseVoice ONNX 模型路径（model.int8.onnx）
    #[arg(long, default_value = "")]
    pub model: String,

    /// tokens.txt 路径
    #[arg(long, default_value = "")]
    pub tokens: String,

    /// Whisper 系模型的 encoder 路径（给出后走 Whisper，否则走 SenseVoice）
    #[arg(long, default_value = "")]
    pub encoder: String,

    /// Whisper 系模型的 decoder 路径
    #[arg(long, default_value = "")]
    pub decoder: String,

    /// silero VAD onnx 路径
    #[arg(long, default_value = "")]
    pub vad_model: String,

    /// onnxruntime 线程数
    #[arg(long, default_value_t = 4)]
    pub num_threads: i32,

    /// 语种：auto=自动判；mixed 等价 auto；其余单语固定
    #[arg(long, default_value = "auto",
          value_parser = ["auto", "zh", "en", "ja", "ko", "yue", "mixed"])]
    pub lang: String,

    /// 反向文本归一化（'one two three'→'123'）。要纯拼写加 --use-itn false
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    pub use_itn: bool,

    /// 说话期间临时字幕重算间隔（ms）。0 关闭临时字幕
    #[arg(long, default_value_t = Segmentation::default().interim_ms)]
    pub interim_every_ms: u64,

    /// 静音多少 ms 判一句结束 → 发 final
    #[arg(long, default_value_t = Segmentation::default().silence_ms)]
    pub silence_ms: u64,

    /// 累计说话少于此数视作噪音，丢弃
    #[arg(long, default_value_t = Segmentation::default().min_speech_ms)]
    pub min_speech_ms: u64,

    /// 单句最长（ms），超过强制切句（防 SenseVoice 一次吞太长）
    #[arg(long, default_value_t = Segmentation::default().max_speech_seconds * 1000)]
    pub max_speech_ms: u64,

    /// 临时字幕超过此字数时尝试按标点提前断句。0 关闭此规则。
    #[arg(long, default_value_t = Segmentation::default().text_chars)]
    pub max_text_chars: usize,

    /// VAD 阈值
    #[arg(long, default_value_t = Segmentation::default().vad_threshold as f32)]
    pub vad_threshold: f32,

    /// RMS 能量门限；低于此整段不送识别。0 = 禁用
    #[arg(long, default_value_t = Segmentation::default().min_rms as f32)]
    pub min_rms: f32,

    /// 打开 sherpa-onnx 调试日志
    #[arg(long, default_value_t = false)]
    pub debug: bool,
}

impl Args {
    /// SenseVoice 的 language 取值：mixed→auto，其余原样
    pub fn sv_language(&self) -> String {
        if self.lang == "mixed" {
            "auto".to_string()
        } else {
            self.lang.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_device_and_shared_pcm_are_exclusive() {
        assert!(
            Args::try_parse_from(["utae-sv", "--pcm-shared", "Local\\AudioCorePCM_MIC"]).is_ok()
        );
        assert!(Args::try_parse_from([
            "utae-sv",
            "--device",
            "USB Mic",
            "--pcm-shared",
            "Local\\AudioCorePCM_MIC"
        ])
        .is_err());
    }
}
