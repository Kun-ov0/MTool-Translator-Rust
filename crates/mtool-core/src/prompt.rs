//! LLM 提示词与请求体辅助。

use crate::lang::lang_name;
use serde_json::{json, Map, Value};

pub const TRANSLATE_SYSTEM: &str = "你是专业的游戏本地化翻译引擎。

【任务】
将用户提供的原文准确翻译成指定目标语言。

【输出规则】
1. 只输出译文，不添加解释、注释、标题、引号或额外内容。
2. 忠实翻译，不拒绝、不删减、不擅自扩写。
3. 保持原文换行、特殊符号、标点和格式结构。

【格式保护】
1. 必须原样保留变量、占位符、控制码、HTML/XML标签、资源路径和代码标记。
2. 不得修改或翻译程序变量名、占位符名称、数字格式。
3. 同一任务中的专有名词和术语必须保持一致。

【本地化规则】
1. 对话自然、符合目标语言习惯。
2. 游戏UI应简洁、明确。
3. 人名、地名、技能名、道具名等应遵循固定术语表。
4. 除非原文明确表达，否则不要自行增加语气、信息或背景。";

pub const BATCH_LEADIN: &str =
    "请逐条翻译以下文本，严格按编号输出，每条一行，格式为：编号. 译文。不要解释，不要添加额外内容。";
pub const SINGLE_LEADIN: &str = "请翻译以下文本，只输出译文，不要解释，不要添加额外内容。";

// DeepSeek / TokenHub Prompt Cache 优化：固定前缀尽可能长期不变；语言方向和当前文本放到后部。
pub const CACHE_PREFIX_MARK: &str = "MTool-CachePrefix-v2";
/// DeepSeek 上下文硬盘缓存以 64 tokens 为一个存储单元。
pub const CACHE_BLOCK_TOKENS: usize = 64;
pub const CACHE_ALIGN_MARK: &str = "\n\n【忽略·缓存对齐】";
/// 填充轮转字符池：字符互不相同，避免被 BPE 合并成单 token。
pub const CACHE_ALIGN_POOL: &str =
    "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥金木水火土";

/// 构造尽可能短且稳定的公共前缀；术语表绝不放进这里。
pub fn cache_static_prefix() -> String {
    format!(
        "{}\n\n{}\n\n【缓存规则】以上说明在本次任务内保持不变；变化内容统一放到后续消息。",
        CACHE_PREFIX_MARK,
        TRANSLATE_SYSTEM.trim()
    )
}

/// OpenAI 兼容引擎的 system 内容 = 固定前缀 + 语言方向，同一任务内逐字节稳定。
pub fn cache_system_content(source: &str, target: &str) -> String {
    format!(
        "{}\n\n【当前任务语言方向】源语言：{}；目标语言：{}",
        cache_static_prefix(),
        lang_name(source),
        lang_name(target)
    )
}

pub fn normalize_base(base: &str) -> String {
    let b = base.trim().trim_end_matches('/');
    if b.is_empty() {
        "https://api.openai.com/v1".to_string()
    } else {
        b.to_string()
    }
}

/// system 内容 = 固定前缀 + 语言方向，保证同一任务内逐字节稳定（有利于前缀缓存）。
pub fn system_content(source: &str, target: &str) -> String {
    format!(
        "{}\n\n【当前任务语言方向】源语言：{}；目标语言：{}",
        TRANSLATE_SYSTEM,
        lang_name(source),
        lang_name(target)
    )
}

pub fn chat_completions_url(base_url: &str) -> String {
    format!("{}/chat/completions", normalize_base(base_url))
}

/// 构造翻译消息列表（可指定 system 与固定指令文本，并控制是否注入滚动上下文）。
pub fn build_single_messages_full(
    text: &str,
    source: &str,
    target: &str,
    glossary: Option<&str>,
    context: &[(String, String)],
    system: &str,
    leadin: &str,
    include_context: bool,
) -> Vec<Value> {
    let mut messages = vec![
        json!({"role": "system", "content": system}),
        // 固定指令必须排在术语块之前：术语块每句都变，夹在中间会把指令挤出可缓存区。
        json!({"role": "user", "content": leadin}),
    ];
    if let Some(g) = glossary {
        if !g.trim().is_empty() {
            messages.push(json!({"role": "user", "content": format!("【本句相关术语】\n{}", g)}));
        }
    }
    if include_context {
        let src_name = lang_name(source);
        let tgt_name = lang_name(target);
        for (orig, trans) in context.iter().rev().take(3).rev() {
            messages.push(json!({"role": "user", "content": format!("将以下{}文本翻译成{}：{}", src_name, tgt_name, orig)}));
            messages.push(json!({"role": "assistant", "content": trans}));
        }
    }
    messages.push(json!({"role": "user", "content": text}));
    messages
}

/// 批量翻译消息（可指定 system 与固定指令文本）。
pub fn build_batch_messages_full(
    texts: &[String],
    source: &str,
    target: &str,
    glossary: Option<&str>,
    system: &str,
    leadin: &str,
) -> Vec<Value> {
    let _ = (source, target);
    let mut messages = vec![
        json!({"role": "system", "content": system}),
        json!({"role": "user", "content": leadin}),
    ];
    if let Some(g) = glossary {
        if !g.trim().is_empty() {
            messages.push(json!({"role": "user", "content": format!("【本批相关术语】\n{}", g)}));
        }
    }
    let numbered = texts
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{}. {}", i + 1, t))
        .collect::<Vec<_>>()
        .join("\n");
    messages.push(json!({"role": "user", "content": numbered}));
    messages
}

/// 兼容旧调用：构造翻译消息列表（默认 system/leadin + 滚动上下文）。
pub fn build_single_messages(
    text: &str,
    source: &str,
    target: &str,
    glossary: Option<&str>,
    context: &[(String, String)],
) -> Vec<Value> {
    build_single_messages_full(
        text,
        source,
        target,
        glossary,
        context,
        &system_content(source, target),
        SINGLE_LEADIN,
        true,
    )
}

/// 兼容旧调用：批量消息（默认 system/leadin）。
pub fn build_batch_messages(
    texts: &[String],
    source: &str,
    target: &str,
    glossary: Option<&str>,
) -> Vec<Value> {
    build_batch_messages_full(
        texts,
        source,
        target,
        glossary,
        &system_content(source, target),
        BATCH_LEADIN,
    )
}

/// 按厂商生成关闭思考模式的请求体字段（模型名优先，Base URL 兜底）。
pub fn no_think_fields(model: &str, base_url: &str) -> Map<String, Value> {
    let model = model.to_lowercase();
    let base = normalize_base(base_url).to_lowercase();
    let mut fields = Map::new();

    if (model.contains("deepseek") || base.contains("deepseek"))
        && (model.contains("reasoner") || model.ends_with("-r1") || model.contains("-r1-"))
    {
        return fields;
    }

    let is_glm = model.contains("glm-") || model.starts_with("glm") || base.contains("bigmodel.cn") || base.contains("z.ai");
    if is_glm {
        fields.insert("thinking".into(), json!({"type": "disabled"}));
    }
    let is_qwen = model.contains("qwen") || base.contains("dashscope") || base.contains("bailian") || base.contains("modelscope");
    if is_qwen {
        fields.insert("enable_thinking".into(), json!(false));
    }
    if model.contains("kimi") || base.contains("moonshot") {
        fields.insert("enable_thinking".into(), json!(false));
    }
    if model.contains("minimax") || base.contains("minimaxi") {
        fields.insert("thinking".into(), json!({"type": "disabled"}));
    }
    if (model.contains("deepseek") || base.contains("deepseek")) && !fields.contains_key("thinking") {
        fields.insert("thinking".into(), json!({"type": "disabled"}));
    }
    if is_qwen && (base.contains("localhost") || base.contains("127.0.0.1") || base.contains(":8000")) {
        fields.insert("chat_template_kwargs".into(), json!({"enable_thinking": false}));
    }
    fields
}