//! Ollama 本地模型（通过 Ollama 的 OpenAI 兼容端点 `/v1/chat/completions`）。

use super::{EngineConfig, Translator};
use crate::engine::openai::OpenAiTranslator;
use crate::error::EngineResult;
use futures::future::BoxFuture;

pub struct OllamaTranslator {
    inner: OpenAiTranslator,
    root_url: String,
    model: String,
    client: reqwest::Client,
}

impl OllamaTranslator {
    pub fn new(cfg: &EngineConfig) -> Self {
        let mut inner_cfg = cfg.clone();
        let base = if cfg.base_url.trim().is_empty() {
            "http://localhost:11434".to_string()
        } else {
            cfg.base_url.trim().trim_end_matches('/').to_string()
        };
        let root_url = base.trim_end_matches("/v1").to_string();
        inner_cfg.base_url = if base.ends_with("/v1") { base } else { format!("{base}/v1") };
        if inner_cfg.api_key.trim().is_empty() {
            inner_cfg.api_key = "ollama".to_string();
        }
        if inner_cfg.model.trim().is_empty() {
            inner_cfg.model = "qwen2.5:7b".to_string();
        }
        let client = super::build_http_client(cfg.timeout_secs);
        Self {
            inner: OpenAiTranslator::new(&inner_cfg),
            root_url,
            model: inner_cfg.model.clone(),
            client,
        }
    }
}

impl Translator for OllamaTranslator {
    fn name(&self) -> &'static str {
        "Ollama本地模型"
    }

    fn supports_batch(&self) -> bool {
        true
    }

    fn translate<'a>(
        &'a self,
        req: super::SingleRequest<'a>,
    ) -> BoxFuture<'a, EngineResult<String>> {
        self.inner.translate(req)
    }

    fn translate_batch<'a>(
        &'a self,
        req: super::BatchRequest<'a>,
    ) -> BoxFuture<'a, EngineResult<super::BatchOutput>> {
        self.inner.translate_batch(req)
    }

    fn complete<'a>(
        &'a self,
        messages: Vec<serde_json::Value>,
    ) -> BoxFuture<'a, EngineResult<String>> {
        self.inner.complete(messages)
    }

    fn set_cache_identity(&self, task_key: &str) {
        self.inner.set_cache_identity(task_key);
    }

    fn cache_stats(&self) -> super::CacheStats {
        self.inner.cache_stats()
    }

    /// 预热模型：发一个极简请求把模型加载到内存，避免第一条翻译因加载超时。
    fn warmup<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let url = format!("{}/api/chat", self.root_url.trim_end_matches('/'));
            let body = serde_json::json!({
                "model": self.model,
                "messages": [{"role": "user", "content": "ok"}],
                "stream": false,
                "keep_alive": "5m",
                "options": {"num_predict": 1, "temperature": 0.1},
            });
            let resp = self
                .client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Ollama 预热请求失败: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Ollama 预热返回 HTTP {}", resp.status().as_u16()));
            }
            Ok(())
        })
    }
}