//! 占位符保护/还原与「无需翻译」跳过规则。
//!
//! 对应原 Python 版的 `_protect_text`、`_restore_text`、`_is_code_or_noise`、
//! `_should_skip_translation`。

use regex::{Regex, RegexBuilder};
use std::sync::LazyLock;

/// 默认占位符保护正则（兼容 `{name}`、`%s`、`$var`、`<tag>`、`[name]`、
/// `\V[n]`、`%name%`、`[[key]]`）。
pub const DEFAULT_PROTECT_PATTERN: &str = r"\{[^}]+\}|%[sdif]|\$[a-zA-Z_][a-zA-Z0-9_]*|<[^>]+>|\[[a-zA-Z_][a-zA-Z0-9_]*\]|\\[VvNnIiCc]\s*\[\d+\]|%[a-zA-Z_][a-zA-Z0-9_]*%|\[\[[^\]]+\]\]";

const NL_MARKER_RE: &str = r"〔(?:NL|PHX)\d+〕";

// 热路径静态正则：避免在逐条筛选 4 万+ 文本时反复编译正则。
static RE_NL_MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(NL_MARKER_RE).unwrap());
static RE_LEFTOVER_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[〔\[【]?(?:NL|PHX)\d+[〕\]】]?").unwrap());
static RE_LEFTOVER_NL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[〔\[【]NL\d+[〕\]】]").unwrap());
static RE_CSS_RULE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[.#\w\-\[][^{}]*\{[^{}]*:[^{}]*\}").unwrap());
static RE_ID_SELECTOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[.#][\w-]+$").unwrap());
static RE_BRACKET_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[[\w-]+(=[\w'"]+)?\]"#).unwrap());
static RE_SNAKE_OR_CAMEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\w+_\w+|[a-z][A-Z]\w*").unwrap());
static RE_THREE_LOWER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-z]{3,}").unwrap());
static RE_CTRL_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9 /]*$").unwrap());
static RE_THREE_LETTERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z]{3,}").unwrap());
static RE_NUM_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,3}\s*[:：．.、]\s*\S").unwrap());
static RE_FILE_EXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\.(png|jpg|jpeg|gif|bmp|webp|svg|ico|mp3|wav|ogg|flac|aac|mp4|avi|mkv|mov|wmv|flv|json|xml|txt|csv|py|lua|js|ts|html|css|php|java|c|cpp|h|hpp|cs|go|rs|rb|pl|sh|bat|ps1|exe|dll|so|dylib|bin|dat|db|sqlite|zip|rar|7z|tar|gz|bz2|xz|pdf|doc|docx|xls|xlsx|ppt|pptx|odt|ods|odp|epub|mobi|azw3|ttf|otf|woff|woff2|eot)$")
        .unwrap()
});
static RE_BRACE_PH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^}]*\}").unwrap());
static RE_PERCENT_PH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"%[sdif]").unwrap());
static RE_DOLLAR_PH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$[a-zA-Z_]").unwrap());
static RE_ALL_PH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[^}]*\}|%[sdif][a-zA-Z_]*|\$[a-zA-Z_]+").unwrap());
static RE_WRAPPED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[({<\[%$][^)}>\]]*[)}>\]%]$").unwrap());
static RE_IDENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_]*$").unwrap());
static RE_UPPER_ABBR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z]{1,6}\d{0,4}$").unwrap());
static RE_KANA_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\u{3040}-\u{30ff}]{2,}").unwrap());
static RE_PAREN_NUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[（(]\d+[a-zA-Z]*[)）]").unwrap());

#[derive(Debug, Clone)]
pub struct Protection {
    pub text: String,
    /// (标记, 原文片段)
    pub mapping: Vec<(String, String)>,
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || !haystack.to_lowercase().contains(&needle.to_lowercase()) {
        return haystack.to_string();
    }
    match RegexBuilder::new(&regex::escape(needle))
        .case_insensitive(true)
        .build()
    {
        Ok(re) => re.replace_all(haystack, replacement).into_owned(),
        Err(_) => haystack.replace(needle, replacement),
    }
}

fn alt_forms(marker: &str) -> Vec<String> {
    let mut forms = Vec::new();
    let en = marker.replace('〔', "[").replace('〕', "]");
    if en != marker {
        forms.push(en);
    }
    let jp = marker.replace('〔', "【").replace('〕', "】");
    if jp != marker {
        forms.push(jp);
    }
    forms
}

/// 保护换行符和占位符，用中文方括号标记替换，降低被翻译引擎破坏的概率。
pub fn protect_text(text: &str, protect_placeholders: bool, pattern: &str) -> Protection {
    let mut mapping: Vec<(String, String)> = Vec::new();
    let mut working = text.to_string();

    // 0. 原文中本身就包含 〔NL0〕 之类的字样时，先用独立的字面标记保护。
    if RE_NL_MARKER.is_match(&working) {
        let mut lit_count = 0usize;
        working = RE_NL_MARKER
            .replace_all(&working, |caps: &regex::Captures| {
                let marker = format!("⟦LIT{}⟧", lit_count);
                lit_count += 1;
                mapping.push((marker.clone(), caps[0].to_string()));
                marker
            })
            .into_owned();
    }

    // 1. 统一换行符并替换为 〔NL{n}〕。
    let normalized = working.replace("\r\n", "\n").replace('\r', "\n");
    let mut nl_count = 0usize;
    let mut out = String::with_capacity(normalized.len() + 16);
    for ch in normalized.chars() {
        if ch == '\n' {
            let marker = format!("〔NL{}〕", nl_count);
            nl_count += 1;
            mapping.push((marker.clone(), "\n".to_string()));
            out.push_str(&marker);
        } else {
            out.push(ch);
        }
    }
    working = out;

    if !protect_placeholders {
        return Protection {
            text: working,
            mapping,
        };
    }

    // 2. 占位符保护。
    let Ok(re) = Regex::new(pattern) else {
        return Protection {
            text: working,
            mapping,
        };
    };
    let mut result = String::with_capacity(working.len());
    let mut last_end = 0usize;
    let mut ph_count = 0usize;
    for m in re.find_iter(&working) {
        result.push_str(&working[last_end..m.start()]);
        let marker = format!("〔PHX{}〕", ph_count);
        ph_count += 1;
        result.push_str(&marker);
        mapping.push((marker, m.as_str().to_string()));
        last_end = m.end();
    }
    result.push_str(&working[last_end..]);

    Protection {
        text: result,
        mapping,
    }
}

/// 将译文中的标记还原为原始占位符，并做缺失换行兜底。
pub fn restore_text(text: &str, mapping: &[(String, String)]) -> String {
    if mapping.is_empty() {
        return text.to_string();
    }
    let lit: Vec<&(String, String)> = mapping.iter().filter(|(m, _)| m.starts_with("⟦LIT")).collect();
    let normal: Vec<&(String, String)> = mapping.iter().filter(|(m, _)| !m.starts_with("⟦LIT")).collect();

    let mut result = text.to_string();
    for (marker, original) in &normal {
        if result.contains(marker.as_str()) {
            result = result.replace(marker.as_str(), original);
        }
        result = replace_ci(&result, marker, original);
        for alt in alt_forms(marker) {
            if result.contains(&alt) {
                result = result.replace(&alt, original);
            }
            result = replace_ci(&result, &alt, original);
        }
    }

    // 验证 1：仍有残留标记时按各种括号形式兜底。
    if RE_LEFTOVER_MARKER.is_match(&result) {
        for (marker, original) in &normal {
            let mut forms = vec![marker.clone()];
            forms.extend(alt_forms(marker));
            for form in forms {
                if result.contains(&form) {
                    result = result.replace(&form, original);
                }
                result = replace_ci(&result, &form, original);
            }
        }
    }

    // 验证 2：换行标记被模型丢弃时补回缺失的换行。
    if !RE_LEFTOVER_NL.is_match(&result) {
        let expected_nl = normal.iter().filter(|(_, orig)| orig == "\n").count();
        let actual_nl = result.matches('\n').count();
        if expected_nl > 0 && actual_nl < expected_nl {
            for _ in 0..(expected_nl - actual_nl) {
                result.push('\n');
            }
        }
    }

    // 字面标记最后还原。
    for (marker, original) in &lit {
        result = result.replace(marker.as_str(), original);
        result = replace_ci(&result, marker, original);
    }

    result
}

fn has_cjk(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}')
}
fn has_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{309f}' | '\u{30a0}'..='\u{30ff}')
}
fn has_hangul(c: char) -> bool {
    matches!(c, '\u{ac00}'..='\u{d7af}')
}
fn has_cjk_or_kana(c: char) -> bool {
    has_cjk(c) || has_kana(c)
}

/// 判断是否为代码 / 样式 / 着色器 / 乱码等非自然语言文本。
pub fn is_code_or_noise(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let chars: Vec<char> = t.chars().collect();
    let has_cjk_any = chars.iter().any(|&c| has_cjk_or_kana(c));
    if chars.len() <= 1 && !has_cjk_any {
        return true;
    }
    let low: String = t.chars().take(400).collect();
    let shader_kws = [
        "vec2 ", "vec3 ", "vec4 ", "mat2 ", "mat3 ", "mat4 ", "uniform ", "attribute ", "varying ",
        "#ifdef", "#ifndef", "#if ", "#endif", "#define", "#include", "void main", "texture2D",
        "textureCube", "textureLod", "gl_", "float4", "half4", "sampler", "morphTarget",
        "bindMatrix", "envMap", "USE_", "perturbNormal",
    ];
    if shader_kws.iter().any(|kw| t.contains(kw) || low.contains(kw)) {
        return true;
    }
    let web_kws = [
        "<script", "</div", "</span", "<img", "onclick=", "style=\"", "!important",
        "querySelector", "getElementById", "addEventListener", "function(", "typeof ",
        "data-src", "data-event", ":not(", ":last-child", ":first-child",
        "getBoundingClientRect", ".jpg", ".png", ".ogg", ".wav", ".webm",
    ];
    if web_kws.iter().any(|kw| t.contains(kw) || low.contains(kw)) {
        return true;
    }
    if RE_CSS_RULE.is_match(t) {
        return true;
    }
    if !has_cjk_any {
        if RE_ID_SELECTOR.is_match(t) {
            return true;
        }
        if RE_BRACKET_TAG.is_match(t) {
            return true;
        }
        if RE_SNAKE_OR_CAMEL.is_match(t) {
            return true;
        }
        let sym = t.chars().filter(|c| "{}();=<>+*/|&[]:#,".contains(*c)).count();
        let letters = t.chars().filter(|c| c.is_alphabetic()).count();
        let threshold = ((t.chars().count() as f64) * 0.12) as usize;
        if letters >= 3 && sym >= threshold.max(3) {
            return true;
        }
    }
    let weird = t
        .chars()
        .filter(|&c| {
            matches!(c, '\u{0100}'..='\u{024f}' | '\u{0370}'..='\u{04ff}' | '\u{1d00}'..='\u{1d7f}' | '\u{2c60}'..='\u{2c7f}')
        })
        .count();
    weird >= 1
}

/// 判断文本是否不需要翻译（纯数字、URL、路径、邮箱、占位符等）。
/// 保守策略：只跳过明显无需翻译的，短英文单词不跳过。
pub fn should_skip_translation(text: &str, unity_mode: bool) -> bool {
    if text.trim().is_empty() {
        return true;
    }
    let t = text.trim();
    let t_lower = t.to_lowercase();
    let char_len = t.chars().count();
    let has_cjk_kana = t.chars().any(has_cjk_or_kana);
    let has_any_cjk = t.chars().any(|c| has_cjk_or_kana(c) || has_hangul(c));

    if unity_mode {
        if t.contains('\t') {
            return true;
        }
        if t.chars().any(has_hangul) {
            return true;
        }
        if !has_cjk_kana
            && !t.contains(' ')
            && t.chars().any(|c| "?@#$%^&*()[]{}<>~|;,_:.`\\+-/".contains(c))
        {
            return true;
        }
        if !has_cjk_kana && !t.contains(' ') {
            let has_three_lower = RE_THREE_LOWER.is_match(t);
            if !has_three_lower {
                return true;
            }
            if t.chars().any(|c| !c.is_ascii()) {
                return true;
            }
            if char_len <= 16
                && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || "_-.".contains(c))
            {
                return true;
            }
        }
        if !has_cjk_kana {
            let prefixes = [
                "library/", "resources/", "assets/", "streamingassets/", "hidden/", "legacy ",
                "legacy shaders/", "standard", "autodesk ", "gui/", "particles/", "nature/",
                "mobile/", "unlit/", "ui/", "sprites/", "fx/", "skybox/", "default-pbr/", "unity",
                "unityengine",
            ];
            if prefixes.iter().any(|p| t_lower.starts_with(p)) {
                return true;
            }
            if RE_CTRL_LABEL.is_match(&t_lower)
                && char_len <= 25
                && t_lower.split_whitespace().any(|w| {
                    matches!(
                        w,
                        "mouse" | "joystick" | "button" | "left" | "right" | "ctrl" | "alt" | "shift"
                            | "raycast" | "vertical" | "horizontal" | "scrollwheel" | "axis" | "ignore"
                    )
                })
            {
                return true;
            }
            if t.contains('\\') || (t.contains('#') && t.matches(' ').count() * 5 >= char_len) {
                return true;
            }
            if t.chars().all(|c| c.is_ascii())
                && char_len <= 8
                && !RE_THREE_LETTERS.is_match(t)
                && t.chars().any(|c| !c.is_ascii_alphanumeric() && c != ' ')
            {
                return true;
            }
        }
    }

    // 0. 短中文/日文乱码
    let cjk_count = t.chars().filter(|&c| has_cjk_or_kana(c)).count();
    let symbol_chars = "?@#$%^&*()[]{}<>~|;,_:.`\\+-/";
    if cjk_count <= 2
        && char_len <= 20
        && (t.chars().any(|c| symbol_chars.contains(c))
            || t.chars().any(|c| !c.is_ascii() && !has_cjk_or_kana(c)))
    {
        let pure_jp = t.chars().all(|c| {
            has_cjk_or_kana(c)
                || matches!(c, '\u{3000}'..='\u{303f}' | '\u{ff01}'..='\u{ff5e}' | '\u{2010}'..='\u{2015}' | '\u{2026}' | '\u{30fb}' | ' ')
        });
        if !(cjk_count > 0 && pure_jp) {
            return true;
        }
    }

    // 1. 路径 / 分类标签
    if t.contains('/') && !t.contains(' ') && (!has_any_cjk || char_len <= 40) {
        return true;
    }
    // 1b. 编号 + 冒号标签
    if RE_NUM_LABEL.is_match(t) && char_len <= 30 {
        return true;
    }
    // 1c. 常见文件扩展名
    if RE_FILE_EXT.is_match(&t_lower) {
        return true;
    }
    // 2. URL
    if t.contains("://") || t.starts_with("www.") {
        return true;
    }
    // 3. 邮箱
    if t.contains('@') && t.contains('.') && !t.contains(' ') {
        return true;
    }
    // 4. 纯数字 / 坐标 / 十六进制
    if !t.chars().any(|c| c.is_ascii_alphabetic() || has_cjk_or_kana(c) || has_hangul(c)) {
        return true;
    }
    if char_len > 15 && t.chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    if char_len > 15 && t.chars().all(|c| c.is_ascii_hexdigit() || c == 'h') {
        return true;
    }
    // 5. 纯占位符模板
    if t.contains("PHX") {
        return true;
    }
    let has_ph = RE_BRACE_PH.is_match(t) || RE_PERCENT_PH.is_match(t) || RE_DOLLAR_PH.is_match(t);
    if has_ph {
        let left = RE_ALL_PH.replace_all(t, "").trim().to_string();
        if left.is_empty()
            || !left
                .chars()
                .any(|c| c.is_ascii_alphabetic() || has_cjk_or_kana(c) || has_hangul(c))
        {
            return true;
        }
    }
    if RE_WRAPPED.is_match(t) {
        return true;
    }
    // 7. 代码标识符 / 变量名
    if !has_any_cjk
        && RE_IDENT.is_match(t)
        && (t.contains('_')
            || t.chars().skip(1).any(|c| c.is_ascii_uppercase()))
    {
        return true;
    }
    // 8. 全大写缩写 + 数字
    if !t.chars().any(|c| c.is_ascii_lowercase() || has_cjk_or_kana(c) || has_hangul(c))
        && RE_UPPER_ABBR.is_match(t)
    {
        return true;
    }
    // 9. 特殊符号开头的短标签
    if char_len <= 12
        && t.chars().next().map(|c| "※★◆○●◎×☆♯♭♪→←↑↓＋+".contains(c)).unwrap_or(false)
        && !t.chars().any(has_kana)
    {
        return true;
    }
    // 10. 汉字 + 单个片假名结尾的短词
    if char_len <= 6 && t.chars().any(has_cjk) {
        let kana: Vec<char> = t.chars().filter(|&c| has_kana(c)).collect();
        if kana.len() == 1 && t.ends_with(kana[0]) && matches!(kana[0], '\u{30a0}'..='\u{30ff}') {
            return true;
        }
    }
    // 11. 日文引号包裹且无假名的短词
    if char_len <= 12 && t.starts_with('「') && !t.chars().any(has_kana) {
        return true;
    }
    // 12. 状态增减 / 数值标签
    if char_len <= 15
        && !RE_KANA_RUN.is_match(t)
        && (t.contains('+') || RE_PAREN_NUM.is_match(t))
    {
        return true;
    }
    false
}

/// MyMemory 等不支持 auto 的接口使用的简易语言检测。
pub fn detect_lang(text: &str) -> &'static str {
    if text.chars().any(has_kana) {
        "ja"
    } else if text.chars().any(has_hangul) {
        "ko"
    } else if text.chars().any(has_cjk) {
        "zh-CN"
    } else if text.chars().any(|c| matches!(c, '\u{0e00}'..='\u{0e7f}')) {
        "th"
    } else if text.chars().any(|c| matches!(c, '\u{0600}'..='\u{06ff}')) {
        "ar"
    } else if text.chars().any(|c| matches!(c, '\u{0400}'..='\u{04ff}')) {
        "ru"
    } else {
        "en"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protect_and_restore_roundtrip() {
        let src = "Hello {name},\nWelcome to %s!";
        let p = protect_text(src, true, DEFAULT_PROTECT_PATTERN);
        assert!(p.text.contains("〔NL0〕"));
        assert!(p.text.contains("〔PHX0〕"));
        // 模拟 LLM 修改了括号形式
        let fake = p.text.replace('〔', "[").replace('〕', "]");
        let restored = restore_text(&fake, &p.mapping);
        assert!(restored.contains("{name}"));
        assert!(restored.contains("%s"));
        assert!(restored.contains('\n'));
    }

    #[test]
    fn restore_adds_missing_newline() {
        let p = protect_text("a\nb", true, DEFAULT_PROTECT_PATTERN);
        let restored = restore_text("A B", &p.mapping);
        assert!(restored.ends_with('\n'));
    }

    #[test]
    fn skip_rules_basic() {
        assert!(should_skip_translation("12345", false));
        assert!(should_skip_translation("https://example.com", false));
        assert!(should_skip_translation("assets/text/foo.png", false));
        assert!(should_skip_translation("{name}", false));
        assert!(should_skip_translation("Toradora_SaveCommand", false));
        assert!(!should_skip_translation("こんにちは、世界！", false));
        assert!(!should_skip_translation("Hello {name}, welcome back", false));
    }

    #[test]
    fn code_or_noise_detects_shader() {
        assert!(is_code_or_noise("vec3 position = vec3(1.0);"));
        assert!(!is_code_or_noise("这是一段正常的中文对话。"));
    }
}

