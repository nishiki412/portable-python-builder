use anyhow::{Context, Result};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Japanese,
}

pub struct I18n {
    messages: HashMap<String, String>,
}

impl I18n {
    pub fn load(lang: Language) -> Result<Self> {
        let raw = match lang {
            Language::English => include_str!("locales/en.json"),
            Language::Japanese => include_str!("locales/ja.json"),
        };
        let messages = serde_json::from_str(raw).context("locale JSON の読み込みに失敗")?;
        Ok(Self { messages })
    }

    pub fn tr(&self, key: &str) -> String {
        self.messages
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    pub fn format(&self, key: &str, values: &[(&str, String)]) -> String {
        let mut message = self.tr(key);
        for (name, value) in values {
            message = message.replace(&format!("{{{name}}}"), value);
        }
        message
    }
}
