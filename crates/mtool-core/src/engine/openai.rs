//! OpenAI 兼容 Chat Completions 引擎（硅基流动 / DeepSeek / 豆包 / Kimi / 智谱 / Groq / TokenHub / LM Studio 等）。
//!
//! Prompt Cache 优化（移植自 Python 版 OpenAICompatTranslator）：
//! - 固定前缀 system（`MTool-CachePrefix-v2` + TRANSLATE_SYSTEM + 缓存规则）+ 语言方向，任务内逐字节稳定；
//! - 固定指令（固定 leadin）单独成 user 消息，位于动态术语块之前；
//! - 同一任务设置固定缓存身份（TokenHub：`prompt_cache_key` + `X-Session-ID`）；
//! - 预热前通过 max_tokens=1 探针把「system + 固定指令」标定到 64 tokens 整数倍；
//! - 统计 usage 中的 prompt_cache_hit_tokens / miss_tokens / cached_tokens 等字段。

use super::{
    response_json, BatchOutput, BatchRequest, CacheStats, EngineConfig, SingleRequest, Translator,
};
use crate::error::{EngineError, EngineResult};
use crate::lang::lang_name;
use crate::prompt::{
    build_batch_messages_full, build_single_messages_full, cache_system_content,
    chat_completions_url, no_think_fields, BATCH_LEADIN, CACHE_ALIGN_MARK, CACHE_ALIGN_POOL,
    CACHE_BLOCK_TOKENS, SINGLE_LEADIN,
};
use futures::future::BoxFuture;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;

pub struct OpenAiTranslator {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
    cache_task_key: Mutex<Option<String>>,
    cache_session_id: Mutex<Option<String>>,
    align_pads: Mutex<HashMap<(String, String, String), String>>,
    cache_stats: Mutex<CacheStats>,
}

impl OpenAiTranslator {
    pub fn new(cfg: &EngineConfig) -> Self {
        Self {
            client: super::build_http_client(cfg.timeout_secs),
            base_url: cfg.base_url.clone(),
            api_key: cfg.api_key.clone(),
            model: cfg.model.clone(),
            cache_task_key: Mutex::new(None),
            cache_session_id: Mutex::new(None),
            align_pads: Mutex::new(HashMap::new()),
            cache_stats: Mutex::new(CacheStats::default()),
        }
    }

    fn is_deepseek(&self) -> bool {
        let base = self.base_url.to_lowercase();
        let model = self.model.to_lowercase();
        base.contains("deepseek.com") || model.contains("deepseek")
    }

    fn is_tokenhub(&self) -> bool {
        self.base_url
            .trim()
            .trim_end_matches('/')
            .to_lowercase()
            .contains("tokenhub.tencentmaas.com")
    }

    fn cache_headers(&self) -> Option<(String, String)> {
        if self.is_tokenhub() {
            if let Some(id) = self.cache_session_id.lock().clone() {
                if !id.trim().is_empty() {
                    return Some(("X-Session-ID".into(), id));
                }
            }
        }
        None
    }

    fn cache_body_fields(&self) -> serde_json::Map<String, Value> {
        let mut fields = serde_json::Map::new();
        if self.is_tokenhub() {
            if let Some(key) = self.cache_task_key.lock().clone() {
                if !key.trim().is_empty() {
                    fields.insert("prompt_cache_key".into(), json!(key));
                }
            }
        }
        fields
    }

    /// 用服务端返回的 usage 更新 Prompt Cache 统计。
    fn record_usage(&self, data: &Value) {
        let Some(u) = data.get("usage") else { return };
        if !u.is_object() {
            return;
        }
        let num = |v: Option<&Value>| -> u64 {
            v.and_then(|x| {
                x.as_u64()
                    .or_else(|| x.as_f64().map(|f| f as u64))
                    .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0)
        };
        let details = u
            .get("prompt_tokens_details")
            .or_else(|| u.get("prompt_token_details"))
            .cloned()
            .unwrap_or(Value::Null);
        // DeepSeek 原生字段
        let mut hit = num(u.get("prompt_cache_hit_tokens"));
        let mut miss = num(u.get("prompt_cache_miss_tokens"));
        // TokenHub 常见字段
        let cached = {
            let c = num(details.get("cached_tokens"));
            if c > 0 { c } else { num(u.get("cache_read_tokens")).max(num(u.get("cached_tokens"))) }
        };
        let cache_write = num(u.get("cache_write_tokens")).max(num(details.get("cache_write_tokens")));
        if hit == 0 && cached > 0 {
            hit = cached;
        }
        let mut prompt = num(u.get("prompt_tokens"));
        if prompt == 0 {
            prompt = hit + miss;
        }
        // 冷缓存（cached_tokens=0）的请求也必须计入 miss，否则命中率虚高
        if prompt > 0 && miss == 0 {
            miss = prompt.saturating_sub(hit);
        }
        let completion = num(u.get("completion_tokens")).max(num(u.get("output_tokens")));
        let mut stats = self.cache_stats.lock();
        stats.hit += hit;
        stats.miss += miss;
        stats.prompt += prompt;
        stats.completion += completion;
        stats.requests += 1;
        stats.cache_read += cached;
        stats.cache_write += cache_write;
    }

    fn system_content(&self, source: &str, target: &str) -> String {
        cache_system_content(source, target)
    }

    fn leadin(&self, kind: &str, source: &str, target: &str) -> String {
        let base = if kind == "batch" { BATCH_LEADIN } else { SINGLE_LEADIN };
        let pad = self
            .align_pads
            .lock()
            .get(&(kind.to_string(), source.to_string(), target.to_string()))
            .cloned()
            .unwrap_or_default();
        format!("{base}{pad}")
    }

    fn build_body(
        &self,
        messages: Vec<Value>,
        temperature: f64,
        max_tokens: u32,
    ) -> Value {
        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "temperature": temperature,
            "max_tokens": max_tokens,
        });
        if let Some(obj) = body.as_object_mut() {
            for (k, v) in no_think_fields(&self.model, &self.base_url) {
                obj.insert(k, v);
            }
            for (k, v) in self.cache_body_fields() {
                obj.insert(k, v);
            }
        }
        body
    }

    async fn post_chat(&self, body: &Value) -> EngineResult<Value> {
        let url = chat_completions_url(&self.base_url);
        let mut req = self.client.post(&url).json(body);
        if !self.api_key.trim().is_empty() {
            req = req.bearer_auth(self.api_key.trim());
        }
        if let Some((k, v)) = self.cache_headers() {
            req = req.header(&k, &v);
        }
        let resp = req.send().await.map_err(EngineError::classify_err)?;
        let data = response_json(resp).await?;
        if let Some(err) = data.get("error") {
            if !err.is_null() {
                let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("未知错误");
                return Err(EngineError::from_message(msg));
            }
        }
        Ok(data)
    }

    fn extract_content(data: &Value) -> EngineResult<String> {
        let content = data
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|s| s.as_str())
            .ok_or_else(|| {
                EngineError::api(format!(
                    "API 返回异常: {}",
                    data.to_string().chars().take(200).collect::<String>()
                ))
            })?;
        Ok(content.trim().to_string())
    }

    async fn chat_with(&self, messages: Vec<Value>, temperature: f64, max_tokens: u32) -> EngineResult<String> {
        let body = self.build_body(messages, temperature, max_tokens);
        let data = self.post_chat(&body).await?;
        let content = Self::extract_content(&data)?;
        self.record_usage(&data);
        Ok(content)
    }

    pub async fn chat(&self, messages: Vec<Value>) -> EngineResult<String> {
        self.chat_with(messages, 0.1, 4096).await
    }

    /// 发一次 max_tokens=1 的探针，取服务端自己算的 prompt_tokens；不计入缓存统计。
    async fn probe_prompt_tokens(&self, messages: Vec<Value>) -> EngineResult<u64> {
        let body = self.build_body(messages, 0.0, 1);
        let data = self.post_chat(&body).await?;
        Ok(data
            .get("usage")
            .and_then(|u| u.get("prompt_tokens"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0))
    }

    /// 用 API 返回的 prompt_tokens 现场标定填充长度，让公共前缀落在 64 的整数倍上。
    async fn calibrate_alignment(&self, source: &str, target: &str) -> Result<bool, String> {
        let probe_user = |content: &str| {
            vec![json!({"role": "user", "content": content})]
        };
        let base_tokens = self
            .probe_prompt_tokens(probe_user("一"))
            .await
            .map_err(|e| e.message)?;
        let tail = base_tokens as i64 - 3;
        if !(0..=8).contains(&tail) {
            return Err(format!("chat template 尾部长度异常({tail})"));
        }
        let system_content = self.system_content(source, target);

        async fn head_len(
            tr: &OpenAiTranslator,
            system_content: &str,
            leadin: &str,
            tail: i64,
        ) -> Result<i64, String> {
            let msgs = vec![
                json!({"role": "system", "content": system_content}),
                json!({"role": "user", "content": leadin}),
            ];
            let n = tr.probe_prompt_tokens(msgs).await.map_err(|e| e.message)? as i64 - tail;
            if n <= 0 {
                return Err("探针未返回 prompt_tokens".into());
            }
            Ok(n)
        }

        let mut aligned = 0;
        for kind in ["batch", "single"] {
            let base = if kind == "batch" { BATCH_LEADIN } else { SINGLE_LEADIN };
            let bare = head_len(self, &system_content, base, tail).await?;
            let mark_cost =
                head_len(self, &system_content, &format!("{base}{CACHE_ALIGN_MARK}"), tail).await? - bare;
            let block = CACHE_BLOCK_TOKENS as i64;
            let mut need = (block - bare % block) % block;
            while need != 0 && need < mark_cost {
                need += block;
            }
            let mut pad = String::new();
            let mut ok = need == 0;
            let pool: Vec<char> = CACHE_ALIGN_POOL.chars().collect();
            for _ in 0..3 {
                if ok {
                    break;
                }
                let extra = (need - mark_cost).max(0) as usize;
                let mut cand = CACHE_ALIGN_MARK.to_string();
                for i in 0..extra {
                    cand.push(pool[(i * 13) % pool.len()]);
                }
                let got = head_len(self, &system_content, &format!("{base}{cand}"), tail).await?;
                if got % block == 0 {
                    pad = cand;
                    ok = true;
                    break;
                }
                need += (block - got % block) % block;
            }
            self.align_pads
                .lock()
                .insert((kind.to_string(), source.to_string(), target.to_string()), pad);
            if ok {
                aligned += 1;
            }
        }
        Ok(aligned == 2)
    }
}

impl Translator for OpenAiTranslator {
    fn name(&self) -> &'static str {
        "OpenAI兼容"
    }

    fn supports_batch(&self) -> bool {
        true
    }

    fn translate<'a>(&'a self, req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async move {
            let system = self.system_content(req.source, req.target);
            let leadin = self.leadin("single", req.source, req.target);
            // 依赖前缀缓存的服务（DeepSeek / TokenHub）不注入滚动上下文，避免前缀分叉
            let include_context = !(self.is_deepseek() || self.is_tokenhub());
            let messages = build_single_messages_full(
                req.text,
                req.source,
                req.target,
                req.glossary,
                req.context,
                &system,
                &leadin,
                include_context,
            );
            self.chat(messages).await
        })
    }

    fn translate_batch<'a>(&'a self, req: BatchRequest<'a>) -> BoxFuture<'a, EngineResult<BatchOutput>> {
        Box::pin(async move {
            let system = self.system_content(req.source, req.target);
            let leadin = self.leadin("batch", req.source, req.target);
            let messages = build_batch_messages_full(
                req.texts,
                req.source,
                req.target,
                req.glossary,
                &system,
                &leadin,
            );
            let raw = self.chat(messages).await?;
            Ok(BatchOutput::Raw(raw))
        })
    }

    fn complete<'a>(&'a self, messages: Vec<Value>) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async move { self.chat_with(messages, 0.3, 2048).await })
    }

    fn set_cache_identity(&self, task_key: &str) {
        let key = task_key.trim().to_string();
        if key.is_empty() {
            return;
        }
        *self.cache_task_key.lock() = Some(key.clone());
        *self.cache_session_id.lock() = Some(key);
    }

    fn cache_stats(&self) -> CacheStats {
        self.cache_stats.lock().clone()
    }

    fn warmup_cache<'a>(&'a self, source: &'a str, target: &'a str) -> BoxFuture<'a, (bool, String)> {
        Box::pin(async move {
            if !(self.is_deepseek() || self.is_tokenhub()) {
                return (false, "当前引擎不支持Prompt Cache预热，已跳过".to_string());
            }
            let system = self.system_content(source, target);
            let align_note = match self.calibrate_alignment(source, target).await {
                Ok(true) => "，公共前缀已按 64 tokens 对齐".to_string(),
                Ok(false) => "，前缀对齐只标定成功一半，其余按原样发送".to_string(),
                Err(e) => {
                    self.align_pads.lock().clear();
                    format!("，前缀 64 对齐标定失败已跳过（{}）", e.chars().take(60).collect::<String>())
                }
            };
            let mut used: u64 = 0;
            for kind in ["batch", "single"] {
                let leadin = self.leadin(kind, source, target);
                let messages = vec![
                    json!({"role": "system", "content": system}),
                    json!({"role": "user", "content": leadin}),
                    json!({"role": "user", "content": "请仅输出：OK"}),
                ];
                let body = self.build_body(messages, 0.0, 1);
                match self.post_chat(&body).await {
                    Ok(data) => {
                        let n = data
                            .get("usage")
                            .and_then(|u| u.get("prompt_tokens"))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        used = used.max(n);
                    }
                    Err(e) => return (false, format!("预热失败：{}", e.message.chars().take(160).collect::<String>())),
                }
            }
            (
                true,
                format!("预热请求完成（约{used} prompt tokens）{align_note}，正式翻译将复用固定前缀"),
            )
        })
    }
}

/// 供 UI 测试预热使用：描述某引擎配置对应的语言方向 system 长度。
pub fn cache_system_preview(source: &str, target: &str) -> String {
    let _ = (lang_name(source), lang_name(target));
    cache_system_content(source, target)
}