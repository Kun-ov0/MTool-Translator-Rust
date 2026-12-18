//! 文本质量过滤、编码识别与译文表读取（移植自原 Python 插件公共能力）。

use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

pub static RE_ASCII_IDENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]{0,31}$").unwrap());
pub static RE_SHORT_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^\s。、！？!?.,…「」『』【】()（）\-]{1,8}$").unwrap());
pub static RE_NL_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[〔\[]\s*NL\s*[A-Za-z0-9]+\s*[\]〕]").unwrap());

/// 是否为纯 ASCII 标识符（存档键 / 序列化属性名等，不应回填）。
pub fn is_ascii_identifier(s: &str) -> bool {
    RE_ASCII_IDENT.is_match(s)
}

/// 短词保护：≤8 字符且不含句读/空白，可能是对象名或查找键。
pub fn is_short_word(s: &str) -> bool {
    RE_SHORT_WORD.is_match(s.trim())
}

pub fn is_ascii_only(s: &str) -> bool {
    s.is_ascii()
}

pub fn has_kana(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{3040}'..='\u{30ff}').contains(&c)
            || ('\u{ff66}'..='\u{ff9f}').contains(&c)
            || matches!(c, '々' | '〆' | '゛' | '゜' | 'ゝ' | 'ゞ' | 'ー')
    })
}

/// 清理翻译表中的换行占位标记（〔NL0〕 / [NL0] → `\n`）。
pub fn sanitize_translations(obj: &mut serde_json::Map<String, Value>) {
    for (_, v) in obj.iter_mut() {
        if let Value::String(s) = v {
            if RE_NL_MARKER.is_match(s) {
                *s = RE_NL_MARKER.replace_all(s, "\n").into_owned();
            }
        }
    }
}

/// 加载翻译表 JSON：支持 `{原文: 译文}`，也支持 MTool/GameLocalization 的对象值。
pub fn load_translations(path: &Path) -> Result<serde_json::Map<String, Value>, String> {
    let raw = std::fs::read(path).map_err(|e| format!("读取翻译文件失败 {}: {e}", path.display()))?;
    let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
    let v: Value = serde_json::from_slice(raw)
        .map_err(|e| format!("解析翻译 JSON 失败 {}: {e}", path.display()))?;
    let mut map = match v {
        Value::Object(m) => m,
        _ => return Err("翻译 JSON 顶层必须是对象".into()),
    };
    sanitize_translations(&mut map);
    Ok(map)
}

/// 取某条原文对应的译文（兼容 `{ "原文": "译文" }` 与 `{ "原文": {"translation": "..."} }`）。
pub fn translation_for<'a>(trans: &'a serde_json::Map<String, Value>, source: &str) -> Option<&'a str> {
    match trans.get(source)? {
        Value::String(s) => Some(s.as_str()),
        Value::Object(m) => m
            .get("translation")
            .or_else(|| m.get("译文"))
            .or_else(|| m.get("translatedText"))
            .or_else(|| m.get("text"))
            .and_then(|v| v.as_str()),
        _ => None,
    }
}

/// 把若干字节按常见编码解码成字符串：UTF-8(BOM) / UTF-16 / UTF-8 / GBK / Shift_JIS / EUC-JP / Big5。
pub fn decode_bytes(raw: &[u8]) -> Option<(String, &'static str)> {
    if raw.starts_with(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8(raw[3..].to_vec())
            .ok()
            .map(|s| (s, "utf-8"));
    }
    if raw.starts_with(&[0xff, 0xfe]) {
        let d = decode_utf16(&raw[2..], true);
        return Some((d, "utf-16-le"));
    }
    if raw.starts_with(&[0xfe, 0xff]) {
        let d = decode_utf16(&raw[2..], false);
        return Some((d, "utf-16-be"));
    }
    if let Ok(s) = std::str::from_utf8(raw) {
        return Some((s.to_string(), "utf-8"));
    }
    let zero_count = raw.iter().filter(|&&b| b == 0).count();
    if raw.len() % 2 == 0 && zero_count >= (raw.len() / 8).max(4) {
        let le = decode_utf16(raw, true);
        let be = decode_utf16(raw, false);
        if le.chars().filter(|c| *c == '\u{fffd}').count() == 0 && le.chars().count() > 4 {
            return Some((le, "utf-16-le"));
        }
        if be.chars().filter(|c| *c == '\u{fffd}').count() == 0 && be.chars().count() > 4 {
            return Some((be, "utf-16-be"));
        }
    }
    for (enc, name) in [
        (encoding_rs::GBK, "gbk"),
        (encoding_rs::SHIFT_JIS, "shift_jis"),
        (encoding_rs::EUC_JP, "euc-jp"),
        (encoding_rs::BIG5, "big5"),
    ] {
        let (cow, _, had_errors) = enc.decode(raw);
        if !had_errors {
            return Some((cow.into_owned(), name));
        }
    }
    None
}

pub fn decode_utf16(bytes: &[u8], little: bool) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        units.push(if little {
            u16::from_le_bytes([chunk[0], chunk[1]])
        } else {
            u16::from_be_bytes([chunk[0], chunk[1]])
        });
    }
    String::from_utf16_lossy(&units)
}

pub fn encode_utf16_bytes(s: &str, little: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for u in s.encode_utf16() {
        out.extend_from_slice(&if little { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    out
}

/// 判断字符串是否像“可打印文本”。
pub fn textish(t: &str) -> bool {
    let cleaned: String = t
        .chars()
        .filter(|c| !matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{00ad}'))
        .collect();
    if cleaned.is_empty() {
        return false;
    }
    let total = cleaned.chars().count().max(1) as f32;
    let printable = cleaned
        .chars()
        .filter(|c| c.is_control() == false || matches!(c, '\r' | '\n' | '\t'))
        .count() as f32;
    printable / total >= 0.92
}

/// 文本质量过滤（严格 / 标准 / 激进）。
pub struct TextQualityFilter;

impl TextQualityFilter {
    pub fn accept(text: &str, mode: &str) -> (bool, i32, Vec<&'static str>) {
        let (score, reasons) = Self::score(text);
        let threshold = match mode {
            "严格" | "strict" => 78,
            "激进" | "aggressive" => 48,
            _ => 62,
        };
        let hard = ["空文本", "控制字符", "路径/URL", "Unity资源路径", "Hash", "非字符串"];
        if reasons.iter().any(|r| hard.contains(r)) {
            return (false, score, reasons);
        }
        (score >= threshold, score, reasons)
    }

    pub fn score(text: &str) -> (i32, Vec<&'static str>) {
        let t = text.trim();
        if t.is_empty() {
            return (0, vec!["空文本"]);
        }
        let mut score: i32 = 100;
        let mut reasons: Vec<&'static str> = Vec::new();
        let chars: Vec<char> = t.chars().collect();
        let n = chars.len().max(1);
        let cjk = chars.iter().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(*c)).count();
        let kana = chars.iter().filter(|c| ('\u{3040}'..='\u{30ff}').contains(*c)).count();
        let hangul = chars.iter().filter(|c| ('\u{ac00}'..='\u{d7af}').contains(*c)).count();
        let letters = chars.iter().filter(|c| c.is_ascii_alphabetic()).count();
        let digits = chars.iter().filter(|c| c.is_ascii_digit()).count();
        let bad = chars.iter().any(|c| {
            let u = *c as u32;
            (u <= 0x08) || (0x0b..=0x0c).contains(&u) || (0x0e..=0x1f).contains(&u) || u == 0x7f
        });
        if bad {
            return (0, vec!["控制字符"]);
        }
        let punct = chars
            .iter()
            .filter(|c| {
                let c = **c;
                !c.is_whitespace()
                    && !c.is_ascii_alphanumeric()
                    && c != '_'
                    && !('\u{4e00}'..='\u{9fff}').contains(&c)
                    && !('\u{3040}'..='\u{30ff}').contains(&c)
                    && !('\u{ac00}'..='\u{d7af}').contains(&c)
                    && !('\u{00c0}'..='\u{024f}').contains(&c)
            })
            .count();
        let low = t.to_ascii_lowercase();
        if low.starts_with("http://")
            || low.starts_with("https://")
            || low.starts_with("ftp://")
            || low.starts_with("www.")
            || (t.len() >= 3 && t.as_bytes()[0].is_ascii_alphabetic() && t.as_bytes()[1] == b':' && matches!(t.as_bytes()[2], b'\\' | b'/'))
        {
            return (2, vec!["路径/URL"]);
        }
        if ["assets/", "assets\\", "packages/", "packages\\", "streamingassets/", "streamingassets\\", "resources/", "resources\\"]
            .iter()
            .any(|p| low.starts_with(p))
        {
            return (3, vec!["Unity资源路径"]);
        }
        if (8..=64).contains(&t.len()) && t.chars().all(|c| c.is_ascii_hexdigit()) {
            return (4, vec!["Hash"]);
        }
        static RE_VAR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_./:-]{1,80}$").unwrap());
        static RE_CODE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?:function|const|let|var|return|class|using|namespace|public|private|protected)\s+").unwrap()
        });
        static RE_SYMBOLS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[{}\[\]();]{3,}").unwrap());
        static RE_ASCII_WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z]{2,}").unwrap());
        static RE_LONG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9]{24,}").unwrap());
        if RE_VAR.is_match(t) && (t.contains('_') || t.contains(':') || t.contains('/') || digits > 0) {
            score -= 55;
            reasons.push("疑似变量/资源名");
        }
        if RE_CODE.is_match(t) {
            score -= 70;
            reasons.push("疑似代码");
        }
        if RE_SYMBOLS.is_match(t) && cjk + kana + hangul == 0 {
            score -= 55;
            reasons.push("代码符号密集");
        }
        let ascii_words = RE_ASCII_WORDS.find_iter(t).count();
        if !(n <= 20 && ascii_words >= 2 && t.contains(' ')) {
            if n <= 20 && cjk + kana + hangul <= 2 && punct >= (n / 5).max(2) && kana == 0 {
                score -= 45;
                reasons.push("短字符串符号异常");
            }
        }
        if letters + digits > 0 && ((letters + digits) as f32) / (n as f32) < 0.35 && cjk + kana + hangul == 0 {
            score -= 30;
            reasons.push("英文/数字占比过低");
        }
        if n >= 8 && cjk + kana + hangul == 0 {
            let maxrun = max_repeat_run(t).max(1);
            if maxrun as f32 / n as f32 > 0.55 {
                score -= 40;
                reasons.push("重复字符异常");
            }
        }
        if t.contains('\u{fffd}') {
            score -= 70;
            reasons.push("解码替换字符");
        }
        if cjk + kana + hangul > 0 && n <= 24 && punct >= 1 && (digits > 0 || letters > 0) && kana == 0 {
            if digits + punct >= 2 && n <= 12 && cjk + kana + hangul <= 2 {
                score -= 60;
                reasons.push("CJK与数字/符号混合异常");
            } else if cjk + kana + hangul <= 2 && n <= 6 && letters <= 2 {
                score -= 30;
                reasons.push("短文本脚本混杂");
            } else if letters > (cjk + kana + hangul) * 6 && punct >= 2 {
                score -= 35;
                reasons.push("脚本混合异常");
            }
        }
        if RE_LONG.is_match(t) {
            score -= 35;
            reasons.push("超长连续字母数字");
        }
        (score.clamp(0, 100), reasons)
    }
}

pub fn max_repeat_run(s: &str) -> usize {
    let mut max = 1;
    let mut cur = 1;
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if Some(c) == prev {
            cur += 1;
            max = max.max(cur);
        } else {
            cur = 1;
            prev = Some(c);
        }
    }
    max
}

/// 写 UTF-8 文件（自动补 BOM，供 XUnity 文件读取）。
pub fn write_utf8_bom(path: &Path, content: &str) -> std::io::Result<()> {
    let mut data = Vec::with_capacity(content.len() + 3);
    data.extend_from_slice(&[0xef, 0xbb, 0xbf]);
    data.extend_from_slice(content.as_bytes());
    std::fs::write(path, data)
}

/// 对齐 RPG Maker 控制符（`\n` 等）后的字符串规范化，去掉 \r\n → \n。
pub fn norm_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage_accepts_dialogue() {
        assert!(!TextQualityFilter::accept("https://example.com/a", "标准").0);
        assert!(!TextQualityFilter::accept("Assets/Resources/foo.prefab", "标准").0);
        assert!(TextQualityFilter::accept("ようこそ、勇者様。今日は何をしますか？", "标准").0);
        assert!(TextQualityFilter::accept("Welcome back, hero! Let's begin.", "标准").0);
    }

    #[test]
    fn kana_detection() {
        assert!(has_kana("こんにちは"));
        assert!(!has_kana("Hello 世界"));
        assert!(has_kana("カタカナ"));
    }

    #[test]
    fn translation_map_compat() {
        assert!(is_ascii_identifier("save_value"));
        assert!(is_short_word("ニワトリ"));
        let mut m = serde_json::Map::new();
        m.insert("a".into(), Value::String("第一行〔NL0〕第二行".into()));
        sanitize_translations(&mut m);
        assert_eq!(m["a"], "第一行\n第二行");
    }
}