//! Google Gemini 引擎。

use super::{response_json, EngineConfig, SingleRequest, Translator};
use crate::error::{EngineError, EngineResult};
use crate::prompt::{normalize_base, system_content};
use futures::future::BoxFuture;
use serde_json::json;

pub struct GeminiTranslator {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
}

impl GeminiTranslator {
    pub fn new(cfg: &EngineConfig) -> Self {
        Self {
            client: super::build_http_client(cfg.timeout_secs),
            base_url: normalize_base(&cfg.base_url),
            api_key: cfg.api_key.clone(),
            model: if cfg.model.trim().is_empty() { "gemini-1.5-flash".into() } else { cfg.model.clone() },
        }
    }
}

impl Translator for GeminiTranslator {
    fn name(&self) -> &'static str {
        "Google Gemini"
    }

    fn translate<'a>(&'a self, req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async move {
            let url = format!(
                "{}/models/{}:generateContent?key={}",
                self.base_url.trim_end_matches('/'),
                self.model,
                self.api_key
            );
            let body = json!({
                "systemInstruction": {"parts": [{"text": system_content(req.source, req.target)}]},
                "contents": [{"role": "user", "parts": [{"text": req.text}]}],
                "generationConfig": {"temperature": 0.1, "maxOutputTokens": 4096}
            });
            let resp = self
                .client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(EngineError::classify_err)?;
            let data = response_json(resp).await?;
            if let Some(err) = data.get("error") {
                let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("Gemini 错误");
                return Err(EngineError::from_message(msg));
            }
            let text: String = data
                .get("candidates")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(|p| p.as_array())
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default();
            if text.trim().is_empty() {
                return Err(EngineError::api(format!(
                    "Gemini 返回空结果: {}",
                    data.to_string().chars().take(200).collect::<String>()
                )));
            }
            Ok(text.trim().to_string())
        })
    }
}
