//! 语言代码与名称。

use serde::{Deserialize, Serialize};

/// (显示名, 代码)
pub const LANGUAGES: &[(&str, &str)] = &[
    ("自动检测", "auto"),
    ("中文(简体)", "zh-CN"),
    ("中文(繁体)", "zh-TW"),
    ("英语", "en"),
    ("日语", "ja"),
    ("韩语", "ko"),
    ("法语", "fr"),
    ("德语", "de"),
    ("西班牙语", "es"),
    ("葡萄牙语", "pt"),
    ("俄语", "ru"),
    ("意大利语", "it"),
    ("阿拉伯语", "ar"),
    ("泰语", "th"),
    ("越南语", "vi"),
    ("荷兰语", "nl"),
    ("波兰语", "pl"),
    ("瑞典语", "sv"),
];

pub fn lang_name(code: &str) -> &str {
    match code {
        "auto" => "自动检测",
        "zh-CN" => "简体中文",
        "zh-TW" => "繁体中文",
        "en" => "英语",
        "ja" => "日语",
        "ko" => "韩语",
        "fr" => "法语",
        "de" => "德语",
        "es" => "西班牙语",
        "pt" => "葡萄牙语",
        "ru" => "俄语",
        "it" => "意大利语",
        "ar" => "阿拉伯语",
        "th" => "泰语",
        "vi" => "越南语",
        "nl" => "荷兰语",
        "pl" => "波兰语",
        "sv" => "瑞典语",
        other => other,
    }
}

/// 把界面上的显示名（如 "中文(简体)"）或代码转换为标准代码。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanguagePair {
    pub source: String,
    pub target: String,
}

pub fn code_from_label(label: &str) -> String {
    LANGUAGES
        .iter()
        .find(|(name, _)| *name == label)
        .map(|(_, code)| (*code).to_string())
        .unwrap_or_else(|| label.to_string())
}

pub fn label_from_code(code: &str) -> String {
    LANGUAGES
        .iter()
        .find(|(_, c)| *c == code)
        .map(|(name, _)| (*name).to_string())
        .unwrap_or_else(|| code.to_string())
}