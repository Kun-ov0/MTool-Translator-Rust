//! 翻译校准（语义扫描）：移植自 Python 版 `_scan_semantic_issues`、`_kanji_precheck`、`_semantic_similarity`。
//!
//! 两阶段：
//! 1. 汉字预筛选（零成本）：原文汉字（日文新字体归一化为简体）都出现在译文中 → 直接通过；
//! 2. 仅汉字缺失/原文无汉字的条目调用 Ollama embedding 计算语义相似度，
//!    最终相似度 = 0.75 × embedding 余弦 + 0.25 × 汉字召回率。
//! 只报告 0.4 ≤ 相似度 < 阈值 的中间值条目（大概率是术语翻译错误，且可被 LLM 精修修正）。

use crate::text::should_skip_translation;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct SemanticIssue {
    pub source: String,
    pub target: String,
    pub similarity: f32,
}

#[derive(Debug, Clone, Default)]
pub struct SemanticScanResult {
    pub issues: Vec<SemanticIssue>,
    pub checked: usize,
    pub precheck_pass: usize,
}

/// 日语新字体汉字 → 中文简体汉字 映射表（用于汉字预筛选时的字形归一化）。
pub const KANJI_SIMPLIFIED_MAP: &[(char, char)] = &[
    ('剣', '剑'), ('栄', '荣'), ('戦', '战'), ('闘', '斗'), ('単', '单'), ('弾', '弹'), ('場', '场'),
    ('発', '发'), ('変', '变'), ('帰', '归'), ('覚', '觉'), ('観', '观'), ('販', '贩'),
    ('責', '责'), ('績', '绩'), ('請', '请'), ('識', '识'), ('護', '护'), ('講', '讲'),
    ('読', '读'), ('議', '议'), ('辺', '边'), ('逓', '递'), ('選', '选'), ('違', '违'),
    ('郷', '乡'), ('鍵', '键'), ('錬', '炼'), ('閉', '闭'), ('闇', '暗'), ('険', '险'),
    ('雰', '氛'), ('靭', '韧'), ('頒', '颁'), ('風', '风'), ('飛', '飞'), ('飢', '饥'),
    ('駅', '驿'), ('験', '验'), ('髪', '发'), ('魚', '鱼'), ('鳥', '鸟'), ('鳴', '鸣'),
    ('麺', '面'), ('黒', '黑'), ('齢', '龄'), ('歯', '齿'), ('歴', '历'), ('殺', '杀'),
    ('毎', '每'), ('気', '气'), ('頭', '头'), ('顔', '颜'), ('経', '经'), ('絶', '绝'),
    ('統', '统'), ('継', '继'), ('続', '续'), ('維', '维'), ('網', '网'), ('緊', '紧'),
    ('総', '总'), ('緑', '绿'), ('縁', '缘'), ('編', '编'), ('縦', '纵'), ('縫', '缝'),
    ('繋', '系'), ('繊', '纤'), ('義', '义'), ('聖', '圣'), ('聞', '闻'), ('聴', '听'),
    ('職', '职'), ('聡', '聪'), ('腸', '肠'), ('臓', '脏'), ('臨', '临'), ('興', '兴'),
    ('舊', '旧'), ('術', '术'), ('衛', '卫'), ('衆', '众'), ('裡', '里'), ('複', '复'),
    ('視', '视'), ('親', '亲'), ('覧', '览'), ('計', '计'), ('記', '记'), ('訪', '访'),
    ('設', '设'), ('許', '许'), ('訴', '诉'), ('訳', '译'), ('試', '试'), ('詩', '诗'),
    ('誠', '诚'), ('誤', '误'), ('説', '说'), ('誰', '谁'), ('課', '课'), ('調', '调'),
    ('談', '谈'), ('論', '论'), ('諸', '诸'), ('謝', '谢'), ('謎', '谜'), ('豊', '丰'),
    ('貝', '贝'), ('負', '负'), ('財', '财'), ('貢', '贡'), ('貨', '货'), ('費', '费'),
    ('貸', '贷'), ('貿', '贸'), ('賀', '贺'), ('賃', '赁'), ('資', '资'), ('賊', '贼'),
    ('賜', '赐'), ('賞', '赏'), ('賢', '贤'), ('売', '卖'), ('軟', '软'), ('転', '转'),
    ('軽', '轻'), ('輩', '辈'), ('輪', '轮'), ('輸', '输'), ('農', '农'), ('週', '周'),
    ('進', '进'), ('遅', '迟'), ('遺', '遗'), ('郵', '邮'), ('酔', '醉'), ('醸', '酿'),
    ('針', '针'), ('鉄', '铁'), ('鉛', '铅'), ('銀', '银'), ('銃', '铳'), ('銅', '铜'),
    ('銭', '钱'), ('鋭', '锐'), ('鋼', '钢'), ('鎖', '锁'), ('鏡', '镜'), ('長', '长'),
    ('門', '门'), ('開', '开'), ('間', '间'), ('関', '关'), ('閑', '闲'), ('陸', '陆'),
    ('陥', '陷'), ('陰', '阴'), ('陳', '陈'), ('隠', '隐'), ('隷', '隶'), ('雑', '杂'),
    ('離', '离'), ('難', '难'), ('霊', '灵'), ('霧', '雾'), ('頂', '顶'), ('領', '领'),
    ('頼', '赖'), ('願', '愿'), ('類', '类'), ('顧', '顾'), ('飲', '饮'), ('飯', '饭'),
    ('飼', '饲'), ('飽', '饱'), ('養', '养'), ('駆', '驱'), ('鶏', '鸡'), ('鶴', '鹤'),
    ('鷹', '鹰'), ('黄', '黄'), ('込', '込'), ('峠', '峠'), ('畑', '畑'), ('辻', '辻'),
    ('枠', '枠'), ('塁', '垒'), ('暦', '历'), ('滝', '泷'), ('凪', '凪'), ('匂', '匂'),
    ('躾', '躾'), ('柊', '柊'), ('湊', '凑'), ('凛', '凛'), ('梓', '梓'), ('葵', '葵'),
];

fn normalize_kanji(c: char) -> char {
    KANJI_SIMPLIFIED_MAP
        .iter()
        .find(|(k, _)| *k == c)
        .map(|(_, v)| *v)
        .unwrap_or(c)
}

/// 提取文本中的 CJK 汉字（日语原文中的汉字），并归一化为中文简体。
pub fn extract_kanji(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| matches!(c, '\u{4e00}'..='\u{9fff}'))
        .map(normalize_kanji)
        .collect()
}

/// 汉字预检查：原文有汉字时，检查关键汉字是否在译文中保留（已归一化为简体）。
/// 返回 `(need_embedding, reason)`：`need_embedding=false` 时直接通过（零成本）。
pub fn kanji_precheck(source: &str, target: &str) -> (bool, String) {
    let src_kanji = extract_kanji(source);
    if src_kanji.is_empty() {
        return (true, "原文无汉字，需embedding".into());
    }
    let src_set: HashSet<char> = src_kanji.into_iter().collect();
    let tgt_set: HashSet<char> = extract_kanji(target).into_iter().collect();
    let mut missing: Vec<char> = src_set.difference(&tgt_set).copied().collect();
    if missing.is_empty() {
        return (false, "汉字一致".into());
    }
    missing.sort();
    let missing_str: String = missing.into_iter().collect();
    (true, format!("汉字缺失: {missing_str}"))
}

/// 汉字匹配度：原文汉字（归一化后）出现在译文中的比例（0–1）。
/// 原文无汉字或汉字 ≤ 3 时返回 1.0（短汉字词意译空间大，以 embedding 为准）。
pub fn kanji_match_score(source: &str, target: &str) -> f32 {
    let src = extract_kanji(source);
    if src.is_empty() || src.len() <= 3 {
        return 1.0;
    }
    let src_set: HashSet<char> = src.into_iter().collect();
    let tgt_set: HashSet<char> = extract_kanji(target).into_iter().collect();
    if src_set.is_empty() {
        return 1.0;
    }
    let matched = src_set.intersection(&tgt_set).count();
    matched as f32 / src_set.len() as f32
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (x, y) in a.iter().zip(b.iter()) {
        let (x, y) = (*x as f64, *y as f64);
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    ((dot / (na.sqrt() * nb.sqrt())) as f32).clamp(0.0, 1.0)
}

/// 语义相似度打分器（Ollama `/api/embeddings` + 汉字匹配度加权），带 5000 条结果缓存。
pub struct SemanticScorer {
    client: reqwest::Client,
    base_url: String,
    model: String,
    cache: Mutex<HashMap<String, f32>>,
}

impl SemanticScorer {
    pub fn new(base_url: &str, model: &str) -> Self {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent("Mozilla/5.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            base_url: base_url.trim().trim_end_matches('/').to_string(),
            model: model.trim().to_string(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.base_url.is_empty() && !self.model.is_empty()
    }

    pub async fn embed(&self, text: &str) -> Option<Vec<f32>> {
        if !self.is_configured() {
            return None;
        }
        let url = format!("{}/api/embeddings", self.base_url);
        let payload = json!({"model": self.model, "prompt": text});
        let resp = self.client.post(&url).json(&payload).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let data: serde_json::Value = resp.json().await.ok()?;
        let arr = data.get("embedding")?.as_array()?;
        let vec: Vec<f32> = arr.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect();
        if vec.is_empty() { None } else { Some(vec) }
    }

    /// 计算两段文本的语义相似度（0–1）。配置缺失或计算失败时返回 1.0（不扣分）。
    pub async fn semantic_similarity(&self, text1: &str, text2: &str) -> f32 {
        if !self.is_configured() {
            return 1.0;
        }
        let key = format!("{text1}|||{text2}");
        if let Some(v) = self.cache.lock().get(&key).copied() {
            return v;
        }
        let (Some(e1), Some(e2)) = (self.embed(text1).await, self.embed(text2).await) else {
            return 1.0;
        };
        if e1.len() != e2.len() {
            return 1.0;
        }
        let sim = cosine_similarity(&e1, &e2);
        let kanji_score = kanji_match_score(text1, text2);
        let final_sim = (0.75 * sim + 0.25 * kanji_score).clamp(0.0, 1.0);
        let mut cache = self.cache.lock();
        if cache.len() > 5000 {
            cache.clear();
        }
        cache.insert(key, final_sim);
        final_sim
    }
}

/// 扫描已翻译条目，返回可疑的术语错误条目。
///
/// `items` 为 `(原文, 译文)` 列表；`on_progress(checked, total, issues)` 每 50 条或结束时回调。
pub async fn scan_semantic_issues(
    items: &[(String, String)],
    scorer: &SemanticScorer,
    threshold: f32,
    on_progress: Option<&(dyn Fn(usize, usize, usize) + Send + Sync)>,
) -> SemanticScanResult {
    let scan_items: Vec<&(String, String)> = items
        .iter()
        .filter(|(s, t)| {
            !s.trim().is_empty()
                && !t.trim().is_empty()
                && t != s
                && !should_skip_translation(s, false)
        })
        .collect();
    let total = scan_items.len();
    let mut result = SemanticScanResult::default();
    for (source, target) in scan_items {
        result.checked += 1;
        let (need_emb, _reason) = kanji_precheck(source, target);
        if !need_emb {
            result.precheck_pass += 1;
        } else {
            let sim = scorer.semantic_similarity(source, target).await;
            if sim >= 0.4 && sim < threshold {
                result.issues.push(SemanticIssue {
                    source: source.clone(),
                    target: target.clone(),
                    similarity: sim,
                });
            }
        }
        if let Some(cb) = on_progress {
            let checked = result.checked;
            if checked % 50 == 0 || checked == total {
                cb(checked, total, result.issues.len());
            }
        }
    }
    result.issues.sort_by(|a, b| a.similarity.partial_cmp(&b.similarity).unwrap_or(std::cmp::Ordering::Equal));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kanji_precheck_normalizes_japanese_forms() {
        // 戦 → 战，剣 → 剑
        let (need, _) = kanji_precheck("戦場で剣を使う", "在战场上使用剑");
        assert!(!need, "归一化后汉字一致应直接通过");
    }

    #[test]
    fn kanji_precheck_detects_missing() {
        let (need, reason) = kanji_precheck("神殿の守護者", "寺庙的守护者");
        assert!(need);
        assert!(reason.contains("神") || reason.contains("殿"));
    }

    #[test]
    fn kanji_precheck_without_kanji_needs_embedding() {
        let (need, _) = kanji_precheck("hello world", "你好世界");
        assert!(need);
    }

    #[test]
    fn kanji_match_score_short_text_passes() {
        assert_eq!(kanji_match_score("神殿", "寺庙"), 1.0);
        let score = kanji_match_score("神殿守护者在此", "寺庙守护者在此");
        assert!((score - 5.0 / 7.0).abs() < 0.01, "score={score}");
    }

    #[test]
    fn cosine_basic() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-5);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]) < 1e-5);
    }

    #[test]
    fn scorer_without_config_returns_one() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let scorer = SemanticScorer::new("", "");
        let sim = rt.block_on(scorer.semantic_similarity("abc", "def"));
        assert_eq!(sim, 1.0);
    }
}