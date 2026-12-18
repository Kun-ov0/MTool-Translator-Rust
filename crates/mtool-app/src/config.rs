//! 应用配置模型与持久化（保存在用户配置目录，不写入仓库）。
//!
//! Windows 下 API Key 等敏感字段会先用 DPAPI（`CryptProtectData`）加密再以 `enc:` 前缀保存，
//! 只有当前 Windows 用户能解密；非 Windows 环境退化为明文保存。

use base64::Engine as _;
use mtool_core::engine::{EngineConfig, EngineKind};
use mtool_core::refine::DEFAULT_REFINE_PROMPT;
use mtool_core::text::DEFAULT_PROTECT_PATTERN;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub engine: EngineConfig,
    /// 语言代码，如 "ja" / "zh-CN"
    pub source_lang: String,
    pub target_lang: String,
    pub max_workers: u32,
    pub max_retry: u32,
    /// 单条文本超过该字符数时先分段翻译
    pub chunk_size: usize,
    /// LLM 批量翻译的每批条数（1 表示逐条翻译）
    pub batch_size: usize,
    pub batch_char_limit: usize,
    pub protect_placeholders: bool,
    pub protect_patterns: String,
    /// 术语表，每行 `原文=译文`
    pub glossary: String,
    pub enable_cache: bool,
    pub resume: bool,
    pub dark_mode: bool,
    pub output_suffix: String,

    // ---------- 双引擎 A/B 并行 ----------
    #[serde(default)]
    pub dual_enabled: bool,
    #[serde(default = "default_engine_b")]
    pub engine_b: EngineConfig,
    #[serde(default = "default_b_workers")]
    pub engine_b_workers: u32,
    #[serde(default = "default_one")]
    pub engine_b_batch_size: usize,

    // ---------- 预翻译 + LLM 精修 ----------
    #[serde(default)]
    pub refine_enabled: bool,
    #[serde(default = "default_refine_threshold")]
    pub refine_threshold: u32,
    #[serde(default = "default_refine_workers")]
    pub refine_workers: u32,
    #[serde(default = "default_refine_base")]
    pub refine_llm_base_url: String,
    #[serde(default)]
    pub refine_llm_api_key: String,
    #[serde(default = "default_refine_model")]
    pub refine_llm_model: String,
    #[serde(default = "default_refine_prompt")]
    pub refine_prompt: String,
    #[serde(default = "default_refine_batch_chars")]
    pub refine_batch_chars: usize,

    // ---------- Embedding 智能免翻 ----------
    #[serde(default)]
    pub embed_skip_enabled: bool,
    #[serde(default = "default_ollama_url")]
    pub embed_ollama_url: String,
    #[serde(default = "default_embed_model")]
    pub embed_model: String,
    #[serde(default = "default_embed_threshold")]
    pub embed_threshold: f32,

    // ---------- 翻译校准（语义扫描） ----------
    #[serde(default)]
    pub semantic_enabled: bool,
    #[serde(default = "default_ollama_url")]
    pub semantic_ollama_url: String,
    #[serde(default = "default_embed_model")]
    pub semantic_model: String,
    #[serde(default = "default_semantic_threshold")]
    pub semantic_threshold: f32,

    // ---------- WebHook 通知 ----------
    #[serde(default)]
    pub webhook_url: String,
    #[serde(default = "default_webhook_type")]
    pub webhook_type: String,
}

fn default_engine_b() -> EngineConfig {
    EngineConfig::new(EngineKind::Google)
}
fn default_b_workers() -> u32 {
    3
}
fn default_one() -> usize {
    1
}
fn default_refine_threshold() -> u32 {
    60
}
fn default_refine_workers() -> u32 {
    4
}
fn default_refine_base() -> String {
    "https://api.siliconflow.cn/v1".into()
}
fn default_refine_model() -> String {
    "tencent/Hunyuan-MT-7B".into()
}
fn default_refine_prompt() -> String {
    DEFAULT_REFINE_PROMPT.into()
}
fn default_refine_batch_chars() -> usize {
    1500
}
fn default_ollama_url() -> String {
    "http://localhost:11434".into()
}
fn default_embed_model() -> String {
    "yxchia/paraphrase-multilingual-minilm-l12-v2:Q8_0".into()
}
fn default_embed_threshold() -> f32 {
    0.30
}
fn default_semantic_threshold() -> f32 {
    0.75
}
fn default_webhook_type() -> String {
    "generic".into()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            engine: EngineConfig::new(EngineKind::Google),
            source_lang: "ja".into(),
            target_lang: "zh-CN".into(),
            max_workers: 3,
            max_retry: 3,
            chunk_size: 1500,
            batch_size: 1,
            batch_char_limit: 2000,
            protect_placeholders: true,
            protect_patterns: DEFAULT_PROTECT_PATTERN.into(),
            glossary: String::new(),
            enable_cache: true,
            resume: true,
            dark_mode: false,
            output_suffix: ".translated.json".into(),
            dual_enabled: false,
            engine_b: default_engine_b(),
            engine_b_workers: default_b_workers(),
            engine_b_batch_size: 1,
            refine_enabled: false,
            refine_threshold: default_refine_threshold(),
            refine_workers: default_refine_workers(),
            refine_llm_base_url: default_refine_base(),
            refine_llm_api_key: String::new(),
            refine_llm_model: default_refine_model(),
            refine_prompt: default_refine_prompt(),
            refine_batch_chars: default_refine_batch_chars(),
            embed_skip_enabled: false,
            embed_ollama_url: default_ollama_url(),
            embed_model: default_embed_model(),
            embed_threshold: default_embed_threshold(),
            semantic_enabled: false,
            semantic_ollama_url: default_ollama_url(),
            semantic_model: default_embed_model(),
            semantic_threshold: default_semantic_threshold(),
            webhook_url: String::new(),
            webhook_type: default_webhook_type(),
        }
    }
}

const ENC_PREFIX: &str = "enc:";

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: plain.len() as u32,
            pbData: plain.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut output);
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(result)
    }
}

#[cfg(windows)]
fn dpapi_unprotect(cipher: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: cipher.len() as u32,
            pbData: cipher.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut output);
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(result)
    }
}

#[cfg(not(windows))]
fn dpapi_protect(plain: &[u8]) -> Option<Vec<u8>> {
    Some(plain.to_vec())
}
#[cfg(not(windows))]
fn dpapi_unprotect(cipher: &[u8]) -> Option<Vec<u8>> {
    Some(cipher.to_vec())
}

/// 加密敏感字段，返回带 `enc:` 前缀的字符串；空串保持为空。
pub fn encode_secret(plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(ENC_PREFIX) {
        return plain.to_string();
    }
    match dpapi_protect(plain.as_bytes()) {
        Some(cipher) => format!("{ENC_PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(cipher)),
        None => plain.to_string(),
    }
}

/// 解密敏感字段；不是 `enc:` 前缀时原样返回（兼容旧配置）。
pub fn decode_secret(stored: &str) -> String {
    let Some(b64) = stored.strip_prefix(ENC_PREFIX) else {
        return stored.to_string();
    };
    let Ok(cipher) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return stored.to_string();
    };
    match dpapi_unprotect(&cipher) {
        Some(plain) => String::from_utf8(plain).unwrap_or_default(),
        None => stored.to_string(),
    }
}

impl AppConfig {
    pub fn config_dir() -> PathBuf {
        if let Ok(dir) = std::env::var("APPDATA") {
            PathBuf::from(dir).join("MTool-Translator")
        } else if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home).join(".config").join("MTool-Translator")
        } else {
            PathBuf::from(".").join(".mtool-translator")
        }
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    pub fn cache_path() -> PathBuf {
        Self::config_dir().join("translation_cache.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let mut cfg: AppConfig = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();
        // 解密敏感字段
        cfg.engine.api_key = decode_secret(&cfg.engine.api_key);
        cfg.engine_b.api_key = decode_secret(&cfg.engine_b.api_key);
        cfg.refine_llm_api_key = decode_secret(&cfg.refine_llm_api_key);
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)?;
        // 克隆后加密敏感字段，不污染内存中的配置
        let mut persisted = self.clone();
        persisted.engine.api_key = encode_secret(&persisted.engine.api_key);
        persisted.engine_b.api_key = encode_secret(&persisted.engine_b.api_key);
        persisted.refine_llm_api_key = encode_secret(&persisted.refine_llm_api_key);
        let json = serde_json::to_string_pretty(&persisted).map_err(std::io::Error::other)?;
        std::fs::write(dir.join("config.json"), json)
    }

    /// 导出脱敏配置：非空 API Key 统一替换为 `***`。
    pub fn export_sanitized(&self) -> Result<String, String> {
        let mut copy = self.clone();
        const MASK: &str = "***";
        if !copy.engine.api_key.is_empty() {
            copy.engine.api_key = MASK.into();
        }
        if !copy.engine_b.api_key.is_empty() {
            copy.engine_b.api_key = MASK.into();
        }
        if !copy.refine_llm_api_key.is_empty() {
            copy.refine_llm_api_key = MASK.into();
        }
        serde_json::to_string_pretty(&copy).map_err(|e| format!("序列化配置失败: {e}"))
    }

    /// 导入配置 JSON；脱敏占位 `***` 的密钥保留当前配置中的原值，缺失字段取默认值。
    pub fn import_json(self, json: &str) -> Result<AppConfig, String> {
        let mut imported: AppConfig = serde_json::from_str(json).map_err(|e| format!("配置格式无效: {e}"))?;
        const MASK: &str = "***";
        let keep = |dst: &mut String, old: &str| {
            if dst.trim() == MASK {
                *dst = old.to_string();
            }
        };
        keep(&mut imported.engine.api_key, &self.engine.api_key);
        keep(&mut imported.engine_b.api_key, &self.engine_b.api_key);
        keep(&mut imported.refine_llm_api_key, &self.refine_llm_api_key);
        Ok(imported)
    }

    /// 解析术语表，返回 (原文, 译文) 列表。
    pub fn glossary_terms(&self) -> Vec<(String, String)> {
        self.glossary
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                let (src, tgt) = line.split_once('=').or_else(|| line.split_once('\t'))?;
                let src = src.trim();
                let tgt = tgt.trim();
                if src.is_empty() || tgt.is_empty() {
                    None
                } else {
                    Some((src.to_string(), tgt.to_string()))
                }
            })
            .collect()
    }

    /// 精修阶段的 LLM 配置：独立配置完整时优先使用，否则回退到主引擎（需为 OpenAI 兼容或 Ollama）。
    pub fn effective_refine_engine(&self) -> Option<EngineConfig> {
        let base = self.refine_llm_base_url.trim().trim_end_matches('/');
        let model = self.refine_llm_model.trim();
        let key = self.refine_llm_api_key.trim();
        let local = base.to_lowercase().contains("localhost") || base.to_lowercase().contains("127.0.0.1");
        if !base.is_empty() && !model.is_empty() && (!key.is_empty() || local) {
            let mut cfg = EngineConfig::new(if local && base.contains(":11434") {
                EngineKind::Ollama
            } else {
                EngineKind::OpenAi
            });
            cfg.base_url = base.to_string();
            cfg.model = model.to_string();
            cfg.api_key = if key.is_empty() { "ollama".into() } else { key.to_string() };
            cfg.timeout_secs = 120;
            return Some(cfg);
        }
        if matches!(self.engine.kind, EngineKind::OpenAi | EngineKind::Ollama) {
            let mut cfg = self.engine.clone();
            cfg.timeout_secs = 120;
            return Some(cfg);
        }
        None
    }
}

/// 按文本内容挑选相关术语，返回可注入 prompt 的字符串。
pub fn relevant_glossary(terms: &[(String, String)], text: &str, max_terms: usize, max_chars: usize) -> Option<String> {
    let mut out = String::new();
    let mut count = 0usize;
    for (src, tgt) in terms {
        if !text.contains(src.as_str()) {
            continue;
        }
        let line = format!("{src} = {tgt}\n");
        if out.chars().count() + line.chars().count() > max_chars {
            break;
        }
        out.push_str(&line);
        count += 1;
        if count >= max_terms {
            break;
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_glossary_terms() {
        let cfg = AppConfig::default();
        assert!(cfg.glossary_terms().is_empty());
        let mut cfg = cfg;
        cfg.glossary = "# comment\n勇者 = 勇者\nKirby=卡比\nbadline".into();
        let terms = cfg.glossary_terms();
        assert_eq!(terms.len(), 2);
        assert_eq!(terms[1], ("Kirby".into(), "卡比".into()));
        assert!(relevant_glossary(&terms, "Kirby is here", 10, 100).unwrap().contains("卡比"));
    }

    #[test]
    fn secret_roundtrip() {
        let enc = encode_secret("sk-test-12345");
        #[cfg(windows)]
        assert!(enc.starts_with(ENC_PREFIX));
        assert_eq!(decode_secret(&enc), "sk-test-12345");
        assert_eq!(decode_secret("plain"), "plain");
        assert_eq!(encode_secret(""), "");
    }

    #[test]
    fn refine_engine_prefers_dedicated_config() {
        let mut cfg = AppConfig::default();
        cfg.refine_llm_base_url = "https://api.example.com/v1".into();
        cfg.refine_llm_api_key = "k".into();
        cfg.refine_llm_model = "m".into();
        let e = cfg.effective_refine_engine().unwrap();
        assert_eq!(e.base_url, "https://api.example.com/v1");
        // 主引擎为免费引擎且精修独立配置缺 key → 回退失败
        cfg.refine_llm_api_key.clear();
        assert!(cfg.effective_refine_engine().is_none());
        // 主引擎为 OpenAI 兼容时回退到主引擎
        cfg.engine = EngineConfig::new(EngineKind::OpenAi);
        assert_eq!(cfg.effective_refine_engine().unwrap().kind, EngineKind::OpenAi);
    }

    #[test]
    fn export_sanitized_and_import_keeps_secrets() {
        let mut cfg = AppConfig::default();
        cfg.engine.api_key = "sk-real-key".into();
        cfg.engine_b.api_key = "sk-b".into();
        let exported = cfg.export_sanitized().unwrap();
        assert!(!exported.contains("sk-real-key"));
        assert!(exported.contains("***"));
        let imported = cfg.clone().import_json(&exported).unwrap();
        assert_eq!(imported.engine.api_key, "sk-real-key");
        assert_eq!(imported.engine_b.api_key, "sk-b");
        assert!(cfg.import_json("{bad json").is_err());
    }
}