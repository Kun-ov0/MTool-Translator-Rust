//! 翻译引擎抽象、引擎注册表与预设。

pub mod gemini;
pub mod ollama;
pub mod openai;
pub mod traditional;

use crate::error::EngineResult;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EngineKind {
    Google,
    Bing,
    MyMemory,
    Baidu,
    Youdao,
    DeepL,
    Azure,
    Tencent,
    Alibaba,
    IbmWatson,
    OpenAi,
    Gemini,
    Ollama,
    /// 来自 plugins 目录的自定义命令插件引擎（见 plugin.rs）
    Plugin,
}

impl EngineKind {
    pub const ALL: &'static [EngineKind] = &[
        EngineKind::Google,
        EngineKind::Bing,
        EngineKind::MyMemory,
        EngineKind::Baidu,
        EngineKind::Youdao,
        EngineKind::DeepL,
        EngineKind::Azure,
        EngineKind::Tencent,
        EngineKind::Alibaba,
        EngineKind::IbmWatson,
        EngineKind::OpenAi,
        EngineKind::Gemini,
        EngineKind::Ollama,
    ];

    pub fn display_name(&self) -> &'static str {
        match self {
            EngineKind::Google => "谷歌翻译(免费)",
            EngineKind::Bing => "必应翻译(免费)",
            EngineKind::MyMemory => "MyMemory(免费)",
            EngineKind::Baidu => "百度翻译",
            EngineKind::Youdao => "有道翻译",
            EngineKind::DeepL => "DeepL",
            EngineKind::Azure => "微软翻译(Azure)",
            EngineKind::Tencent => "腾讯翻译",
            EngineKind::Alibaba => "阿里翻译",
            EngineKind::IbmWatson => "IBM Watson",
            EngineKind::OpenAi => "OpenAI兼容(硅基流动/Groq/DeepSeek等)",
            EngineKind::Gemini => "Google Gemini",
            EngineKind::Ollama => "Ollama本地模型",
            EngineKind::Plugin => "自定义插件引擎",
        }
    }

    pub fn from_display_name(name: &str) -> Option<EngineKind> {
        Self::ALL.iter().copied().find(|k| k.display_name() == name)
    }

    pub fn need_api_key(&self) -> bool {
        !matches!(self, EngineKind::Google | EngineKind::Bing | EngineKind::MyMemory | EngineKind::Ollama | EngineKind::Plugin)
    }

    pub fn need_api_id(&self) -> bool {
        matches!(
            self,
            EngineKind::Baidu | EngineKind::Youdao | EngineKind::Azure | EngineKind::Tencent | EngineKind::Alibaba
        )
    }

    pub fn need_model(&self) -> bool {
        matches!(self, EngineKind::OpenAi | EngineKind::Gemini | EngineKind::Ollama)
    }

    pub fn need_base_url(&self) -> bool {
        matches!(self, EngineKind::OpenAi | EngineKind::Gemini | EngineKind::Ollama | EngineKind::IbmWatson)
    }

    pub fn need_base_url_optional(&self) -> bool {
        matches!(self, EngineKind::Azure)
    }

    pub fn need_email(&self) -> bool {
        matches!(self, EngineKind::MyMemory)
    }

    pub fn supports_batch(&self) -> bool {
        matches!(
            self,
            EngineKind::OpenAi | EngineKind::Ollama | EngineKind::Gemini | EngineKind::Baidu
                | EngineKind::Youdao | EngineKind::DeepL | EngineKind::Azure
        )
    }

    pub fn recommended_workers(&self) -> usize {
        match self {
            EngineKind::Google => 3,
            EngineKind::Bing => 4,
            EngineKind::MyMemory => 8,
            EngineKind::Baidu | EngineKind::Youdao | EngineKind::DeepL | EngineKind::Azure
            | EngineKind::Tencent | EngineKind::Alibaba | EngineKind::IbmWatson => 8,
            EngineKind::OpenAi | EngineKind::Gemini => 4,
            EngineKind::Ollama => 1,
            EngineKind::Plugin => 2,
        }
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            EngineKind::OpenAi => "https://api.siliconflow.cn/v1",
            EngineKind::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            EngineKind::Ollama => "http://localhost:11434/v1",
            EngineKind::Azure => "https://api.cognitive.microsofttranslator.com",
            _ => "",
        }
    }

    pub fn default_model(&self) -> &'static str {
        match self {
            EngineKind::OpenAi => "tencent/Hunyuan-MT-7B",
            EngineKind::Gemini => "gemini-1.5-flash",
            EngineKind::Ollama => "qwen2.5:7b",
            _ => "",
        }
    }

    pub fn default_timeout(&self) -> u64 {
        match self {
            EngineKind::Ollama => 300,
            EngineKind::Bing => 30,
            _ => 60,
        }
    }
}

/// 引擎运行配置（不包含语言方向与术语表，它们随请求传入）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    pub kind: EngineKind,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub email: String,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// CF Worker 代理池（每行一个地址）
    #[serde(default)]
    pub proxies: Vec<String>,
    /// 当 kind == Plugin 时指向 plugins 目录中插件清单的 id
    #[serde(default)]
    pub plugin_id: String,
}

fn default_timeout() -> u64 {
    60
}

impl EngineConfig {
    pub fn new(kind: EngineKind) -> Self {
        Self {
            kind,
            api_key: String::new(),
            api_id: String::new(),
            model: kind.default_model().to_string(),
            base_url: kind.default_base_url().to_string(),
            email: String::new(),
            timeout_secs: kind.default_timeout(),
            proxies: Vec::new(),
            plugin_id: String::new(),
        }
    }

    /// 校验必填项，返回第一条错误提示。
    pub fn validate(&self) -> Option<String> {
        let k = self.kind;
        if k.need_api_key() && self.api_key.trim().is_empty() {
            return Some(format!("{} 需要填写 API Key", k.display_name()));
        }
        if k.need_api_id() && self.api_id.trim().is_empty() {
            return Some(format!("{} 需要填写 API ID / 账号标识", k.display_name()));
        }
        if k.need_model() && self.model.trim().is_empty() {
            return Some(format!("{} 需要填写模型名称", k.display_name()));
        }
        if k.need_base_url() && self.base_url.trim().is_empty() {
            return Some(format!("{} 需要填写 Base URL", k.display_name()));
        }
        if k == EngineKind::Plugin && self.plugin_id.trim().is_empty() {
            return Some("未选择自定义插件引擎（请先在插件页确认插件清单已加载）".into());
        }
        None
    }
}

/// Prompt Cache 使用量统计（来自服务端 usage 字段）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheStats {
    pub hit: u64,
    pub miss: u64,
    pub prompt: u64,
    pub completion: u64,
    pub requests: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl CacheStats {
    pub fn hit_rate(&self) -> f64 {
        if self.prompt == 0 {
            0.0
        } else {
            (self.hit as f64 / self.prompt as f64 * 100.0).clamp(0.0, 100.0)
        }
    }
    pub fn merge(&mut self, other: &CacheStats) {
        self.hit += other.hit;
        self.miss += other.miss;
        self.prompt += other.prompt;
        self.completion += other.completion;
        self.requests += other.requests;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

/// 批量翻译结果：引擎原生返回列表，或 LLM 返回待解析的编号文本。
pub enum BatchOutput {
    Items(Vec<String>),
    Raw(String),
}

pub struct SingleRequest<'a> {
    pub text: &'a str,
    pub source: &'a str,
    pub target: &'a str,
    pub context: &'a [(String, String)],
    pub glossary: Option<&'a str>,
}

pub struct BatchRequest<'a> {
    pub texts: &'a [String],
    pub source: &'a str,
    pub target: &'a str,
    pub glossary: Option<&'a str>,
}

pub trait Translator: Send + Sync {
    fn name(&self) -> &'static str;

    fn supports_batch(&self) -> bool {
        false
    }

    fn translate<'a>(&'a self, req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>>;

    /// 通用对话补全，供 LLM 精修阶段使用；不支持对话接口的引擎保持默认错误。
    fn complete<'a>(&'a self, _messages: Vec<serde_json::Value>) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async {
            Err(crate::error::EngineError::config(
                "当前引擎不支持对话补全（LLM 精修请使用 OpenAI 兼容或 Ollama 引擎）",
            ))
        })
    }

    /// 设置本轮任务的固定缓存身份（OpenAI 兼容/TokenHub 使用 prompt_cache_key 与 X-Session-ID）。
    fn set_cache_identity(&self, _task_key: &str) {}

    /// 获取 Prompt Cache 统计快照。
    fn cache_stats(&self) -> CacheStats {
        CacheStats::default()
    }

    /// Prompt Cache 预热（DeepSeek / TokenHub）：标定 64-token 对齐并发送固定前缀请求。
    fn warmup_cache<'a>(&'a self, _source: &'a str, _target: &'a str) -> BoxFuture<'a, (bool, String)> {
        Box::pin(async { (false, "当前引擎不支持Prompt Cache预热，已跳过".to_string()) })
    }

    /// 本地模型预热（Ollama）：发送极简请求把模型加载到内存。
    fn warmup<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn translate_batch<'a>(&'a self, req: BatchRequest<'a>) -> BoxFuture<'a, EngineResult<BatchOutput>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(req.texts.len());
            for text in req.texts {
                let translated = self
                    .translate(SingleRequest {
                        text,
                        source: req.source,
                        target: req.target,
                        context: &[],
                        glossary: req.glossary,
                    })
                    .await?;
                out.push(translated);
            }
            Ok(BatchOutput::Items(out))
        })
    }
}

pub fn build_http_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .connect_timeout(std::time::Duration::from_secs(5))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub fn create_translator(cfg: &EngineConfig) -> Arc<dyn Translator> {
    match cfg.kind {
        EngineKind::OpenAi => Arc::new(openai::OpenAiTranslator::new(cfg)),
        EngineKind::Gemini => Arc::new(gemini::GeminiTranslator::new(cfg)),
        EngineKind::Ollama => Arc::new(ollama::OllamaTranslator::new(cfg)),
        EngineKind::Plugin => crate::plugin::create_plugin_translator(cfg),
        _ => traditional::build(cfg),
    }
}

pub fn http_error(status: reqwest::StatusCode, body: &str) -> crate::error::EngineError {
    let kind = match status.as_u16() {
        401 | 403 => crate::error::ErrorKind::Auth,
        429 => crate::error::ErrorKind::RateLimit,
        504 | 408 => crate::error::ErrorKind::Timeout,
        _ => crate::error::ErrorKind::Api,
    };
    let preview: String = body.chars().take(300).collect();
    crate::error::EngineError::new(kind, format!("HTTP {}: {}", status.as_u16(), preview))
}

pub async fn response_json(resp: reqwest::Response) -> EngineResult<serde_json::Value> {
    let status = resp.status();
    let body = resp.text().await.map_err(|e| crate::error::EngineError::classify_err(e))?;
    if !status.is_success() {
        return Err(http_error(status, &body));
    }
    serde_json::from_str(&body).map_err(|e| crate::error::EngineError::api(format!("响应不是有效 JSON: {e}: {}", body.chars().take(200).collect::<String>())))
}
