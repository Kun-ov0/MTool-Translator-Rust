//! LLM 精修（移植自 Python 版 `_clean_refine_leak`、`_run_refine_phase` 的消息构造与校验部分）。

use regex::Regex;
use serde_json::{json, Value};

pub const DEFAULT_REFINE_PROMPT: &str = "你是资深本地化审校专家。要求：1.必须保留所有占位符（{name}、%s、$var、<color>等），缺失会导致程序崩溃；2.术语前后一致；3.对话口语化，长度不超过原文120%；4.只输出修正后的译文，不要解释。";

/// 精修阶段的 system 提示词：模板 + 语言方向。
pub fn refine_system_prompt(template: &str, source: &str, target: &str) -> String {
    let tpl = if template.trim().is_empty() { DEFAULT_REFINE_PROMPT } else { template };
    format!(
        "{}\n源语言：{}，目标语言：{}。",
        tpl.trim(),
        crate::lang::lang_name(source),
        crate::lang::lang_name(target)
    )
}

/// 单条精修消息：system + 已精修上下文（作为术语参考）+ 原文/初译。
pub fn refine_single_messages(
    system_prompt: &str,
    context: &[(String, String)],
    source_key: &str,
    initial: &str,
) -> Vec<Value> {
    let mut messages = vec![json!({"role": "system", "content": system_prompt})];
    for (orig, refined) in context.iter().rev().take(2).rev() {
        messages.push(json!({"role": "user", "content": format!("原文：{orig}\n初译：（已精修，作为术语参考）")}));
        messages.push(json!({"role": "assistant", "content": refined}));
    }
    messages.push(json!({
        "role": "user",
        "content": format!("原文：{source_key}\n初译：{initial}\n请输出精修后的译文：")
    }));
    messages
}

/// 批量精修消息：多条原文/初译打包，按编号输出。
pub fn refine_batch_messages(
    system_prompt: &str,
    context: &[(String, String)],
    items: &[(String, String)],
) -> Vec<Value> {
    let mut messages = vec![json!({
        "role": "system",
        "content": format!("{system_prompt}\n请逐条精修以下文本，严格按编号输出，格式：编号. 精修后译文，不要解释。")
    })];
    for (orig, refined) in context.iter().rev().take(2).rev() {
        messages.push(json!({"role": "user", "content": format!("原文：{orig}\n初译：（已精修，作为术语参考）")}));
        messages.push(json!({"role": "assistant", "content": refined}));
    }
    let mut user_content = String::new();
    for (i, (key, initial)) in items.iter().enumerate() {
        user_content.push_str(&format!("{}. 原文：{}\n初译：{}\n\n", i + 1, key, initial));
    }
    user_content.push_str("请按编号输出精修后的译文，每条一行，格式：编号. 译文");
    messages.push(json!({"role": "user", "content": user_content}));
    messages
}

/// 清理精修输出里残留的 prompt 标签 / 编号回显；剥离后等于原文则返回空串（拒绝采用）。
pub fn clean_refine_leak(text: &str, key: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let label_re = Regex::new(r"^(?:原文|初译|原文文本|初译文|源文本|精修后译文|译文|翻译结果)[：:]\s*").unwrap();
    let num_label_re = Regex::new(r"^(?:编号|序号)[：:]\s*\d+\s*[\.、\)）]?\s*").unwrap();
    // 分隔符后必须跟空白，避免把「1.5倍伤害」剥成「5倍伤害」
    let num_prefix_re = Regex::new(r"^\d{1,3}\s*[\.、\)）]\s+").unwrap();
    let key_trim = key.trim();
    let mut out: Vec<String> = Vec::new();
    for raw_line in text.trim().lines() {
        let mut line = raw_line.trim().to_string();
        for _ in 0..3 {
            let mut changed = false;
            for re in [&label_re, &num_label_re, &num_prefix_re] {
                if let Some(m) = re.find(&line) {
                    if m.start() == 0 && m.end() > 0 {
                        line = line[m.end()..].trim().to_string();
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        if line.is_empty() || line == key || line == key_trim {
            continue;
        }
        out.push(line);
    }
    out.join("\n")
}

/// 是否命中 AI 拒绝/失败模式。
pub fn is_ai_reject(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "i'm sorry", "i cannot", "i can't", "无法翻译", "翻译失败", "as an ai", "i don't understand",
        "sorry, i",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

/// 检查原文中的占位符是否都保留在精修译文中。
pub fn placeholders_preserved(source: &str, refined: &str) -> bool {
    let re = Regex::new(r"\{[^}]+\}|%[sdif]|\$[a-zA-Z_][a-zA-Z0-9_]*|<[^>]+>").unwrap();
    re.find_iter(source).all(|m| refined.contains(m.as_str()))
}

/// 精修候选是否可采纳：非空、不等于初译/原文、占位符完整、不是拒绝模式。
pub fn refine_accepts(source_key: &str, initial: &str, candidate: &str) -> Option<String> {
    let cleaned = clean_refine_leak(candidate, source_key);
    if cleaned.is_empty() || cleaned == initial || cleaned == source_key {
        return None;
    }
    if !placeholders_preserved(source_key, &cleaned) {
        return None;
    }
    if is_ai_reject(&cleaned) {
        return None;
    }
    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_label_prefix() {
        assert_eq!(clean_refine_leak("精修后译文：你好，世界", "Hello, world"), "你好，世界");
        assert_eq!(clean_refine_leak("原文：Hello\n译文：你好", "Hello"), "你好");
    }

    #[test]
    fn keeps_numeric_translation() {
        assert_eq!(clean_refine_leak("1.5倍伤害", "1.5x damage"), "1.5倍伤害");
    }

    #[test]
    fn rejects_echo_and_placeholder_loss() {
        assert_eq!(clean_refine_leak("Hello", "Hello"), "");
        assert!(refine_accepts("Hello {name}", "你好，{name}", "你好").is_none());
        assert_eq!(
            refine_accepts("Hello {name}", "你好，{name}", "你好呀，{name}！").as_deref(),
            Some("你好呀，{name}！")
        );
    }

    #[test]
    fn batch_messages_numbered() {
        let msgs = refine_batch_messages("sys", &[], &[("a".into(), "b".into())]);
        let last = msgs.last().unwrap()["content"].as_str().unwrap();
        assert!(last.contains("1. 原文：a"));
    }
}