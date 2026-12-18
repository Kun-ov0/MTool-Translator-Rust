//! 持久化翻译缓存：跨会话复用，减少重复 API 调用。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TranslationCache {
    #[serde(flatten)]
    pub entries: HashMap<String, String>,
    #[serde(skip)]
    pub dirty: usize,
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

pub fn cache_key(source: &str, target: &str, text: &str) -> String {
    format!("v2|{}|{}|{}", source, target, text)
}

/// 判断译文是否值得写入持久化缓存（失败回退原文 / prompt 泄漏 / 截断垃圾不入缓存）。
pub fn is_cacheable_result(text: &str, result: &str) -> bool {
    if result.trim().is_empty() {
        return false;
    }
    if result == text || result.trim() == text.trim() {
        return false;
    }
    for mark in [
        "请翻译以下文本", "只输出译文", "请逐条翻译以下文本", "【本句相关术语】", "【本批相关术语】",
        "【缓存规则】", "【当前任务语言方向】",
    ] {
        if result.contains(mark) {
            return false;
        }
    }
    if matches!(
        result.trim(),
        "「……" | "「……」" | "……" | "「" | "」" | "…"
    ) {
        return false;
    }
    true
}

impl TranslationCache {
    pub fn load(path: PathBuf) -> Self {
        let entries: HashMap<String, String> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // 清理历史污染条目
        let cleaned: HashMap<String, String> = entries
            .into_iter()
            .filter(|(k, v)| {
                let parts: Vec<&str> = k.splitn(4, '|').collect();
                if parts.len() == 4 {
                    is_cacheable_result(parts[3], v)
                } else {
                    true
                }
            })
            .collect();
        Self {
            entries: cleaned,
            dirty: 0,
            path: Some(path),
        }
    }

    pub fn get(&self, source: &str, target: &str, text: &str) -> Option<String> {
        self.entries.get(&cache_key(source, target, text)).cloned()
    }

    pub fn insert(&mut self, source: &str, target: &str, text: &str, result: &str) {
        if is_cacheable_result(text, result) {
            self.entries.insert(cache_key(source, target, text), result.to_string());
            self.dirty += 1;
            if self.dirty % 200 == 0 {
                self.save();
            }
        }
    }

    pub fn save(&self) {
        if self.dirty == 0 {
            return;
        }
        if let Some(path) = &self.path {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string(&self.entries) {
                let _ = std::fs::write(path, json);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}