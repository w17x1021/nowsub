//! SenseVoice 输出后处理：归一化 lang/emotion/event，剥残留 tag，按语种繁→简，幻听过滤。
//! 对应原 asr.py 的 _strip_tags / _to_simplified / _is_hallucination。
//! 注意 sherpa 已把 meta token 从 text/tokens 里剥掉，lang/emotion/event 由 C-API JSON 单独给。
use regex::Regex;
use std::sync::OnceLock;

/// 一次识别经过后处理的结果
#[derive(Debug, Clone, serde::Serialize, Default)]
pub struct Processed {
    pub text: String,
    pub lang: Option<String>,
    pub emotion: Option<String>,
    pub event: Option<String>,
    pub ends_sentence: bool,
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().chars().last().is_some_and(|c| {
        matches!(
            c,
            '。' | '！' | '？' | '.' | '!' | '?' | '，' | ',' | '、' | '；' | ';' | '：' | ':'
        )
    })
}

fn meta_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<\|([^|]+)\|>").unwrap())
}

fn trailing_period_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[。．.\s]+$").unwrap())
}

fn han_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\u{3400}-\u{4dbf}\u{4e00}-\u{9fff}]").unwrap())
}

fn hallucination_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(ご(視聴|清聴)ありがとうございました|チャンネル登録|以上で(終|终)わります|(多谢|多謝|谢谢|謝謝)(观看|觀看|收看|聆听|聆聽|收聽)|字幕(提供|制作|组|組|君|由|来源|來源|来自|來自)|李宗盛|thanks? for (watching|listening|subscribing)|please (subscribe|like|share))",
        )
        .unwrap()
    })
}

/// 含假名（平/片）→ 日语
fn has_kana(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c,
            '\u{3041}'..='\u{3096}'
                | '\u{30a1}'..='\u{30fa}'
                | '\u{ff66}'..='\u{ff6f}'
                | '\u{ff71}'..='\u{ff9d}'
        )
    })
}

/// 含谚文 → 韩语
fn has_hangul(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{ac00}'..='\u{d7a3}').contains(&c)
            || ('\u{1100}'..='\u{11ff}').contains(&c)
            || ('\u{3130}'..='\u{318f}').contains(&c)
    })
}

/// 归一化一个 tag 值（可能是 "<|zh|>" / "zh" / ""）。drop_set 里的（小写比较）当作 None。
fn norm_tag(raw: &str, drop_lower: &[&str]) -> Option<String> {
    let inner = raw
        .trim()
        .trim_start_matches("<|")
        .trim_end_matches("|>")
        .trim();
    if inner.is_empty() {
        return None;
    }
    let low = inner.to_ascii_lowercase();
    if drop_lower.contains(&low.as_str()) {
        None
    } else {
        Some(low)
    }
}

/// 是否该做繁→简：日/韩，或含假名/谚文，一律不转，避免误伤。
fn should_simplify(text: &str, lang: Option<&str>) -> bool {
    if matches!(lang, Some("ja" | "ko")) {
        return false;
    }
    if has_kana(text) || has_hangul(text) {
        return false;
    }
    true
}

fn to_simplified(text: &str) -> String {
    if !han_re().is_match(text) {
        return text.to_string();
    }
    zhconv::zhconv(text, zhconv::Variant::ZhCN)
}

/// 是否命中幻听黑名单
pub fn is_hallucination(text: &str) -> bool {
    hallucination_re().is_match(text)
}

/// 综合处理识别文本、固定识别语种和 C-API 提供的原始标签（如 "<|zh|>"）。
pub fn process(
    raw_text: &str,
    lang_raw: &str,
    forced_lang: Option<&str>,
    emotion_raw: &str,
    event_raw: &str,
) -> Processed {
    let detected = norm_tag(lang_raw, &["auto", "nospeech"]);
    let mut lang = detected.as_deref().or(forced_lang);
    let emotion = norm_tag(emotion_raw, &["neutral", "emo_unknown"]);
    let event = norm_tag(event_raw, &["speech", "event_unknown"]);

    // 剥可能残留的 <|..|> → trim → 去句末标点
    let clean = meta_tag_re().replace_all(raw_text, "");
    let clean = clean.trim();
    let sentence_ended = ends_sentence(clean);
    let clean = trailing_period_re().replace(clean, "").into_owned();

    // 中、粤语识别也能输出日文。译向根据实际字幕语种选择。
    if matches!(lang, None | Some("zh" | "yue")) && has_kana(&clean) {
        lang = Some("ja");
    }

    // 按语种决定是否繁→简
    let text = if should_simplify(&clean, lang) {
        to_simplified(&clean)
    } else {
        clean
    };

    Processed {
        text,
        lang: lang.map(str::to_owned),
        emotion,
        event,
        ends_sentence: sentence_ended,
    }
}

#[cfg(test)]
mod tests {
    use super::process;

    #[test]
    fn japanese_captions_keep_their_language_in_chinese_recognition() {
        for (detected, forced) in [("", None), ("<|zh|>", None), ("<|zh|>", Some("zh"))] {
            let caption = process("夜、少年語り。", detected, forced, "", "");
            assert_eq!(caption.lang.as_deref(), Some("ja"));
            assert_eq!(caption.text, "夜、少年語り");
        }
        let caption = process("少年夜話", "<|ja|>", Some("zh"), "", "");
        assert_eq!(caption.lang.as_deref(), Some("ja"));
        assert_eq!(caption.text, "少年夜話");
        let caption = process("少年・夜話。", "<|auto|>", Some("zh"), "", "");
        assert_eq!(caption.lang.as_deref(), Some("zh"));
        assert_eq!(caption.text, "少年・夜话");
    }

    #[test]
    fn detected_language_takes_priority_over_the_selected_profile() {
        let caption = process("Good evening", "<|en|>", Some("zh"), "", "");
        assert_eq!(caption.lang.as_deref(), Some("en"));
    }
}
