//! 批量翻译切分、LLM 编号输出解析。

use regex::Regex;
use std::sync::LazyLock;

/// 把待翻译文本按条数和总字符数切分为多个批次。
pub fn prepare_batches(texts: &[String], batch_size: usize, max_chars: usize) -> Vec<Vec<String>> {
    let batch_size = batch_size.max(1);
    let max_chars = max_chars.max(1);
    let mut batches = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut chars = 0usize;
    for text in texts {
        let len = text.chars().count();
        if !current.is_empty() && (current.len() >= batch_size || chars + len > max_chars) {
            batches.push(std::mem::take(&mut current));
            chars = 0;
        }
        chars += len;
        current.push(text.clone());
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

static NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)\s*[\.、\):：\-\]】]\s*(.*)$").unwrap());

fn extract_block(blines: &[String]) -> Option<String> {
    for line in blines {
        if let Ok(re) = Regex::new(r"^(?:精修后译文|译文|翻译|translated|translation)\s*[:：]\s*(.+)$") {
            if let Some(c) = re.captures(line) {
                return Some(c[1].trim().to_string());
            }
        }
    }
    for line in blines.iter().rev() {
        if let Ok(re) = Regex::new(r"^(?:初译|译文|翻译)\s*[:：]\s*(.+)$") {
            if let Some(c) = re.captures(line) {
                return Some(c[1].trim().to_string());
            }
        }
    }
    let keep: Vec<&str> = blines
        .iter()
        .filter(|l| {
            !l.starts_with("原文：")
                && !l.starts_with("原文:")
                && !l.starts_with("原文文本：")
                && !l.starts_with("原文文本:")
                && !l.starts_with("源文本：")
                && !l.starts_with("源文本:")
        })
        .map(|s| s.as_str())
        .collect();
    if keep.is_empty() {
        None
    } else {
        Some(keep.join("\n"))
    }
}

/// 解析 LLM 批量翻译输出为按编号顺序排列的译文列表。失败返回 None。
pub fn parse_batch_result(raw_output: &str, expected_count: usize) -> Option<Vec<String>> {
    if raw_output.trim().is_empty() {
        return None;
    }
    let text = Regex::new(r"```[\w]*\n?").unwrap().replace_all(raw_output, "").to_string();
    let text = text.replace("```", "");
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let mut blocks: Vec<(usize, Vec<String>)> = Vec::new();
    let mut cur_idx: Option<usize> = None;
    let mut cur_lines: Vec<String> = Vec::new();
    for line in &lines {
        if let Some(caps) = NUM_RE.captures(line) {
            if let Some(i) = cur_idx.take() {
                blocks.push((i, std::mem::take(&mut cur_lines)));
            }
            cur_idx = Some(caps[1].parse::<usize>().ok()?);
            cur_lines = vec![caps[2].to_string()];
        } else if cur_idx.is_some() {
            cur_lines.push(line.clone());
        } else {
            cur_idx = Some(blocks.len() + 1);
            cur_lines = vec![line.clone()];
        }
    }
    if let Some(i) = cur_idx {
        blocks.push((i, cur_lines));
    }

    let mut results: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
    for (idx, blines) in &blocks {
        if let Some(mut content) = extract_block(blines) {
            if content.is_empty() {
                continue;
            }
            if (content.starts_with('"') && content.ends_with('"'))
                || (content.starts_with('\'') && content.ends_with('\''))
            {
                content = content[1..content.len() - 1].trim().to_string();
            }
            results.insert(*idx, content);
        }
    }
    let keys: Vec<usize> = results.keys().copied().collect();
    if !keys.is_empty() && keys == (1..=expected_count).collect::<Vec<_>>() {
        return Some(keys.iter().map(|k| results[k].clone()).collect());
    }

    // 兼容旧式按行解析
    let mut results_old: Vec<Option<String>> = Vec::new();
    for line in &lines {
        if let Some(caps) = NUM_RE.captures(line) {
            let idx: usize = caps[1].parse().ok()?;
            let content = caps[2].trim().to_string();
            while results_old.len() < idx - 1 {
                results_old.push(None);
            }
            if results_old.len() == idx - 1 {
                results_old.push(Some(content));
            } else if idx - 1 < results_old.len() {
                results_old[idx - 1] = Some(content);
            } else {
                results_old.push(Some(content));
            }
        }
    }
    if results_old.len() == expected_count && results_old.iter().all(|r| r.is_some()) {
        return Some(results_old.into_iter().flatten().collect());
    }
    let valid_old: Vec<String> = results_old.iter().flatten().cloned().collect();
    if valid_old.is_empty() {
        let blocks_plain: Vec<String> = Regex::new(r"\n\s*\n")
            .unwrap()
            .split(text.trim())
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty())
            .collect();
        if blocks_plain.len() == expected_count {
            return Some(blocks_plain);
        }
    }
    let valid: Vec<String> = keys.iter().map(|k| results[k].clone()).filter(|v| !v.is_empty()).collect();
    if valid.len() > expected_count && keys.len() >= expected_count
        && keys[..expected_count] == (1..=expected_count).collect::<Vec<_>>()[..]
    {
        return Some(valid[..expected_count].to_vec());
    }
    if valid_old.len() > expected_count {
        return Some(valid_old[..expected_count].to_vec());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numbered_lines() {
        let out = "1. 你好\n2. 世界";
        assert_eq!(parse_batch_result(out, 2).unwrap(), vec!["你好", "世界"]);
    }

    #[test]
    fn parses_labeled_blocks() {
        let out = "1. 原文：hello\n译文：你好\n2. 原文：world\n译文：世界";
        assert_eq!(parse_batch_result(out, 2).unwrap(), vec!["你好", "世界"]);
    }

    #[test]
    fn rejects_gaps() {
        assert!(parse_batch_result("1. a\n3. c", 2).is_none());
    }

    #[test]
    fn batches_respect_limits() {
        let texts: Vec<String> = (0..5).map(|i| format!("text{}", i)).collect();
        let batches = prepare_batches(&texts, 2, 1000);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].len(), 2);
    }
}