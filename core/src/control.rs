use crate::input_control;
use nowsub_state::log;
use serde_json::{json, Value};
use std::sync::mpsc::SyncSender;

pub const QUEUE_CAP: usize = 8;
pub const TRANSLATION_DIRECTIONS: [&str; 5] = ["yue-zh", "zh-ja", "ja-zh", "zh-en", "en-zh"];

pub enum Command {
    Input(input_control::Request),
    Translation(TranslationRequest),
}

pub struct TranslationRequest {
    pub enabled: Option<bool>,
    pub direction: Option<String>,
    pub reply: SyncSender<Value>,
}

impl TranslationRequest {
    pub fn apply<T>(
        self,
        stage: &mut Option<T>,
        current_direction: &mut String,
        load: impl FnOnce(&str, &str) -> anyhow::Result<T>,
    ) {
        let target = self
            .direction
            .as_deref()
            .unwrap_or(current_direction.as_str());
        let result = match self.enabled {
            Some(false) => {
                *stage = None;
                Ok(())
            }
            Some(true) if stage.is_none() || target != current_direction.as_str() => {
                let language = if target.contains(',') {
                    "auto"
                } else {
                    target
                        .split_once('-')
                        .map_or(target, |(_, destination)| destination)
                };
                load(language, target).map(|next| {
                    *stage = Some(next);
                    if let Some(target) = self.direction {
                        *current_direction = target;
                    }
                })
            }
            _ => Ok(()),
        };
        let mut response = json!({"type":"translation","enabled":stage.is_some()});
        if stage.is_some() && current_direction.contains('-') {
            if current_direction.contains(',') {
                response["directions"] = json!(current_direction.split(',').collect::<Vec<_>>());
            } else {
                response["direction"] = json!(current_direction);
            }
        }
        if let Err(error) = result {
            log::warn("translation", "selection_failed");
            response["error"] = json!(error.to_string());
        } else if let Some(requested) = self.enabled {
            log::info("translation", format_args!("selection_applied enabled={requested}"));
        }
        let _ = self.reply.try_send(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn unavailable_translator_remains_off_and_enable_is_idempotent() {
        let mut stage = None;
        let mut target = "auto".to_owned();
        let mut request = |enabled, next_target: Option<&str>, failure| {
            let (reply, response) = mpsc::sync_channel(1);
            TranslationRequest {
                enabled,
                direction: next_target.map(str::to_owned),
                reply,
            }
            .apply(&mut stage, &mut target, |language, _| {
                if failure {
                    anyhow::bail!("模型未就绪");
                }
                Ok(language.to_owned())
            });
            response.recv().unwrap()
        };
        assert_eq!(
            request(Some(true), None, true),
            json!({"type":"translation","enabled":false,"error":"模型未就绪"})
        );
        assert_eq!(request(Some(true), None, false)["enabled"], true);
        assert_eq!(request(Some(true), None, true)["enabled"], true);
        assert_eq!(
            request(Some(true), Some("zh-ja"), false)["direction"],
            "zh-ja"
        );
        assert_eq!(
            request(Some(true), Some("ja-zh"), true)["direction"],
            "zh-ja"
        );
        assert_eq!(request(None, None, true)["direction"], "zh-ja");
        assert_eq!(
            request(Some(true), Some("zh-ja,ja-zh"), false)["directions"],
            json!(["zh-ja", "ja-zh"])
        );
        assert_eq!(request(Some(false), None, true)["enabled"], false);
    }
}
