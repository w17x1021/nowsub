use serde_json::{Map, Value};
use std::{collections::HashMap, ffi::CString, ptr, sync::OnceLock};

const LANGUAGES: [&str; 5] = ["zh", "ja", "en", "yue", "ko"];

fn catalog() -> &'static HashMap<String, [CString; 5]> {
    static CATALOG: OnceLock<HashMap<String, [CString; 5]>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let strings: HashMap<String, [String; 5]> =
            serde_json::from_str(include_str!("locales.json")).expect("valid UI translations");
        strings
            .into_iter()
            .map(|(key, values)| (key, values.map(|value| CString::new(value).unwrap())))
            .collect()
    })
}

pub struct UiLocale {
    tag: String,
    language: usize,
}

impl UiLocale {
    pub fn resolve(preference: &str) -> Self {
        if preference == "auto" {
            return Self::from_tags(system_languages().iter().map(String::as_str));
        }
        Self::from_tags([preference])
    }

    fn from_tags<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        for tag in tags {
            let primary = tag.split('-').next().unwrap();
            if let Some(language) = LANGUAGES
                .iter()
                .position(|lang| lang.eq_ignore_ascii_case(primary))
            {
                return Self {
                    tag: tag.to_owned(),
                    language,
                };
            }
        }
        Self {
            tag: LANGUAGES[0].into(),
            language: 0,
        }
    }

    pub fn language(&self) -> &'static str {
        LANGUAGES[self.language]
    }

    fn translated<'a>(&self, versions: &'a [CString; 5]) -> &'a CString {
        let localized = &versions[self.language];
        if localized.as_bytes().is_empty() {
            &versions[0]
        } else {
            localized
        }
    }

    pub fn text(&self, key: &str) -> &'static CString {
        catalog()
            .get(key)
            .map(|versions| self.translated(versions))
            .unwrap_or_else(|| {
                debug_assert!(false, "unknown UI string {key}");
                static EMPTY: OnceLock<CString> = OnceLock::new();
                EMPTY.get_or_init(CString::default)
            })
    }

    pub fn messages(&self) -> Map<String, Value> {
        catalog()
            .iter()
            .map(|(key, versions)| {
                (
                    key.clone(),
                    Value::from(self.translated(versions).to_str().unwrap()),
                )
            })
            .collect()
    }

    pub fn skin_name<'a>(&self, skin: &'a Value) -> &'a str {
        if let Some(names) = skin["names"].as_object() {
            for tag in [self.tag.as_str(), self.language()] {
                if let Some(name) = names.iter().find_map(|(key, value)| {
                    key.eq_ignore_ascii_case(tag)
                        .then_some(value)
                        .and_then(Value::as_str)
                }) {
                    return name;
                }
            }
        }
        skin["name"].as_str().unwrap_or_default()
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetUserPreferredUILanguages(
        flags: u32,
        count: *mut u32,
        buffer: *mut u16,
        size: *mut u32,
    ) -> i32;
}

fn system_languages() -> Vec<String> {
    const MUI_LANGUAGE_NAME: u32 = 8;
    let (mut count, mut size) = (0, 0);
    unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, ptr::null_mut(), &mut size)
    };
    let mut buffer = vec![0; size as usize];
    if size == 0
        || unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                buffer.as_mut_ptr(),
                &mut size,
            )
        } == 0
    {
        return Vec::new();
    }
    buffer
        .split(|&unit| unit == 0)
        .take(count as usize)
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preferred_locale_and_skin_fallback() {
        let ui = UiLocale::from_tags(["fr-FR", "en-US", "ja-JP"]);
        assert_eq!(ui.language(), "en");
        assert_eq!(ui.text("settings").to_str().unwrap(), "Settings");
        assert_eq!(
            ui.skin_name(&json!({"name":"原名","names":{"EN-us":"US","en":"English"}})),
            "US"
        );
        assert_eq!(
            ui.skin_name(&json!({"name":"原名","names":{"en":"English"}})),
            "English"
        );
        assert_eq!(
            ui.skin_name(&json!({"name":"原名","names":{"ja":"日本語"}})),
            "原名"
        );

        let fallback = UiLocale::from_tags(["fr-FR"]);
        assert_eq!(fallback.language(), "zh");
        let values = ["中文", "", "English", "", ""].map(|text| CString::new(text).unwrap());
        let missing_ja = UiLocale::resolve("ja");
        assert_eq!(missing_ja.translated(&values).to_str().unwrap(), "中文");
    }
}
