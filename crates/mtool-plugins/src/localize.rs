//! 万能本地化引擎（移植自 `plugins/MTool_GameLocalization_EXE_clean/MTool_GameLocalization.py`）。
//!
//! 原 Python 版包含 Tkinter 界面、UnityPy / AssetRipper / pylivemaker 等外部 Python 后端。
//! Rust 重构版以 `mtool-plugin-localizer` CLI + 主程序「工具箱」页呈现，内置引擎：
//! - Unity：传统深度扫描（文本文件 / 长度前缀 / UTF-8 run / UTF-16LE·BE run / Managed DLL #US 堆），
//!   写回支持 DLL #US 原位覆写、资源长度前缀原位覆写与散落文本回写；
//! - RPGMV：RPG Maker MV/MZ 事件/数据库文本提取，复制目录后 JSON 值替换写回；
//! - JSON / CSV / TXT / Krkr_Reg（.ks/.tjs 文本 + XP3 解包/重打包）。

use crate::embed::{self, BACKUP_DIR};
use crate::extract::{self, split_csv_line, ExtractEngine, ExtractOptions, Extracted};
use crate::text::{
    decode_bytes, decode_utf16, encode_utf16_bytes, load_translations, textish,
    translation_for, TextQualityFilter,
};
use crate::xp3::Xp3Archive;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub fn list_engines() -> Vec<EngineInfo> {
    vec![
        EngineInfo { id: "Unity", label: "Unity（深度提取）", description: "文本文件 + 二进制多通道 + Managed DLL #US 堆；写回支持原位覆写与散落文本" },
        EngineInfo { id: "RPGMV", label: "RPG Maker MV/MZ", description: "事件指令 + 数据库字段；JSON 值替换写回" },
        EngineInfo { id: "JSON", label: "JSON", description: "递归提取/替换所有 JSON 字符串值" },
        EngineInfo { id: "CSV", label: "CSV / TSV", description: "按单元格提取与整行回写" },
        EngineInfo { id: "TXT", label: "纯文本", description: "逐行提取；.txt/.ks/.tjs/.rpy/.ini/.xml 等文本" },
        EngineInfo { id: "Krkr_Reg", label: "KiriKiri（XP3）", description: "解包 .xp3（未加密）并扫描 .ks/.tjs 文本，写回后重新打包" },
    ]
}

#[derive(Debug, Clone)]
pub struct LocalizeOptions {
    pub min_len: usize,
    pub filter_enabled: bool,
    pub filter_mode: String,
    pub deep: bool,
    pub include_xp3: bool,
    pub split_lines: bool,
}

impl Default for LocalizeOptions {
    fn default() -> Self {
        Self {
            min_len: 2,
            filter_enabled: true,
            filter_mode: "标准".into(),
            deep: true,
            include_xp3: true,
            split_lines: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExtractOutcome {
    pub engine: String,
    pub entries: Map<String, Value>,
    pub files: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InjectOutcome {
    pub engine: String,
    pub files: usize,
    pub replaced: usize,
    pub errors: Vec<String>,
    pub out_dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dll_replaced: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blob_replaced: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_replaced: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectCandidate {
    pub engine: String,
    pub score: f64,
    pub reasons: Vec<String>,
}

fn is_skip_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "_mtool_output" | "_data_backup" | "_font_backup" | "__pycache__" | ".git" | "logs"
            | "crash" | "crashes" | "save" | "saves" | "savedata" | "node_modules"
    ) || name.starts_with('.')
}

/// 基于目录指纹给候选引擎打分（对应 Python 的 `_engine_heuristic_score`/`autodetect`）。
pub fn autodetect(root: &Path) -> Vec<DetectCandidate> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut exts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut names: HashSet<String> = HashSet::new();
    let mut dirs: HashSet<String> = HashSet::new();
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    let mut file_count = 0usize;
    while let Some((dir, rel, depth)) = stack.pop() {
        if depth > 10 || file_count > 20000 {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if is_skip_dir(&name) {
                    continue;
                }
                let r = if rel.is_empty() { name.to_lowercase() } else { format!("{}/{}", rel, name.to_lowercase()) };
                dirs.insert(r.clone());
                stack.push((p, r, depth + 1));
            } else {
                file_count += 1;
                let low = name.to_lowercase();
                names.insert(low.clone());
                if let Some(ext) = Path::new(&low).extension().and_then(|s| s.to_str()) {
                    *exts.entry(format!(".{ext}")).or_insert(0) += 1;
                }
            }
        }
    }
    let has = |n: &str| names.contains(n);
    let ext_count = |e: &str| *exts.get(e).unwrap_or(&0);
    let mut cands = Vec::new();

    // Unity
    let mut score = 0.0;
    let mut reasons = Vec::new();
    let has_unity_player = has("unityplayer.dll");
    let has_game_exe = names.iter().any(|n| n.ends_with(".exe") && n != "unitycrashhandler64.exe");
    if has_unity_player && has_game_exe {
        score += 180.0;
        reasons.push("UnityPlayer.dll + 游戏 EXE 强特征".to_string());
    } else if has_unity_player {
        score += 150.0;
        reasons.push("UnityPlayer.dll 强特征".to_string());
    }
    if dirs.iter().any(|d| d.ends_with("_data") || d.contains("/managed") || d.contains("/resources"))
        || names.iter().any(|n| n.ends_with(".assets") || n.ends_with(".bundle") || n.ends_with(".unity3d"))
    {
        score += 90.0;
        reasons.push("Unity *_Data/assets/bundle 特征".to_string());
    }
    if names.iter().any(|n| n.contains("globalgamemanagers")) {
        score += 20.0;
        reasons.push("globalgamemanagers".to_string());
    }
    if score > 0.0 {
        cands.push(DetectCandidate { engine: "Unity".into(), score, reasons });
    }

    // RPGMV
    let mut score = 0.0;
    let mut reasons = Vec::new();
    if has("package.json") || dirs.contains("www/data") || names.iter().any(|n| n.starts_with("map") && n.ends_with(".json")) {
        score += 70.0;
        reasons.push("RPG Maker MV/MZ 目录特征".to_string());
    }
    if ext_count(".json") >= 5 {
        score += 10.0;
        reasons.push("大量 JSON".to_string());
    }
    if score > 0.0 {
        cands.push(DetectCandidate { engine: "RPGMV".into(), score, reasons });
    }

    // Krkr
    let mut score = 0.0;
    let mut reasons = Vec::new();
    let xp3 = ext_count(".xp3");
    if xp3 > 0 {
        score += (70 + 15 * xp3.min(5)) as f64;
        reasons.push(format!(".xp3 封包 ×{xp3}"));
    }
    if ext_count(".ks") > 0 || ext_count(".tjs") > 0 {
        score += 30.0;
        reasons.push("KiriKiri 脚本（.ks/.tjs）".to_string());
    }
    if score > 0.0 {
        cands.push(DetectCandidate { engine: "Krkr_Reg".into(), score, reasons });
    }

    // TXT / JSON / CSV
    for (id, ext, add) in [("TXT", ".txt", 20usize), ("JSON", ".json", 20), ("CSV", ".csv", 15)] {
        let c = ext_count(ext);
        if c > 0 {
            cands.push(DetectCandidate {
                engine: id.into(),
                score: (5 + c.min(add)) as f64,
                reasons: vec![format!("{ext} ×{c}")],
            });
        }
    }
    cands.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.engine.to_lowercase().cmp(&b.engine.to_lowercase())));
    cands
}

/// 根据目录内容选择引擎 ID；无法判断时默认 TXT。
pub fn detect_engine_id(root: &Path, explicit: &str) -> String {
    let e = explicit.trim();
    if !e.is_empty() && !e.eq_ignore_ascii_case("auto") && !e.eq_ignore_ascii_case("选择引擎") {
        return normalize_engine_id(e);
    }
    autodetect(root).into_iter().next().map(|c| c.engine).unwrap_or_else(|| "TXT".into())
}

pub fn normalize_engine_id(e: &str) -> String {
    let low = e.trim().to_lowercase();
    match low.as_str() {
        "unity" | "unity（深度提取）" => "Unity".into(),
        "rpgmv" | "rpg" | "rpgmaker" | "rpg maker mv/mz" | "rpgmaker mv/mz" => "RPGMV".into(),
        "json" => "JSON".into(),
        "csv" | "tsv" => "CSV".into(),
        "txt" | "text" => "TXT".into(),
        "krkr" | "krkr_reg" | "kirikiri" | "kirikiri（xp3）" | "kiri kiri" => "Krkr_Reg".into(),
        _ => {
            if e.contains("Unity") {
                "Unity".into()
            } else if e.to_uppercase().contains("RPG") {
                "RPGMV".into()
            } else {
                "TXT".into()
            }
        }
    }
}

fn add_entry(entries: &mut Map<String, Value>, text: &str, opts: &LocalizeOptions) {
    let t = text.trim_matches(|c: char| {
        matches!(c, '\u{feff}' | '\0' | '\r' | '\n' | '\t' | ' ' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{ad}')
    });
    if t.is_empty() || t.chars().count() < opts.min_len {
        return;
    }
    if opts.filter_enabled && !TextQualityFilter::accept(t, &opts.filter_mode).0 {
        return;
    }
    entries.entry(t.to_string()).or_insert_with(|| Value::String(String::new()));
}

pub fn extract(root: &Path, engine: &str, opts: &LocalizeOptions) -> Result<ExtractOutcome, String> {
    if !root.is_dir() {
        return Err(format!("游戏目录不存在: {}", root.display()));
    }
    let engine = detect_engine_id(root, engine);
    let mut out = ExtractOutcome { engine: engine.clone(), ..Default::default() };
    match engine.as_str() {
        "Unity" => extract_unity(root, &mut out, opts),
        "RPGMV" => {
            let e = extract::extract(
                root,
                &ExtractOptions {
                    engine: ExtractEngine::RpgMaker,
                    min_len: opts.min_len,
                    filter_enabled: opts.filter_enabled,
                    filter_mode: opts.filter_mode.clone(),
                    ..Default::default()
                },
            )?;
            for line in e.lines {
                out.entries.entry(line).or_insert_with(|| Value::String(String::new()));
            }
            out.files = e.stat.files_scanned;
        }
        "JSON" => extract_json_files(root, &mut out, opts),
        "CSV" => extract_csv_files(root, &mut out, opts),
        "Krkr_Reg" => extract_krkr(root, &mut out, opts),
        _ => extract_txt_files(root, &mut out, opts),
    }
    Ok(out)
}

fn walk_files(root: &Path, max_depth: usize) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    fn rec(root: &Path, dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<(PathBuf, String)>) {
        if depth > max_depth {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if is_skip_dir(&name) {
                    continue;
                }
                rec(root, &p, depth + 1, max_depth, out);
            } else if p.is_file() {
                if matches!(name.to_lowercase().as_str(), "output_log.txt" | "player.log" | "player-prev.log" | "error.log" | "boot.config" | "global-metadata.dat") {
                    continue;
                }
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push((p, rel));
            }
        }
    }
    rec(root, root, 0, max_depth, &mut out);
    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

fn extract_json_files(root: &Path, out: &mut ExtractOutcome, opts: &LocalizeOptions) {
    for (path, _) in walk_files(root, 12) {
        if path.extension().map(|s| s.eq_ignore_ascii_case("json")).unwrap_or(false) {
            if let Ok(raw) = fs::read(&path) {
                if raw.len() > 64 * 1024 * 1024 {
                    continue;
                }
                if let Some((text, _)) = decode_bytes(&raw) {
                    if let Ok(v) = serde_json::from_str::<Value>(&text) {
                        out.files += 1;
                        walk_json_strings(&v, &mut out.entries, opts);
                    }
                }
            }
        }
    }
}

fn walk_json_strings(v: &Value, entries: &mut Map<String, Value>, opts: &LocalizeOptions) {
    match v {
        Value::String(s) => add_entry(entries, s, opts),
        Value::Array(a) => a.iter().for_each(|x| walk_json_strings(x, entries, opts)),
        Value::Object(m) => m.values().for_each(|x| walk_json_strings(x, entries, opts)),
        _ => {}
    }
}

fn extract_csv_files(root: &Path, out: &mut ExtractOutcome, opts: &LocalizeOptions) {
    for (path, _) in walk_files(root, 12) {
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if ext != "csv" && ext != "tsv" {
            continue;
        }
        let Ok(raw) = fs::read(&path) else { continue };
        if raw.len() > 64 * 1024 * 1024 {
            continue;
        }
        let Some((text, _)) = decode_bytes(&raw) else { continue };
        out.files += 1;
        let delim = if ext == "tsv" { '\t' } else { ',' };
        for line in text.lines() {
            for cell in split_csv_line(line, delim) {
                add_entry(&mut out.entries, &cell, opts);
            }
        }
    }
}

fn extract_txt_files(root: &Path, out: &mut ExtractOutcome, opts: &LocalizeOptions) {
    const EXTS: &[&str] = &["txt", "ks", "scr", "asm", "ast", "spt", "script", "rpy", "xml", "yaml", "yml", "ini"];
    for (path, _) in walk_files(root, 12) {
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if !EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Ok(raw) = fs::read(&path) else { continue };
        if raw.len() > 64 * 1024 * 1024 {
            continue;
        }
        let Some((text, _)) = decode_bytes(&raw) else { continue };
        out.files += 1;
        for line in text.lines() {
            let line = line.trim();
            if extract::is_valid_text(line, opts.min_len) {
                add_entry(&mut out.entries, line, opts);
            }
        }
    }
}

fn extract_krkr(root: &Path, out: &mut ExtractOutcome, opts: &LocalizeOptions) {
    // 散装脚本
    for (path, _) in walk_files(root, 12) {
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "ks" | "tjs" | "txt") {
            continue;
        }
        let Ok(raw) = fs::read(&path) else { continue };
        let Some((text, _)) = decode_bytes(&raw) else { continue };
        out.files += 1;
        for line in text.lines() {
            let line = line.trim();
            if extract::is_valid_text(line, opts.min_len) {
                add_entry(&mut out.entries, line, opts);
            }
        }
    }
    if !opts.include_xp3 {
        return;
    }
    // XP3 解包后扫描文本
    let archives: Vec<(PathBuf, String)> = walk_files(root, 8)
        .into_iter()
        .filter(|(p, _)| p.extension().map(|s| s.eq_ignore_ascii_case("xp3")).unwrap_or(false))
        .collect();
    for (path, rel) in archives {
        let temp = xp3_temp_dir(root, &rel);
        let _ = fs::remove_dir_all(&temp);
        match Xp3Archive::open(&path).and_then(|a| a.extract_to(&temp)) {
            Ok(_) => {
                out.files += 1;
                for (fp, _) in walk_files(&temp, 12) {
                    let ext = fp.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                    if !matches!(ext.as_str(), "ks" | "tjs" | "txt" | "csv" | "json") {
                        continue;
                    }
                    let Ok(raw) = fs::read(&fp) else { continue };
                    let Some((text, _)) = decode_bytes(&raw) else { continue };
                    if ext == "json" {
                        if let Ok(v) = serde_json::from_str::<Value>(&text) {
                            walk_json_strings(&v, &mut out.entries, opts);
                        }
                    } else if ext == "csv" {
                        for line in text.lines() {
                            for cell in split_csv_line(line, ',') {
                                add_entry(&mut out.entries, &cell, opts);
                            }
                        }
                    } else {
                        for line in text.lines() {
                            let line = line.trim();
                            if extract::is_valid_text(line, opts.min_len) {
                                add_entry(&mut out.entries, line, opts);
                            }
                        }
                    }
                }
            }
            Err(e) => out.errors.push(format!("{rel}: {e}")),
        }
    }
}

fn xp3_temp_dir(root: &Path, rel: &str) -> PathBuf {
    use md5::{Digest, Md5};
    let tag = format!("{:x}", Md5::digest(format!("{}-{rel}", root.display()).as_bytes()));
    std::env::temp_dir().join(format!("mtool_xp3_{}", &tag[..12]))
}

// ==================== Unity 深度提取 ====================

const UNITY_TEXT_EXTS: &[&str] = &[
    "txt", "json", "csv", "tsv", "xml", "yaml", "yml", "ini", "cfg", "conf", "po", "lang",
    "loc", "locale", "bytes", "asset", "lua", "js", "mjs", "ts", "text", "template", "html",
    "htm", "md", "properties",
];
const UNITY_BINARY_EXTS: &[&str] = &[
    "assets", "ress", "resource", "bundle", "unity3d", "sharedassets", "data", "dat", "level", "bin",
];

fn extract_unity(root: &Path, out: &mut ExtractOutcome, opts: &LocalizeOptions) {
    let mut files: Vec<(PathBuf, String, u64)> = Vec::new();
    for (p, rel) in walk_files(root, 12) {
        let low = rel.to_lowercase();
        let name_low = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        // 排除提取产物 / 翻译文件
        if low.contains("_mtool_output") || name_low.ends_with(".translated.json") || name_low.ends_with("_meta.json") {
            continue;
        }
        let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if ext == "bin" && size > 16 * 1024 * 1024 {
            continue;
        }
        let interesting = UNITY_TEXT_EXTS.contains(&ext.as_str())
            || UNITY_BINARY_EXTS.contains(&ext.as_str())
            || name_low.ends_with("_data")
            || name_low == "globalgamemanagers"
            || name_low == "main data"
            || name_low.ends_with(".dll") && low.contains("/managed/");
        let localization_name = ["local", "locale", "lang", "language", "string", "dialog", "dialogue", "text", "message", "subtitle", "translation", "i18n", "l10n", "story", "scenario", "script", "csv", "json"]
            .iter()
            .any(|k| name_low.contains(k));
        if interesting && size <= 512 * 1024 * 1024 {
            files.push((p, rel, size));
        } else if opts.deep && size <= 16 * 1024 * 1024 && localization_name {
            files.push((p, rel, size));
        }
    }
    files.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let mut extracted = Extracted::default();
    let eopts = ExtractOptions {
        min_len: opts.min_len,
        filter_enabled: opts.filter_enabled,
        filter_mode: opts.filter_mode.clone(),
        ..Default::default()
    };
    for (path, rel, _) in files {
        let Ok(raw) = fs::read(&path) else { continue };
        if raw.is_empty() {
            continue;
        }
        let low = rel.to_lowercase();
        let name_low = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if low.contains("/managed/") && ext == "dll" {
            out.files += 1;
            let entries = parse_us_heap_entries(&raw);
            for (_, text) in entries {
                if text.chars().count() >= opts.min_len && textish(&text) {
                    add_entry(&mut out.entries, &text, opts);
                }
            }
            continue;
        }
        if UNITY_TEXT_EXTS.contains(&ext.as_str()) || looks_like_text_file(&raw) {
            if let Some((text, _)) = decode_bytes(&raw) {
                if textish(&text) {
                    out.files += 1;
                    if ext == "json" {
                        if let Ok(v) = serde_json::from_str::<Value>(&text) {
                            walk_json_strings(&v, &mut out.entries, opts);
                            continue;
                        }
                    }
                    if ext == "csv" || ext == "tsv" {
                        let delim = if ext == "tsv" { '\t' } else { ',' };
                        for line in text.lines() {
                            for cell in split_csv_line(line, delim) {
                                add_entry(&mut out.entries, &cell, opts);
                            }
                        }
                        continue;
                    }
                    static RE_QUOTED: LazyLock<Regex> =
                        LazyLock::new(|| Regex::new(r#"(?<!\\)["']([^"'\n\r]{2,})["']"#).unwrap());
                    for line in text.lines() {
                        for cap in RE_QUOTED.captures_iter(line) {
                            if let Some(m) = cap.get(1) {
                                add_entry(&mut out.entries, m.as_str(), opts);
                            }
                        }
                        let l = line.trim();
                        if extract::is_valid_text(l, opts.min_len) {
                            add_entry(&mut out.entries, l, opts);
                        }
                    }
                    continue;
                }
            }
        }
        let is_unity_binary = UNITY_BINARY_EXTS.contains(&ext.as_str())
            || name_low.starts_with("sharedassets")
            || name_low.starts_with("level")
            || name_low.starts_with("globalgamemanagers")
            || low.contains("/resources.assets")
            || name_low.ends_with("_data")
            || name_low == "main data";
        if is_unity_binary {
            out.files += 1;
            let before = out.entries.len();
            if !matches!(ext.as_str(), "ress" | "resource") {
                let require_extract = extracted.lines.len();
                extract::scan_prefixed(&raw, &mut extracted, &eopts);
                for line in extracted.lines.iter().skip(require_extract) {
                    add_entry(&mut out.entries, line, opts);
                }
            }
            if opts.deep && !matches!(ext.as_str(), "assets" | "sharedassets") {
                let prior = extracted.lines.len();
                extract::scan_utf16_runs(&raw, &mut extracted, &eopts);
                for line in extracted.lines.iter().skip(prior) {
                    add_entry(&mut out.entries, line, opts);
                }
                let prior = extracted.lines.len();
                crate_scan_raw_runs(&raw, &mut extracted, &eopts);
                for line in extracted.lines.iter().skip(prior) {
                    add_entry(&mut out.entries, line, opts);
                }
            }
            let _ = before;
        }
    }
}

fn crate_scan_raw_runs(data: &[u8], out: &mut Extracted, opts: &ExtractOptions) {
    // 复用 extract 的扫描入口：先尝试 UTF-8 / Shift_JIS 可打印 run
    let mut start = 0usize;
    let min_run = (12).max(opts.min_len * 2);
    let flush = |slice: &[u8], out: &mut Extracted| {
        if slice.len() < min_run {
            return;
        }
        let candidate = match std::str::from_utf8(slice) {
            Ok(s) => s.to_string(),
            Err(_) => {
                let (cow, _, err) = encoding_rs::SHIFT_JIS.decode(slice);
                if err {
                    return;
                }
                cow.into_owned()
            }
        };
        let t = candidate.trim();
        if t.chars().count() < opts.min_len || !textish(t) {
            return;
        }
        let n = t.chars().count().max(1) as f32;
        let kana = t.chars().filter(|c| ('\u{3040}'..='\u{30ff}').contains(c)).count();
        let cjk = t.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count();
        let ok = t.is_ascii() || (kana >= 2 && kana as f32 / n >= 0.12 && n >= 6.0) || (cjk >= 4 && cjk as f32 / n >= 0.5);
        if !ok {
            return;
        }
        if opts.filter_enabled && !TextQualityFilter::accept(t, &opts.filter_mode).0 {
            return;
        }
        if out.seen.insert(t.to_string()) {
            out.lines.push(t.to_string());
        }
    };
    for i in 0..data.len() {
        let b = data[i];
        let printable = (0x20..=0x7e).contains(&b) || b >= 0xc0 || matches!(b, 9 | 10 | 13);
        if !printable {
            flush(&data[start..i], out);
            start = i + 1;
        }
    }
    flush(&data[start..], out);
}

fn looks_like_text_file(raw: &[u8]) -> bool {
    let head = &raw[..raw.len().min(8192)];
    if head.is_empty() {
        return false;
    }
    if head.contains(&0) && !(head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff])) {
        return false;
    }
    decode_bytes(head).map(|(t, _)| textish(&t)).unwrap_or(false)
}

// ==================== .NET #US 堆 ====================

fn u16_le(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn u32_le(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// 定位 PE/.NET 程序集的 #US（用户字符串）堆，返回 (文件偏移, 大小)。
pub fn locate_us_heap(raw: &[u8]) -> Option<(usize, usize)> {
    if raw.len() < 0x40 || &raw[..2] != b"MZ" {
        return None;
    }
    let e_lfanew = u32_le(raw, 0x3c)? as usize;
    if raw.get(e_lfanew..e_lfanew + 4)? != b"PE\0\0" {
        return None;
    }
    let coff = e_lfanew + 4;
    let nsec = u16_le(raw, coff + 2)? as usize;
    let opt_size = u16_le(raw, coff + 16)? as usize;
    let opt = coff + 20;
    let magic = u16_le(raw, opt)?;
    let dd = opt + if magic == 0x20b { 112 } else { 96 };
    let clr_rva = u32_le(raw, dd + 14 * 8)?;
    if clr_rva == 0 {
        return None;
    }
    let sec_tab = opt + opt_size;
    let rva2off = |rva: u32| -> Option<usize> {
        for i in 0..nsec {
            let s = sec_tab + i * 40;
            if s + 24 > raw.len() {
                break;
            }
            let va = u32_le(raw, s + 12)?;
            let rs = u32_le(raw, s + 8)?.max(1);
            if va <= rva && rva < va.saturating_add(rs) {
                let pr = u32_le(raw, s + 20)?;
                return Some((pr + (rva - va)) as usize);
            }
        }
        None
    };
    let clr_off = rva2off(clr_rva)?;
    if clr_off + 12 > raw.len() {
        return None;
    }
    let meta_rva = u32_le(raw, clr_off + 8)?;
    let meta_off = rva2off(meta_rva)?;
    if raw.get(meta_off..meta_off + 4)? != b"BSJB" {
        return None;
    }
    let ver_len = u32_le(raw, meta_off + 12)? as usize;
    let mut p = meta_off + 16 + ver_len;
    if p + 4 > raw.len() {
        return None;
    }
    let nstreams = u16_le(raw, p + 2)? as usize;
    p += 4;
    for _ in 0..nstreams {
        if p + 8 > raw.len() {
            break;
        }
        let off = u32_le(raw, p)? as usize;
        let size = u32_le(raw, p + 4)? as usize;
        let name_start = p + 8;
        let mut q = name_start;
        while q < raw.len() && raw[q] != 0 {
            q += 1;
        }
        let name = String::from_utf8_lossy(&raw[name_start..q]).to_string();
        p = q + 1;
        let rel = p - meta_off;
        p = meta_off + ((rel + 3) & !3);
        if name == "#US" {
            let abs = meta_off + off;
            if abs <= raw.len() {
                return Some((abs, size.min(raw.len() - abs)));
            }
        }
    }
    None
}

/// 遍历 #US 堆条目：返回 (条目起始偏移, 头部字节数, 总长度, 文本)。
pub fn iter_us_entries(heap: &[u8]) -> Vec<(usize, usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < heap.len() {
        let b = heap[i];
        let (ln, hdr) = if b & 0x80 == 0 {
            ((b & 0x7f) as usize, 1usize)
        } else if b & 0xc0 == 0x80 {
            if i + 1 >= heap.len() {
                break;
            }
            ((((b & 0x3f) as usize) << 8) | heap[i + 1] as usize, 2usize)
        } else {
            if i + 3 >= heap.len() {
                break;
            }
            ((((b & 0x3f) as usize) << 24) | ((heap[i + 1] as usize) << 16) | ((heap[i + 2] as usize) << 8) | heap[i + 3] as usize, 4usize)
        };
        if ln == 0 {
            i += hdr;
            continue;
        }
        if i + hdr + ln > heap.len() {
            break;
        }
        let mut data = &heap[i + hdr..i + hdr + ln];
        if data.len() % 2 == 1 {
            data = &data[..data.len() - 1];
        }
        let mut text = decode_utf16(data, true);
        if text.ends_with('\0') || text.ends_with('\u{1}') {
            text.pop();
        }
        let start = i;
        i += hdr + ln;
        if !text.trim().is_empty() {
            out.push((start, hdr, ln, text));
        }
    }
    out
}

pub fn parse_us_heap_entries(raw: &[u8]) -> Vec<(usize, String)> {
    let Some((off0, size)) = locate_us_heap(raw) else { return Vec::new() };
    if off0 + size > raw.len() {
        return Vec::new();
    }
    iter_us_entries(&raw[off0..off0 + size])
        .into_iter()
        .map(|(start, _, _, text)| (start, text))
        .collect()
}

fn is_protected_literal(s: &str) -> bool {
    s.is_ascii()
        || crate::text::is_ascii_identifier(s)
        || crate::text::is_short_word(s)
        || s.trim().chars().all(|c| c.is_ascii())
}

/// 原位覆写 #US 堆字符串常量（等长覆写，译文更长则跳过）。
pub fn patch_dotnet_us_heap(
    dll_path: &Path,
    translations: &Map<String, Value>,
) -> (usize, usize, Vec<String>, bool) {
    let Ok(mut raw) = fs::read(dll_path) else { return (0, 0, Vec::new(), false) };
    let Some((off0, size)) = locate_us_heap(&raw) else { return (0, 0, Vec::new(), false) };
    if off0 + size > raw.len() {
        return (0, 0, Vec::new(), false);
    }
    let mut heap = raw[off0..off0 + size].to_vec();
    let entries = iter_us_entries(&heap);
    let mut replaced = 0usize;
    let mut skipped = 0usize;
    let mut samples = Vec::new();
    for (start, hdr, ln, text) in entries {
        let Some(dst) = translation_for(translations, &text) else { continue };
        if dst.is_empty() || dst == text {
            continue;
        }
        if is_protected_literal(&text) {
            skipped += 1;
            if samples.len() < 30 {
                samples.push(format!("[标识符]{}", text.chars().take(36).collect::<String>()));
            }
            continue;
        }
        let blob_at = start + hdr;
        if blob_at + ln > heap.len() || ln == 0 {
            continue;
        }
        let flag = heap[blob_at + ln - 1];
        let usable = ln - 1;
        let tb = encode_utf16_bytes(dst, true);
        if tb.len() > usable {
            skipped += 1;
            if samples.len() < 30 {
                samples.push(text.chars().take(40).collect());
            }
            continue;
        }
        let mut newblob = tb;
        let spaces = (usable - newblob.len()) / 2;
        for _ in 0..spaces {
            newblob.extend_from_slice(&[0x20, 0x00]);
        }
        newblob.push(flag);
        if newblob.len() != ln {
            skipped += 1;
            continue;
        }
        heap[blob_at..blob_at + ln].copy_from_slice(&newblob);
        replaced += 1;
    }
    let changed = replaced > 0;
    if changed {
        raw[off0..off0 + size].copy_from_slice(&heap);
        let _ = fs::write(dll_path, &raw);
    }
    (replaced, skipped, samples, changed)
}

/// 原位覆写 Unity 序列化资源里 int32 长度前缀文本串（等长安全）。
pub fn patch_serialized_text_blobs(
    asset_path: &Path,
    translations: &Map<String, Value>,
) -> (usize, usize, Vec<String>, bool) {
    let Ok(mut data) = fs::read(asset_path) else { return (0, 0, Vec::new(), false) };
    let n = data.len();
    let mut i = 0usize;
    let mut replaced = 0usize;
    let mut skipped = 0usize;
    let mut samples = Vec::new();
    while i + 4 <= n {
        let ln = u32_le(&data, i).unwrap_or(0) as usize;
        if (1..=8192).contains(&ln) && i + 4 + ln <= n {
            let b = &data[i + 4..i + 4 + ln];
            let (s_opt, enc): (Option<String>, &str) = if let Ok(s) = std::str::from_utf8(b) {
                (Some(s.to_string()), "utf-8")
            } else if ln % 2 == 0 {
                let s = decode_utf16(b, true);
                if s.contains('\u{fffd}') {
                    (None, "")
                } else {
                    (Some(s), "utf-16-le")
                }
            } else {
                (None, "")
            };
            if let Some(s) = s_opt {
                if let Some(t) = translation_for(translations, &s) {
                    if !t.is_empty() && t != s {
                        if is_protected_literal(&s) {
                            skipped += 1;
                            if samples.len() < 30 {
                                samples.push(format!("[标识符/短词]{}", s.chars().take(36).collect::<String>()));
                            }
                        } else if enc == "utf-8" {
                            let tb = t.as_bytes();
                            if tb.len() <= ln {
                                let mut blob = tb.to_vec();
                                blob.resize(ln, b' ');
                                data[i + 4..i + 4 + ln].copy_from_slice(&blob);
                                replaced += 1;
                            } else {
                                skipped += 1;
                                if samples.len() < 30 {
                                    samples.push(format!("[译文过长]{}", s.chars().take(36).collect::<String>()));
                                }
                            }
                        } else {
                            let tb = encode_utf16_bytes(t, true);
                            if tb.len() <= ln {
                                let mut blob = tb;
                                let spaces = (ln - blob.len()) / 2;
                                for _ in 0..spaces {
                                    blob.extend_from_slice(&[0x20, 0x00]);
                                }
                                blob.resize(ln, 0x20);
                                data[i + 4..i + 4 + ln].copy_from_slice(&blob);
                                replaced += 1;
                            } else {
                                skipped += 1;
                                if samples.len() < 30 {
                                    samples.push(format!("[译文过长]{}", s.chars().take(36).collect::<String>()));
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    let changed = replaced > 0;
    if changed {
        let _ = fs::write(asset_path, &data);
    }
    (replaced, skipped, samples, changed)
}

// ==================== 文本值替换与回写 ====================

const STRIP_INVISIBLE: &[char] = &['\u{feff}', '\0', '\r', '\n', '\t', ' ', '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{ad}'];

/// 剥掉 RPG Maker 控制码（`\n[1]`、`\C[0]`、`\n<...>` 等），便于与译文键对齐。
pub fn norm_rpgmv_ctrl(s: &str) -> String {
    static RE1: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\[VvNnIiCcGgPpJjSsFfBbAaKk]\s*\[\s*\d+\s*\]").unwrap());
    static RE2: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\[VvNnIiCcGgPpJjSsFfBbAaKk]").unwrap());
    static RE3: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\n<[^>]+>").unwrap());
    static RE4: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\[<>.\|!~$?#* ]").unwrap());
    let s = RE1.replace_all(s, "");
    let s = RE3.replace_all(&s, "");
    let s = RE4.replace_all(&s, "");
    let s = RE2.replace_all(&s, "");
    s.trim().to_string()
}

pub fn replace_json_values(obj: &mut Value, translations: &Map<String, Value>) -> usize {
    fn walk(o: &mut Value, translations: &Map<String, Value>, depth: usize, n: &mut usize) {
        if depth > 64 {
            return;
        }
        match o {
            Value::Object(map) => {
                let keys: Vec<String> = map.keys().cloned().collect();
                for k in keys {
                    let mut repl: Option<String> = None;
                    let mut recurse = false;
                    if let Some(v) = map.get_mut(&k) {
                        if let Value::String(s) = v {
                            let stripped = s.trim_matches(STRIP_INVISIBLE).to_string();
                            let mut dst = translation_for(translations, &stripped).filter(|d| !d.is_empty() && *d != s.as_str()).map(|d| d.to_string());
                            if dst.is_none() {
                                let norm = norm_rpgmv_ctrl(&stripped);
                                if norm != stripped {
                                    dst = translation_for(translations, &norm).filter(|d| !d.is_empty() && *d != s.as_str()).map(|d| d.to_string());
                                }
                            }
                            if let Some(d) = dst {
                                repl = Some(d);
                                *n += 1;
                            }
                        } else {
                            recurse = true;
                        }
                        if let Some(d) = repl {
                            *v = Value::String(d);
                        }
                    }
                    if recurse {
                        if let Some(v) = map.get_mut(&k) {
                            walk(v, translations, depth + 1, n);
                        }
                    }
                }
            }
            Value::Array(arr) => {
                for v in arr.iter_mut() {
                    if let Value::String(s) = v {
                        let stripped = s.trim_matches(STRIP_INVISIBLE).to_string();
                        if let Some(d) = translation_for(translations, &stripped).filter(|d| !d.is_empty() && *d != s.as_str()) {
                            *v = Value::String(d.to_string());
                            *n += 1;
                        }
                    } else {
                        walk(v, translations, depth + 1, n);
                    }
                }
            }
            _ => {}
        }
    }
    let mut n = 0;
    walk(obj, translations, 0, &mut n);
    n
}

fn copy_tree(src: &Path, dst: &Path, out_abs: &Path) -> Result<usize, String> {
    let mut copied = 0usize;
    fn rec(src: &Path, dst: &Path, out_abs: &Path, copied: &mut usize) -> Result<(), String> {
        fs::create_dir_all(dst).map_err(|e| format!("创建目录失败 {}: {e}", dst.display()))?;
        let rd = fs::read_dir(src).map_err(|e| format!("读取目录失败 {}: {e}", src.display()))?;
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if is_skip_dir(&name) {
                    continue;
                }
                if fs::canonicalize(&p).ok().as_deref() == Some(out_abs) || p == out_abs {
                    continue;
                }
                rec(&p, &dst.join(&name), out_abs, copied)?;
            } else if p != out_abs {
                fs::copy(&p, dst.join(&name)).map_err(|er| format!("复制 {} 失败: {er}", p.display()))?;
                *copied += 1;
            }
        }
        Ok(())
    }
    rec(src, dst, out_abs, &mut copied)?;
    Ok(copied)
}

/// 散落文本文件回写：.json/.bytes 结构化替换，其余整行精确替换。
pub fn inject_text_files(out_dir: &Path, translations: &Map<String, Value>, _errors: &mut Vec<String>) -> usize {
    let mut total = 0usize;
    for (fp, rel) in walk_files(out_dir, 16) {
        let ext = fp.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "json" | "txt" | "csv" | "tsv" | "bytes") {
            continue;
        }
        let Ok(raw) = fs::read(&fp) else { continue };
        if raw.len() > 16 * 1024 * 1024 {
            continue;
        }
        let Some((text, enc)) = decode_bytes(&raw) else { continue };
        if !textish(&text) {
            continue;
        }
        let mut changed = 0usize;
        if matches!(ext.as_str(), "json" | "bytes") && text.trim_start().starts_with(['{', '[']) {
            if let Ok(mut obj) = serde_json::from_str::<Value>(&text) {
                changed = replace_json_values(&mut obj, translations);
                if changed > 0 {
                    let out = serde_json::to_string_pretty(&obj).unwrap_or_default();
                    let _ = fs::write(&fp, out);
                }
            }
        } else {
            let had_bom = raw.starts_with(&[0xef, 0xbb, 0xbf]);
            let mut out_lines = String::with_capacity(text.len());
            for line in text.split_inclusive('\n') {
                let (body, eol) = if let Some(b) = line.strip_suffix("\r\n") {
                    (b, "\r\n")
                } else if let Some(b) = line.strip_suffix('\n') {
                    (b, "\n")
                } else {
                    (line, "")
                };
                let key = body.trim_matches(STRIP_INVISIBLE);
                if let Some(dst) = translation_for(translations, key).filter(|d| !d.is_empty() && *d != key) {
                    out_lines.push_str(dst);
                    out_lines.push_str(eol);
                    changed += 1;
                } else {
                    out_lines.push_str(line);
                }
            }
            if changed > 0 {
                let enc_obj = match enc {
                    "utf-16-le" => encoding_rs::UTF_16LE,
                    "utf-16-be" => encoding_rs::UTF_16BE,
                    "gbk" => encoding_rs::GBK,
                    "shift_jis" => encoding_rs::SHIFT_JIS,
                    "big5" => encoding_rs::BIG5,
                    _ => encoding_rs::UTF_8,
                };
                let (bytes, _, _) = enc_obj.encode(&out_lines);
                let mut bytes = bytes.into_owned();
                if had_bom && enc != "utf-8" && enc != "utf-8-sig" {
                    // UTF-16 BOM 由 encoding_rs 保留；UTF-8 BOM 手动补
                } else if had_bom && !bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
                    let mut with = vec![0xef, 0xbb, 0xbf];
                    with.extend_from_slice(&bytes);
                    bytes = with;
                }
                let _ = fs::write(&fp, bytes);
            }
        }
        total += changed;
        let _ = rel;
    }
    total
}

pub fn inject(
    root: &Path,
    engine: &str,
    translations_path: &Path,
    out_dir: Option<&Path>,
    opts: &LocalizeOptions,
) -> Result<InjectOutcome, String> {
    if !root.is_dir() {
        return Err(format!("游戏目录不存在: {}", root.display()));
    }
    let engine = detect_engine_id(root, engine);
    let mut trans = load_translations(translations_path)?;
    crate::text::sanitize_translations(&mut trans);
    // 拆分分行译文（与内嵌汉化一致）
    if opts.split_lines {
        let mut extra = Map::new();
        for (k, _v) in trans.clone().iter() {
            let Some(dst) = translation_for(&trans, k) else { continue };
            if k.contains('\n') && dst.contains('\n') {
                let ls: Vec<&str> = k.split('\n').collect();
                let lt: Vec<&str> = dst.split('\n').collect();
                if ls.len() == lt.len() {
                    for (a, b) in ls.iter().zip(lt.iter()) {
                        if !a.is_empty() && !b.is_empty() && a != b && !trans.contains_key(*a) {
                            extra.insert(a.to_string(), Value::String(b.to_string()));
                        }
                    }
                }
            }
        }
        for (k, v) in extra {
            trans.entry(k).or_insert(v);
        }
    }
    let out_path = out_dir.map(|p| p.to_path_buf()).unwrap_or_else(|| root.join("_mtool_output"));
    let out_abs = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let _ = &out_abs;
    fs::create_dir_all(&out_path).map_err(|e| format!("创建输出目录失败: {e}"))?;
    let out_canon = fs::canonicalize(&out_path).unwrap_or_else(|_| out_path.clone());
    let files_copied = copy_tree(root, &out_path, &out_canon)?;
    let mut outcome = InjectOutcome {
        engine: engine.clone(),
        files: files_copied,
        out_dir: out_path.display().to_string(),
        ..Default::default()
    };
    match engine.as_str() {
        "Unity" => {
            // 1) Managed DLL #US 堆
            let mut dll_replaced = 0usize;
            let mut blob_replaced = 0usize;
            let mut scanned_assets = Vec::new();
            for (fp, rel) in walk_files(&out_path, 16) {
                let low = rel.to_lowercase();
                let ext = fp.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                if low.contains("/managed/") && ext == "dll" {
                    let (r, s, samples, _) = patch_dotnet_us_heap(&fp, &trans);
                    dll_replaced += r;
                    if s > 0 {
                        outcome.errors.push(format!("{rel}: #US 跳过 {s}（部分示例：{}）", samples.join(", ")));
                    }
                }
                if matches!(ext.as_str(), "assets" | "sharedassets" | "bundle" | "unity3d" | "data" | "dat" | "level" | "bin")
                    || low.ends_with("globalgamemanagers")
                    || low.contains("/resources.assets")
                {
                    if low.ends_with(".ress") || low.ends_with(".resource") {
                        continue;
                    }
                    if fs::metadata(&fp).map(|m| m.len() <= 128 * 1024 * 1024).unwrap_or(false) {
                        scanned_assets.push(fp.clone());
                    }
                }
            }
            for fp in scanned_assets {
                let (r, _, _, _) = patch_serialized_text_blobs(&fp, &trans);
                blob_replaced += r;
            }
            let text_replaced = inject_text_files(&out_path, &trans, &mut outcome.errors);
            outcome.replaced = dll_replaced + blob_replaced + text_replaced;
            outcome.dll_replaced = Some(dll_replaced);
            outcome.blob_replaced = Some(blob_replaced);
            outcome.text_replaced = Some(text_replaced);
        }
        "RPGMV" => {
            let mut total = 0usize;
            for (fp, rel) in walk_files(&out_path, 16) {
                if fp.extension().map(|s| s.eq_ignore_ascii_case("json")).unwrap_or(false) {
                    let Ok(raw) = fs::read(&fp) else { continue };
                    let Ok(mut val) = serde_json::from_slice::<Value>(&raw) else { continue };
                    let n = replace_json_values(&mut val, &trans);
                    if n > 0 {
                        if let Ok(s) = serde_json::to_string(&val) {
                            let _ = fs::write(&fp, s);
                            total += n;
                        }
                    }
                    let _ = rel;
                }
            }
            outcome.replaced = total;
        }
        "Krkr_Reg" => {
            let mut total = inject_text_files(&out_path, &trans, &mut outcome.errors);
            if opts.include_xp3 {
                let archives: Vec<(PathBuf, String)> = walk_files(&out_path, 8)
                    .into_iter()
                    .filter(|(p, _)| p.extension().map(|s| s.eq_ignore_ascii_case("xp3")).unwrap_or(false))
                    .collect();
                for (archive, rel) in archives {
                    let temp = xp3_temp_dir(&out_path, &rel);
                    let _ = fs::remove_dir_all(&temp);
                    match Xp3Archive::open(&archive).and_then(|a| a.extract_to(&temp)) {
                        Ok(_) => {
                            let inner = inject_text_files(&temp, &trans, &mut outcome.errors);
                            if inner > 0 {
                                let tmp_archive = archive.with_extension("xp3.tmp");
                                match crate::xp3::pack_dir(&temp, &tmp_archive, 9) {
                                    Ok(_) => {
                                        if fs::rename(&tmp_archive, &archive).is_ok() {
                                            total += inner;
                                        }
                                    }
                                    Err(e) => outcome.errors.push(format!("{rel}: 重新打包失败 {e}")),
                                }
                            }
                        }
                        Err(e) => outcome.errors.push(format!("{rel}: {e}")),
                    }
                    let _ = fs::remove_dir_all(&temp);
                }
            }
            outcome.replaced = total;
        }
        _ => {
            let mut errors = Vec::new();
            let total = inject_text_files(&out_path, &trans, &mut errors);
            outcome.errors.extend(errors);
            outcome.replaced = total;
        }
    }
    Ok(outcome)
}

/// 在备份目录存在时恢复原始文件（与内嵌汉化兼容）。
pub fn restore_backup(root: &Path) -> Result<usize, String> {
    let br = root.join(BACKUP_DIR);
    embed::restore_rpgmaker(root).map(|n| {
        let _ = br;
        n
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("mtool-localize-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn norm_ctrl_codes() {
        assert_eq!(norm_rpgmv_ctrl("\\C[0]你好\\N[1]"), "你好");
        assert_eq!(norm_rpgmv_ctrl("\\n<size=20>文本"), "文本");
    }

    #[test]
    fn json_extract_inject_roundtrip() {
        let root = tmp("json");
        fs::write(root.join("strings.json"), r#"{"menu":{"start":"はじめから"}}"#).unwrap();
        let opts = LocalizeOptions::default();
        let extracted = extract(&root, "auto", &opts).unwrap();
        assert_eq!(extracted.engine, "JSON");
        assert!(extracted.entries.contains_key("はじめから"));
        let trans = root.join("trans.json");
        fs::write(&trans, r#"{"はじめから":"开始游戏"}"#).unwrap();
        let out = root.join("out");
        let res = inject(&root, "JSON", &trans, Some(&out), &opts).unwrap();
        assert_eq!(res.replaced, 1);
        let v: Value = serde_json::from_str(&fs::read_to_string(out.join("strings.json")).unwrap()).unwrap();
        assert_eq!(v["menu"]["start"], "开始游戏");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn text_files_line_inject() {
        let root = tmp("txt");
        fs::write(root.join("a.txt"), "こんにちは\nさようなら\n").unwrap();
        let opts = LocalizeOptions::default();
        let ex = extract(&root, "TXT", &opts).unwrap();
        assert!(ex.entries.contains_key("こんにちは"));
        let trans = root.join("trans.json");
        fs::write(&trans, r#"{"こんにちは":"你好"}"#).unwrap();
        let out = root.join("out");
        let res = inject(&root, "TXT", &trans, Some(&out), &opts).unwrap();
        assert_eq!(res.replaced, 1);
        assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "你好\nさようなら\n");
        let _ = fs::remove_dir_all(&root);
    }
}