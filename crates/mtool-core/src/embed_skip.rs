//! Embedding 智能免翻识别（移植自 Python 版 `_embedding_should_skip`）。
//!
//! 与内置「剧情/自然语言」英文样本库计算最大余弦相似度，低于阈值 → 判定为内部标识符/资源名/代码，
//! 自动跳过翻译。任何失败都返回「不跳过」，避免误伤正常文本。

use serde_json::json;
use std::sync::LazyLock;

pub const DIALOGUE_SAMPLES: &[&str] = &[
    "Hello, how are you",
    "Let's go to the store together",
    "I don't understand what you mean",
    "Thank you very much for your help",
    "Are you ready to begin",
    "Wait, I need to think about this",
    "What should we do now",
    "She smiled and looked at me",
    "Please tell me more about it",
    "I have something important to tell you",
    "Do you want to go with me",
    "That's a great idea",
    "I'm sorry, I can't do that",
    "Where did you come from",
    "Let me think about it",
    "What happened here",
    "This place is really nice",
    "We need to find a way out",
    "Can you help me with this",
    "I will be back soon",
    "You are not going to believe this",
    "Give me a moment please",
    "It's getting dark outside",
    "We have to be careful",
];

/// 正常外语重音字符 + 常见装饰符号（不视为乱码）。
const ACCENTS: &str = "áàâäãåéèêëíìîïóòôöõúùûüýÿñçæœßøāēīōū¿¡«»’‘“”…—–♥♡♪♫♣♦♠•★☆○●◎×↑←↓→·ʕᴥʔ\u{3000}";

static STRIP_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\{[^}]*\}|%[sdif]\$?[a-zA-Z_]*|\[[a-zA-Z_][a-zA-Z0-9_]*\]|<[^>]+>").unwrap()
});

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    (dot / (na.sqrt() * nb.sqrt())).clamp(0.0, 1.0)
}

/// 零成本预筛结果：Some(true)=直接判定免翻；Some(false)=不做免翻判断；None=需要 embedding 打分。
pub fn embedding_precheck(text: &str) -> Option<bool> {
    let t = text.trim();
    let char_len = t.chars().count();
    if char_len < 7 || char_len > 80 {
        return Some(false);
    }
    if t.chars().any(|c| {
        matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}')
    }) {
        return Some(false);
    }
    // 明显乱码类非 ASCII 字符（排除常见外语重音/装饰符号）
    if t.chars().any(|c| {
        !c.is_ascii()
            && !matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}')
            && !ACCENTS.contains(c)
    }) {
        return Some(true);
    }
    // 多词英文文本更像自然语言，不判免翻
    if t.split_whitespace().count() >= 2 {
        return Some(false);
    }
    let plain = STRIP_RE.replace_all(t, "X").trim().to_string();
    if plain.chars().count() < 7 {
        return Some(false);
    }
    None
}

/// 剥离占位符后的待打分文本；不满足条件时返回 None。
pub fn embedding_candidate(text: &str) -> Option<String> {
    match embedding_precheck(text) {
        Some(_) => None,
        None => Some(STRIP_RE.replace_all(text.trim(), "X").trim().to_string()),
    }
}

pub struct EmbeddingFilter {
    base_url: String,
    model: String,
    threshold: f32,
    client: reqwest::Client,
    vectors: tokio::sync::OnceCell<Vec<Vec<f32>>>,
}

impl EmbeddingFilter {
    pub fn new(base_url: &str, model: &str, threshold: f32) -> Self {
        Self {
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            model: model.trim().to_string(),
            threshold,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            vectors: tokio::sync::OnceCell::new(),
        }
    }

    /// 调用 Ollama `/api/embeddings`；失败返回 None。
    pub async fn embed(&self, text: &str) -> Option<Vec<f32>> {
        if self.base_url.is_empty() || self.model.is_empty() {
            return None;
        }
        let resp = self
            .client
            .post(format!("{}/api/embeddings", self.base_url))
            .json(&json!({"model": self.model, "prompt": text}))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let data: serde_json::Value = resp.json().await.ok()?;
        let arr = data.get("embedding")?.as_array()?;
        let vec: Vec<f32> = arr.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect();
        if vec.is_empty() { None } else { Some(vec) }
    }

    async fn sample_vectors(&self) -> &Vec<Vec<f32>> {
        self.vectors
            .get_or_init(|| async {
                let mut out = Vec::new();
                for s in DIALOGUE_SAMPLES {
                    if let Some(v) = self.embed(s).await {
                        out.push(v);
                    }
                }
                out
            })
            .await
    }

    /// 判断是否应跳过翻译；仅当预筛通过且配置可用时才会发起网络请求。
    pub async fn should_skip(&self, text: &str) -> bool {
        if self.base_url.is_empty() || self.model.is_empty() {
            return false;
        }
        match embedding_precheck(text) {
            Some(v) => return v,
            None => {}
        }
        let Some(plain) = embedding_candidate(text) else {
            return false;
        };
        let vecs = self.sample_vectors().await;
        if vecs.is_empty() {
            return false;
        }
        let Some(v) = self.embed(&plain).await else {
            return false;
        };
        let best = vecs
            .iter()
            .map(|s| cosine_similarity(&v, s))
            .fold(0.0f32, f32::max);
        best < self.threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precheck_paths() {
        assert_eq!(embedding_precheck("m_TextureAtlasName"), None);
        assert_eq!(embedding_precheck("Hello, welcome back"), Some(false));
        assert_eq!(embedding_precheck("ABC"), Some(false));
        assert_eq!(embedding_precheck("ȴabcde123"), Some(true));
    }

    #[test]
    fn cosine_basic() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
    }
}