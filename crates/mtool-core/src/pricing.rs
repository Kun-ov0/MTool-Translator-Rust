//! 模型价格表与费用估算（元 / 百万 token）。

use std::collections::HashMap;
use std::sync::LazyLock;

pub static MODEL_PRICES: LazyLock<HashMap<&'static str, f64>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    for (k, v) in [
        ("tencent/Hunyuan-MT-7B", 0.0),
        ("THUDM/GLM-Z1-9B-0414", 0.0),
        ("Qwen/Qwen3.6-35B-A3B", 10.8),
        ("Qwen/Qwen3.6-27B", 18.0),
        ("Qwen/Qwen3.5-397B-A17B", 7.2),
        ("Qwen/Qwen3.5-122B-A10B", 6.4),
        ("Qwen/Qwen3.5-35B-A3B", 3.2),
        ("Qwen/Qwen3.5-27B", 4.8),
        ("Qwen/Qwen2.5-7B-Instruct", 0.0),
        ("Qwen/Qwen2.5-14B-Instruct", 0.7),
        ("Qwen/Qwen2.5-72B-Instruct", 4.13),
        ("Qwen/Qwen2.5-32B-Instruct", 1.26),
        ("deepseek-ai/DeepSeek-V4-Flash", 2.0),
        ("deepseek-ai/DeepSeek-V4-Pro", 24.0),
        ("deepseek-ai/DeepSeek-V3.2", 6.0),
        ("deepseek-ai/DeepSeek-V3", 8.0),
        ("deepseek-v4-flash", 4.5),
        ("deepseek-v4-pro", 13.5),
        ("doubao-1-5-lite-32k-250115", 0.3),
        ("doubao-1-5-pro-32k-250115", 2.0),
        ("qwen-turbo", 0.3),
        ("qwen-plus", 0.8),
        ("qwen-max", 2.4),
        ("moonshot-v1-8k", 12.0),
        ("glm-4-flash", 0.0),
        ("gpt-4o-mini", 1.0),
        ("gpt-4o", 14.0),
        ("llama-3.3-70b-versatile", 0.0),
        ("gemini-1.5-flash", 0.0),
        ("qwen2.5:7b", 0.0),
    ] {
        m.insert(k, v);
    }
    m
});

pub fn model_price(model: &str) -> f64 {
    MODEL_PRICES.get(model).copied().unwrap_or(0.0)
}

/// 粗略估算：按字符数折算 token（中文约 1.5 字符/token，英文约 4 字符/token），
/// 输出 token 约等于输入，另加每次请求固定前缀 token。
pub fn estimate_token_cost(chars: usize, requests: usize, output_price_per_million: f64) -> f64 {
    let text_tokens = (chars as f64 / 2.0).ceil() as usize;
    let input_tokens = text_tokens + requests * 448;
    let output_tokens = text_tokens;
    // 以输出价为综合估算基准（与原版一致）
    (input_tokens + output_tokens) as f64 * output_price_per_million / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn free_model_costs_zero() {
        assert_eq!(estimate_token_cost(10000, 10, model_price("tencent/Hunyuan-MT-7B")), 0.0);
    }
}