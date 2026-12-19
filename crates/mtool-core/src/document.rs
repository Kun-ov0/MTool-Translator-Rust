//! MTool JSON 文档读写、质量检测。

use crate::error::EngineError;
use crate::text::{is_code_or_noise, should_skip_translation};
use regex::Regex;
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::LazyLock;

static RE_ISSUE_PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[^}]+\}|%[sdif]|\$[a-zA-Z_][a-zA-Z0-9_]*|<[^>]+>").unwrap());
static RE_ISSUE_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-zA-Z]{4,}").unwrap());

/// MTool 的 ManualTransFile.json：扁平的 `{原文: 译文}` 映射，可能带有 `_mtool_meta`。
#[derive(Debug, Clone, Default)]
pub struct MtoolDocument {
    /// 保持原有顺序的 (原文, 现有译文) 列表。
    pub entries: Vec<(String, String)>,
    pub meta: Option<Value>,
    pub unity_mode: bool,
}

impl MtoolDocument {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        let content = std::fs::read_to_string(path.as_ref())
            .map_err(|e| EngineError::config(format!("读取文件失败: {e}")))?;
        Self::from_json_str(&content)
    }

    pub fn from_json_str(content: &str) -> Result<Self, EngineError> {
        let value: Value = serde_json::from_str(content)
            .map_err(|e| EngineError::config(format!("不是有效的 JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| EngineError::config("JSON 顶层必须是对象（ManualTransFile.json 格式）"))?;

        let meta = obj.get("_mtool_meta").cloned();
        let mut entries = Vec::new();
        for (k, v) in obj {
            if k == "_mtool_meta" {
                continue;
            }
            if let Some(s) = v.as_str() {
                entries.push((k.clone(), s.to_string()));
            }
        }

        let mut unity_mode = meta
            .as_ref()
            .and_then(|m| m.get("engine"))
            .and_then(|e| e.as_str())
            .map(|e| e == "unity")
            .unwrap_or(false);
        if !unity_mode {
            let unity_hint = entries
                .iter()
                .filter(|(k, _)| {
                    k.starts_with("library/")
                        || k.starts_with("resources/")
                        || k.ends_with(".assets")
                        || k.ends_with(".resS")
                        || k.ends_with("unity_builtin_extra")
                })
                .count();
            if unity_hint >= 3 {
                unity_mode = true;
            }
            if !unity_mode {
                let utage_hint = entries
                    .iter()
                    .filter(|(k, _)| k.starts_with("Adv") || k.starts_with("Utage"))
                    .count();
                if utage_hint >= 20 {
                    unity_mode = true;
                }
            }
        }

        Ok(Self {
            entries,
            meta,
            unity_mode,
        })
    }

    pub fn total(&self) -> usize {
        self.entries.len()
    }

    /// 统计条目数、已翻译数、待翻译数、跳过数。
    pub fn summary(&self) -> DocumentSummary {
        let mut summary = DocumentSummary::default();
        for (src, tgt) in &self.entries {
            summary.total += 1;
            summary.chars += src.chars().count();
            if should_skip_translation(src, self.unity_mode) {
                summary.skipped += 1;
            } else if tgt.trim().is_empty() || src == tgt {
                summary.pending += 1;
            } else {
                summary.translated += 1;
            }
        }
        summary
    }

    /// 按 Python 版 `_save_output` 的约定写出译文：剔除跳过条目，保留 `_mtool_meta`。
    pub fn save(&self, path: impl AsRef<Path>, translated: &std::collections::HashMap<String, String>) -> Result<usize, EngineError> {
        let mut out = Map::new();
        let mut written = 0usize;
        for (k, _) in &self.entries {
            if should_skip_translation(k, self.unity_mode) {
                continue;
            }
            let value = translated.get(k).cloned().unwrap_or_else(|| k.clone());
            out.insert(k.clone(), Value::String(value));
            written += 1;
        }
        if let Some(meta) = &self.meta {
            out.insert("_mtool_meta".to_string(), meta.clone());
        }
        let text = serde_json::to_string_pretty(&Value::Object(out))
            .map_err(|e| EngineError::api(format!("序列化失败: {e}")))?;
        std::fs::write(path.as_ref(), text)
            .map_err(|e| EngineError::config(format!("写入输出文件失败: {e}")))?;
        Ok(written)
    }

    /// 检测「翻译不全」的条目：换行丢失、译文过短、错误/拒绝模式、占位符丢失、未翻译残留。
    pub fn detect_issues(&self, target_lang: &str) -> Vec<Issue> {
        let tgt_low = target_lang.to_lowercase();
        let tgt_prefix = tgt_low.split('-').next().unwrap_or("");
        let error_patterns = [
            "i'm sorry", "i cannot", "i can't", "无法翻译", "翻译失败", "sorry, i", "as an ai",
            "i don't understand", "[error]",
        ];
        let normal_keeps = [
            "hello", "world", "game", "player", "level", "quest", "item", "skill", "magic",
            "attack", "defense", "health", "mana", "gold", "experience", "boss", "enemy", "npc",
            "dialog", "menu", "option", "setting", "save", "load", "start", "pause", "quit", "yes", "no",
        ];

        let mut issues = Vec::new();
        for (source, target) in &self.entries {
            if source.trim().is_empty()
                || target.trim().is_empty()
                || source == target
                || should_skip_translation(source, self.unity_mode)
            {
                continue;
            }
            let mut reasons = Vec::new();
            let src_nl = source.matches('\n').count();
            let tgt_nl = target.matches('\n').count();
            if src_nl > 0 && tgt_nl == 0 {
                reasons.push(format!("换行丢失（原文{src_nl}个换行，译文0个）"));
            } else if src_nl > 0 && src_nl.abs_diff(tgt_nl) >= 2.max(src_nl / 2) {
                reasons.push(format!("换行数量异常（原文{src_nl}个，译文{tgt_nl}个）"));
            }
            let s_len = source.trim().chars().count();
            let t_len = target.trim().chars().count();
            if s_len > 10 {
                let ratio = t_len as f64 / s_len as f64;
                let min = if matches!(tgt_prefix, "zh" | "ja" | "ko") { 0.2 } else { 0.25 };
                if ratio < min {
                    reasons.push(format!("译文过短（长度比{ratio:.2}，可能内容丢失）"));
                }
            }
            let target_lower = target.to_lowercase();
            for pat in error_patterns {
                if target_lower.contains(pat) {
                    reasons.push(format!("包含错误/拒绝模式（{pat}）"));
                    break;
                }
            }
            for m in RE_ISSUE_PLACEHOLDER.find_iter(source) {
                if !target.contains(m.as_str()) {
                    reasons.push(format!("占位符丢失（{}）", m.as_str()));
                    break;
                }
            }
            if tgt_prefix == "zh" && s_len > 20 {
                let suspicious = RE_ISSUE_WORD
                    .find_iter(target)
                    .filter(|m| !normal_keeps.contains(&m.as_str().to_lowercase().as_str()))
                    .count();
                if suspicious >= 5 {
                    reasons.push(format!("大量未翻译英文残留（{suspicious}个可疑单词）"));
                }
            }
            if matches!(tgt_prefix, "zh") && s_len > 10 {
                let kana = |s: &str| {
                    s.chars()
                        .filter(|&c| matches!(c, '\u{3040}'..='\u{309f}' | '\u{30a0}'..='\u{30ff}'))
                        .count()
                };
                let jp_kana = kana(target);
                let src_jp = kana(source);
                if src_jp > 0 && jp_kana >= 3 {
                    reasons.push(format!("未翻译日语残留（译文中{jp_kana}个假名）"));
                } else if jp_kana >= 5 {
                    reasons.push(format!("疑似日语残留（译文中{jp_kana}个假名）"));
                }
            }
            if is_code_or_noise(source) {
                continue;
            }
            if !reasons.is_empty() {
                issues.push(Issue {
                    source: source.clone(),
                    target: target.clone(),
                    reason: reasons.join("；"),
                });
            }
        }
        issues
    }
}

#[derive(Debug, Clone, Default)]
pub struct DocumentSummary {
    pub total: usize,
    pub translated: usize,
    pub pending: usize,
    pub skipped: usize,
    pub chars: usize,
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub source: String,
    pub target: String,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_flat_manual_trans_file() {
        let doc = MtoolDocument::from_json_str(
            r#"{"こんにちは":"你好","さようなら":"","_mtool_meta":{"engine":"rpgmaker"}}"#,
        )
        .unwrap();
        assert_eq!(doc.total(), 2);
        assert!(!doc.unity_mode);
        let s = doc.summary();
        assert_eq!(s.translated, 1);
        assert_eq!(s.pending, 1);
    }

    #[test]
    fn detects_unity_meta() {
        let doc = MtoolDocument::from_json_str(r#"{"a":"b","_mtool_meta":{"engine":"unity"}}"#).unwrap();
        assert!(doc.unity_mode);
    }
}