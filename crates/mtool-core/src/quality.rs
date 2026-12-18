//! 译文质量评分（移植自 Python 版 `_assess_quality`）。
//!
//! 返回 0–100 分：低分表示需要 LLM 精修。评分同时给出命中原因，便于界面展示。

use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone)]
pub struct QualityReport {
    pub score: i32,
    pub reasons: Vec<String>,
}

impl QualityReport {
    pub fn needs_refine(&self, threshold: i32) -> bool {
        self.score < threshold
    }
}

fn cjk_count(s: &str) -> usize {
    s.chars().filter(|&c| matches!(c, '\u{4e00}'..='\u{9fff}')).count()
}

static EN_WORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-zA-Z]{2,}").unwrap());
static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{[^}]+\}|%[sdif]|\$[a-zA-Z_][a-zA-Z0-9_]*|<[^>]+>").unwrap()
});
static PLEASE_BA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"请[\u{4e00}-\u{9fff}]{1,3}吧").unwrap());
static BA_ERR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"把(?:就|也|都|又|再|才|刚|已经|正在|将要|想要|打算)(?:走了|看了|来了|去了|做了|吃了|喝了|打了|杀了)").unwrap());
static HE_ERR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"和(?:就|也|都|又|再|才|已经|一起|一同)(?:去了|来了|走了|做了|看了|打了)").unwrap());

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}')
}

/// 检测「把/和 + 动词」前面不是汉字、后面也不是汉字的孤立结构（无 lookaround 的正则替代实现）。
fn has_bare_lead_verb(text: &str, lead: char, verbs: &[&str]) -> bool {
    const TRAILING_OK: &str = "吗呢吧啊哦嗯呐嘛哟";
    for (idx, ch) in text.char_indices() {
        if ch != lead {
            continue;
        }
        let prev_ok = text[..idx].chars().next_back().map(|c| !is_cjk(c)).unwrap_or(true);
        if !prev_ok {
            continue;
        }
        let rest = &text[idx + ch.len_utf8()..];
        for v in verbs {
            if let Some(after) = rest.strip_prefix(v) {
                let next_ok = after
                    .chars()
                    .next()
                    .map(|c| !is_cjk(c) && !TRAILING_OK.contains(c))
                    .unwrap_or(true);
                if next_ok {
                    return true;
                }
            }
        }
    }
    false
}
static PUNCT_SPACE_1_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" +[，。、！？；：]").unwrap());
static PUNCT_SPACE_2_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[，。、！？；：] +").unwrap());
static NUM_MIX_1_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[一二三四五六七八九十百千万]+\d").unwrap());
static NUM_MIX_2_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d+[一二三四五六七八九十百千万]").unwrap());

/// 评估译文质量，返回分数与扣分原因。
pub fn assess_quality(source: &str, target: &str, target_lang: &str) -> QualityReport {
    let mut score: i32 = 100;
    let mut reasons: Vec<String> = Vec::new();

    if target.trim().is_empty() {
        return QualityReport {
            score: 0,
            reasons: vec!["译文为空".into()],
        };
    }
    if source == target {
        return QualityReport {
            score: 0,
            reasons: vec!["未翻译（译文与原文相同）".into()],
        };
    }
    let s_len = source.trim().chars().count();
    let t_len = target.trim().chars().count();
    if s_len == 0 {
        return QualityReport {
            score: 100,
            reasons: Vec::new(),
        };
    }
    let tgt_low_full = target_lang.to_lowercase();
    let tgt_low = tgt_low_full.split('-').next().unwrap_or("");

    // 1. 长度比异常
    let ratio = t_len as f64 / s_len as f64;
    let (low_very, low, high, high_very) = match tgt_low {
        "zh" | "ja" | "ko" => (0.15, 0.25, 3.0, 5.0),
        "en" | "fr" | "de" | "es" | "it" | "pt" | "ru" => (0.2, 0.3, 4.0, 6.0),
        _ => (0.2, 0.3, 3.0, 5.0),
    };
    if ratio < low_very {
        score -= 50;
        reasons.push(format!("译文过短（长度比{ratio:.2}）"));
    } else if ratio < low {
        score -= 30;
        reasons.push(format!("译文偏短（长度比{ratio:.2}）"));
    } else if ratio > high_very {
        score -= 40;
        reasons.push(format!("译文过长（长度比{ratio:.2}）"));
    } else if ratio > high {
        score -= 20;
        reasons.push(format!("译文偏长（长度比{ratio:.2}）"));
    }

    // 2. 错误 / 拒绝模式
    let error_patterns = [
        "i'm sorry", "i cannot", "i can't", "无法翻译", "翻译失败", "error:", "sorry, i",
        "as an ai", "i don't understand", "???", "[error]",
    ];
    let target_lower = target.to_lowercase();
    if error_patterns.iter().any(|p| target_lower.contains(p)) {
        score -= 60;
        reasons.push("包含错误/拒绝模式".into());
    }

    // 3. 未翻译残留
    let latin_langs = [
        "en", "fr", "de", "es", "it", "pt", "ru", "nl", "pl", "sv", "ar", "vi", "th", "id", "ms",
        "tr",
    ];
    if latin_langs.contains(&tgt_low) {
        let src_cjk = cjk_count(source);
        let tgt_cjk = cjk_count(target);
        if src_cjk > 0 && (tgt_cjk as f64 / src_cjk as f64) > 0.7 {
            score -= 40;
            reasons.push("中文残留过多".into());
        }
    }
    if matches!(tgt_low, "zh" | "ja" | "ko") {
        let normal_keeps = [
            "hp", "mp", "sp", "xp", "lv", "ui", "npc", "boss", "raid", "pvp", "pve", "ok", "ng",
            "dlc", "rpg", "fps", "rts", "moba", "mmorpg", "wifi", "gps", "url", "id", "qr", "vip",
            "svip", "cpu", "gpu", "usb", "hdmi", "bluetooth", "app", "ios", "android",
        ];
        let suspicious = EN_WORD_RE
            .find_iter(target)
            .filter(|m| !normal_keeps.contains(&m.as_str().to_lowercase().as_str()))
            .count();
        if suspicious >= 4 {
            score -= 40;
            reasons.push(format!("大量未翻译英文残留（{suspicious}个）"));
        } else if suspicious >= 2 {
            score -= 20;
            reasons.push(format!("存在未翻译英文残留（{suspicious}个）"));
        }
    }

    // 4. 中文目标语言的语义层面检测
    if matches!(tgt_low, "zh") {
        let severe: &[(&str, i32, &[&str])] = &[
            ("倒叙", 30, &["倒叙法", "倒叙手法", "倒叙方式"]),
            ("女训练", 25, &[]),
            ("男训练", 25, &[]),
            ("女队员", 20, &[]),
            ("男队员", 20, &[]),
            ("女成员", 20, &[]),
            ("男成员", 20, &[]),
            ("女选手", 20, &[]),
            ("男选手", 20, &[]),
            ("做着", 20, &[]),
            ("有着", 15, &[]),
            ("之时", 20, &["关键之时", "危难之时", "生死之时", "紧要之时", "千钧一发之时"]),
            ("之际", 15, &["关键之际", "危难之际", "生死之际", "紧要之际", "千钧一发之际"]),
            ("被进行了", 25, &[]),
            ("被做出了", 25, &[]),
            ("被给予了", 20, &[]),
            ("进行着", 20, &[]),
            ("实施着", 20, &[]),
        ];
        for (pat, pen, exc) in severe {
            if target.contains(pat) && !exc.iter().any(|e| target.contains(e)) {
                score -= pen;
                reasons.push(format!("生硬表达「{pat}」"));
                break;
            }
        }
        let mt: &[(&str, i32)] = &[
            ("的的地", 15),
            ("了了了", 15),
            ("的的的", 20),
            ("着着着了", 15),
            ("了了", 10),
            ("的的", 10),
            ("啊啊", 10),
            ("呢呢", 10),
            ("吗吗", 10),
        ];
        for (pat, pen) in mt {
            if target.contains(pat) {
                score -= pen;
                reasons.push("重复助词/机器翻译痕迹".into());
                break;
            }
        }
        let cn_chars = cjk_count(target);
        if cn_chars > 10 {
            let de_ratio = target.matches('的').count() as f64 / cn_chars as f64;
            if de_ratio > 0.15 {
                let pen = (((de_ratio - 0.15) * 400.0) as i32).min(25);
                score -= pen;
                reasons.push("「的」字密度过高".into());
            }
        }
        let chars: Vec<char> = target.chars().collect();
        if chars.len() > 10 {
            let normal_repeats = ['哈', '嘿', '哼', '呜', '啊', '哦', '嗯', '哎', '哟', '哇', '嘻'];
            for w in chars.windows(3) {
                if w[0] == w[1] && w[1] == w[2]
                    && !" \t\n～~…·—-".contains(w[0])
                    && !normal_repeats.contains(&w[0])
                {
                    score -= 15;
                    reasons.push("连续重复字".into());
                    break;
                }
            }
        }
        let katakana: &[(&str, i32, &[&str])] = &[
            ("斯国一", 15, &[]),
            ("阿里嘎多", 10, &[]),
            ("哦哈哟", 10, &[]),
            ("空尼奇瓦", 10, &[]),
            ("撒哟娜拉", 10, &[]),
        ];
        for (pat, pen, exc) in katakana {
            if target.contains(pat) && !exc.iter().any(|e| target.contains(e)) {
                score -= pen;
                reasons.push(format!("日文音译残留「{pat}」"));
                break;
            }
        }
        let polite: &[(&str, i32)] = &[
            ("请允许我", 15),
            ("请容我", 15),
            ("恕我直言", 20),
            ("恕我冒昧", 20),
            ("冒昧地问一下", 20),
            ("如果不介意的话", 15),
            ("能否请您", 15),
            ("麻烦您", 5),
        ];
        for (pat, pen) in polite {
            if target.contains(pat) {
                score -= pen;
                reasons.push(format!("敬语过度「{pat}」"));
                break;
            }
        }
        let verbose: &[(&str, i32)] = &[
            ("进行战斗", 15),
            ("进行攻击", 15),
            ("进行防御", 15),
            ("进行治疗", 10),
            ("进行保存", 10),
            ("给予伤害", 20),
            ("给予效果", 15),
            ("各种各样的", 15),
            ("各式各样的", 15),
            ("的时候的话", 20),
            ("要进行", 10),
            ("似乎好像", 15),
            ("大量的", 10),
            ("少量的", 10),
            ("关于这件事", 15),
        ];
        for (pat, pen) in verbose {
            if target.contains(pat) {
                score -= pen;
                reasons.push(format!("动词冗余/冗长表达「{pat}」"));
                break;
            }
        }
        let normal_ba = [
            "请走吧", "请便吧", "请回吧", "请坐吧", "请做吧", "请说吧", "请吃吧", "请喝吧",
            "请打吧", "请杀吧", "请听吧", "请看吧",
        ];
        if PLEASE_BA_RE.find(target).map(|m| !normal_ba.contains(&m.as_str())).unwrap_or(false) {
            score -= 12;
            reasons.push("「请X吧」双重礼貌".into());
        }
        if target.trim_start().starts_with('了') {
            score -= 20;
            reasons.push("句首「了」".into());
        }
        if BA_ERR_RE.is_match(target)
            || has_bare_lead_verb(
                target,
                '把',
                &["走了", "看了", "来了", "去了", "做了", "吃了", "喝了", "打了", "杀了"],
            )
        {
            score -= 20;
            reasons.push("「把」字句缺宾语".into());
        }
        if PUNCT_SPACE_1_RE.is_match(target) || PUNCT_SPACE_2_RE.is_match(target) {
            score -= 10;
            reasons.push("标点前后异常空格".into());
        }
        if target.contains("。。") {
            score -= 15;
            reasons.push("多余句号".into());
        }
        if HE_ERR_RE.is_match(target)
            || has_bare_lead_verb(target, '和', &["去了", "来了", "走了", "做了", "看了", "打了"])
        {
            score -= 15;
            reasons.push("「和」字句缺宾语".into());
        }
        if NUM_MIX_1_RE.is_match(target) || NUM_MIX_2_RE.is_match(target) {
            score -= 15;
            reasons.push("中文数字与阿拉伯数字混用".into());
        }
    }

    // 5. 重复字符过多
    if t_len > 10 {
        let mut counts = std::collections::HashMap::new();
        for ch in target.chars() {
            *counts.entry(ch).or_insert(0usize) += 1;
        }
        if let Some(&max) = counts.values().max() {
            if max as f64 / t_len as f64 > 0.6 {
                score -= 30;
                reasons.push("重复字符过多".into());
            }
        }
    }
    // 6. 全是标点 / 数字
    if target.chars().all(|c| "，。、！？；：\"\"''（）【】.,!?;:'\"()[] \t\n0123456789".contains(c)) {
        score -= 50;
        reasons.push("译文仅含标点或数字".into());
    }
    // 7. 占位符缺失
    for m in PLACEHOLDER_RE.find_iter(source) {
        if !target.contains(m.as_str()) {
            score -= 50;
            reasons.push(format!("占位符丢失（{}）", m.as_str()));
            break;
        }
    }

    QualityReport {
        score: score.clamp(0, 100),
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_translation_scores_high() {
        let r = assess_quality("こんにちは、元気ですか？", "你好，最近还好吗？", "zh-CN");
        assert!(r.score >= 85, "score={} reasons={:?}", r.score, r.reasons);
    }

    #[test]
    fn same_text_scores_zero() {
        assert_eq!(assess_quality("Hello", "Hello", "zh-CN").score, 0);
    }

    #[test]
    fn placeholder_loss_penalized() {
        let r = assess_quality("Hello {name}, welcome!", "你好，欢迎！", "zh-CN");
        assert!(r.reasons.iter().any(|x| x.contains("占位符")));
        assert!(r.score <= 60);
    }

    #[test]
    fn refusal_detected() {
        let r = assess_quality("Please translate this long sentence.", "I'm sorry, I cannot translate that.", "zh-CN");
        assert!(r.score < 60);
    }

    #[test]
    fn awkward_chinese_penalized() {
        let r = assess_quality("彼は毎日ここで訓練している", "他每天在这里进行着训练。", "zh-CN");
        assert!(r.score < 90, "score={} reasons={:?}", r.score, r.reasons);
    }
}