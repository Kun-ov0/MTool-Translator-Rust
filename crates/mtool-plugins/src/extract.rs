//! 游戏文本提取核心（移植自 `plugins/extract_unity_rpgmaker.py` 的 TextExtractorCore）。
//!
//! 支持 Unity（StreamingAssets / Resources / *_Data 核心资产二进制 / 深度扫描）与
//! RPG Maker MV/MZ（www/data 事件指令结构 + 数据库字段），并支持 9 种导出格式。

use crate::text::{decode_bytes, textish, TextQualityFilter};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractEngine {
    Auto,
    Unity,
    RpgMaker,
}

impl ExtractEngine {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "auto" | "自动" => Some(Self::Auto),
            "unity" => Some(Self::Unity),
            "rpgmaker" | "rpg" | "rpgmv" | "rpgmaker_mv" | "rpg maker mv/mz" => Some(Self::RpgMaker),
            _ => None,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Unity => "unity",
            Self::RpgMaker => "rpgmaker",
        }
    }
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "自动检测",
            Self::Unity => "Unity",
            Self::RpgMaker => "RPG Maker MV/MZ",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub engine: ExtractEngine,
    pub min_len: usize,
    pub skip_translated: bool,
    pub deep: bool,
    pub filter_enabled: bool,
    pub filter_mode: String,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            engine: ExtractEngine::Auto,
            min_len: 2,
            skip_translated: true,
            deep: false,
            filter_enabled: false,
            filter_mode: "标准".into(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExtractStat {
    pub files_scanned: usize,
    pub lines: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Extracted {
    /// 保序去重的原文列表（lines / paragraphs）。
    pub lines: Vec<String>,
    pub seen: HashSet<String>,
    pub engine: &'static str,
    pub stat: ExtractStat,
}

impl Extracted {
    fn add(&mut self, text: &str, opts: &ExtractOptions) {
        let t = text.trim_matches(|c: char| {
            matches!(
                c,
                '\u{feff}' | '\0' | '\r' | '\n' | '\t' | ' ' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{ad}'
            )
        });
        if t.is_empty() || t.chars().count() < opts.min_len {
            return;
        }
        if opts.filter_enabled && !TextQualityFilter::accept(t, &opts.filter_mode).0 {
            return;
        }
        if self.seen.insert(t.to_string()) {
            self.lines.push(t.to_string());
        }
    }
}

/// 检测游戏引擎，返回 `(显示名, 引擎 ID)`。
pub fn detect_engine(game_dir: &Path) -> Option<(&'static str, &'static str)> {
    if !game_dir.is_dir() {
        return None;
    }
    let mut root_names = Vec::new();
    if let Ok(rd) = fs::read_dir(game_dir) {
        for e in rd.flatten() {
            if let Some(n) = e.file_name().to_str() {
                root_names.push(n.to_lowercase());
            }
        }
    }
    let has = |n: &str| root_names.iter().any(|x| x == n);
    let has_prefix = |p: &str| root_names.iter().any(|x| x.starts_with(p));
    let mut has_data_dir = false;
    if let Ok(rd) = fs::read_dir(game_dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                if let Some(n) = e.file_name().to_str() {
                    if n.to_lowercase().ends_with("_data") {
                        has_data_dir = true;
                        break;
                    }
                }
            }
        }
    }
    let unity_strong = has_data_dir
        || has("unityplayer.dll")
        || has("gameassembly.dll")
        || has_prefix("unitycrashhandler")
        || game_dir.join("MonoBleedingEdge").is_dir()
        || game_dir.join("il2cpp_data").is_dir()
        || game_dir.join("globalgamemanagers").is_file();
    if unity_strong {
        return Some(("Unity", "unity"));
    }
    // 递归查找 .assets / .unity3d（限制深度避免全盘扫描）
    let mut found_asset = false;
    fn scan_assets(dir: &Path, depth: usize, found: &mut bool) {
        if *found || depth > 6 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                    if n.starts_with('.') || n == "node_modules" {
                        continue;
                    }
                }
                scan_assets(&p, depth + 1, found);
            } else if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                if ext.eq_ignore_ascii_case("assets") || ext.eq_ignore_ascii_case("unity3d") {
                    *found = true;
                    return;
                }
            }
        }
    }
    scan_assets(game_dir, 0, &mut found_asset);
    if found_asset {
        return Some(("Unity", "unity"));
    }
    let rpg_data = game_dir.join("www").join("data");
    if rpg_data.is_dir() || has_map_json(&rpg_data) {
        return Some(("RPG Maker MV/MZ", "rpgmaker"));
    }
    let www = game_dir.join("www");
    if game_dir.join("package.json").is_file()
        && www.is_dir()
        && (www.join("data").join("System.json").is_file() || has_map_json(&www.join("data")))
    {
        return Some(("RPG Maker MV/MZ", "rpgmaker"));
    }
    None
}

fn has_map_json(data_dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(data_dir) else { return false };
    rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.starts_with("map") && n.ends_with(".json") && e.path().is_file()
    })
}

/// 判断文本是否值得提取（提取核心的确定性过滤规则）。
pub fn is_valid_text(text: &str, min_len: usize) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().count() < min_len {
        return false;
    }
    if text.chars().any(|c| {
        let u = c as u32;
        u < 0x09 || (0x0b..=0x0c).contains(&u) || (0x0e..=0x1f).contains(&u) || u == 0x7f
    }) {
        return false;
    }
    static RE_CJK_KANA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\u{4e00}-\u{9fff}\u{3040}-\u{30ff}]").unwrap());
    static RE_ALNUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9]").unwrap());
    static RE_HALF_SYMBOL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"[?@#$%^&*()\[\]{}<>~|;,_:\.`\\+\-/]"#).unwrap());
    static RE_JP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\u{3040}-\u{30ff}\u{4e00}-\u{9fff}]").unwrap());
    let n = text.chars().count();
    if RE_CJK_KANA.find_iter(text).count() <= 2
        && n <= 20
        && RE_ALNUM.is_match(text)
        && RE_HALF_SYMBOL.is_match(text)
    {
        return false;
    }
    if (text.contains('\t') || text.contains('\n') || text.contains('\r'))
        && n < 15
        && !RE_JP.is_match(text)
    {
        return false;
    }
    if n > 6
        && !text
            .chars()
            .any(|c| ('\u{3040}'..='\u{9fff}').contains(&c) || ('\u{ac00}'..='\u{d7a3}').contains(&c))
    {
        let mut counts: std::collections::HashMap<char, usize> = std::collections::HashMap::new();
        for c in text.chars() {
            *counts.entry(c).or_insert(0) += 1;
        }
        let max = counts.values().copied().max().unwrap_or(1);
        if max as f32 / n as f32 > 0.55 {
            return false;
        }
    }
    if text.is_ascii() {
        let letters = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if (letters as f32) / (n as f32) < 0.5 {
            return false;
        }
        if n >= 6 && !text_has_three_ascii_letters(text) {
            return false;
        }
    }
    if text.chars().any(|c| {
        let u = c as u32;
        !matches!(u,
            0x09 | 0x0a | 0x0d | 0x20..=0x7e | 0x3000..=0x303f | 0x3040..=0x30ff |
            0x31f0..=0x31ff | 0xff01..=0xff5e | 0xff65..=0xff9f | 0x4e00..=0x9fff |
            0x3400..=0x4dbf | 0x2010..=0x2027 | 0x2030..=0x205e | 0x2190..=0x21ff |
            0x2500..=0x257f | 0x25a0..=0x25ff | 0x2600..=0x26ff | 0xd7 | 0xf7)
    }) {
        return false;
    }
    static RE_ASSET_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(Hidden|Custom|Legacy|Mobile|Effects|Nature|Particles|Skybox|Standard|Autodesk|Utage|UnityEngine|UI|Water|TransparentFX|Ignore Raycast)/").unwrap()
    });
    if RE_ASSET_PREFIX.is_match(text) || text.contains(".dll") || text.starts_with("UnityEngine.") {
        return false;
    }
    static RE_INPUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(mouse|joystick button|left ctrl|right ctrl|left alt|right alt|left shift|right shift|Mouse X|Mouse Y|Mouse ScrollWheel|keyboard)($|\s)").unwrap()
    });
    if RE_INPUT.is_match(text) {
        return false;
    }
    if text.is_ascii() && text.contains('/') {
        return false;
    }
    if text.starts_with('/') || text.contains(":/") || text.contains(":\\") {
        return false;
    }
    static RE_FILE_EXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^[\w\-]+\.(png|jpg|jpeg|gif|bmp|webp|mp3|wav|ogg|mp4|avi|json|txt|js|css|html|xml|csv|tsv|log|ini|cfg)$").unwrap()
    });
    if RE_FILE_EXT.is_match(text) {
        return false;
    }
    let digits: String = text.chars().filter(|c| !matches!(c, '.' | ',' | '-' | ' ')).collect();
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if text.starts_with("http") || text.contains("://") || text.starts_with("www.") {
        return false;
    }
    static RE_EMAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\w\.-]+@[\w\.-]+\.\w+$").unwrap());
    if RE_EMAIL.is_match(text) {
        return false;
    }
    if text.starts_with('<') && text.ends_with('>') && !text[1..text.len() - 1].contains('<') {
        return false;
    }
    static RE_IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_]+$").unwrap());
    if n < 25 && !text.contains(' ') && (text.contains('_') || text.chars().any(|c| c.is_ascii_digit())) && RE_IDENT.is_match(text) {
        return false;
    }
    const CODE_STARTS: &[&str] = &[
        "function ", "var ", "let ", "const ", "if ", "for ", "while ", "return ", "import ",
        "export ", "class ", "def ", "#include", "using ", "public ", "private ", "protected ",
    ];
    if CODE_STARTS.iter().any(|s| text.starts_with(s)) {
        return false;
    }
    static RE_SYMS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[=;{}()\[\]]{3,}").unwrap());
    if RE_SYMS.is_match(text) {
        return false;
    }
    if text.starts_with("Assets/") || text.starts_with("Packages/") {
        return false;
    }
    static RE_ASSETS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_\-\.]+\.assets$").unwrap());
    static RE_RESS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_\-\.]+\.resS$").unwrap());
    static RE_HEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[a-f0-9]{8,}$").unwrap());
    if text.starts_with("Library/")
        || text.starts_with("Resources/unity")
        || text.starts_with("unity default resources")
        || text.starts_with("unity_builtin_extra")
        || matches!(text, "globalgamemanagers.assets" | "globalgamemanagers")
        || text.starts_with("public.app-category.")
        || RE_ASSETS.is_match(text)
        || text.ends_with(".assets.resS")
        || RE_RESS.is_match(text)
        || RE_HEX.is_match(text)
    {
        return false;
    }
    true
}

fn text_has_three_ascii_letters(s: &str) -> bool {
    let mut run = 0;
    for b in s.bytes() {
        if b.is_ascii_alphabetic() {
            run += 1;
            if run >= 3 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

/// 主提取入口。
pub fn extract(game_dir: &Path, opts: &ExtractOptions) -> Result<Extracted, String> {
    if !game_dir.is_dir() {
        return Err(format!("游戏目录不存在: {}", game_dir.display()));
    }
    let engine = match opts.engine {
        ExtractEngine::Auto => match detect_engine(game_dir) {
            Some((_, "unity")) => ExtractEngine::Unity,
            Some((_, "rpgmaker")) => ExtractEngine::RpgMaker,
            _ => return Err("未识别到受支持的引擎（Unity / RPG Maker MV/MZ）".into()),
        },
        other => other,
    };
    let mut out = Extracted {
        engine: engine.id(),
        ..Default::default()
    };
    match engine {
        ExtractEngine::Unity => extract_unity(game_dir, &mut out, opts),
        ExtractEngine::RpgMaker => extract_rpgmaker(game_dir, &mut out, opts),
        ExtractEngine::Auto => unreachable!(),
    }
    out.stat.lines = out.lines.len();
    Ok(out)
}

fn walk_json_texts(value: &Value, out: &mut Extracted, opts: &ExtractOptions) {
    match value {
        Value::String(s) => out.add(s, opts),
        Value::Array(a) => {
            for v in a {
                walk_json_texts(v, out, opts);
            }
        }
        Value::Object(m) => {
            for v in m.values() {
                walk_json_texts(v, out, opts);
            }
        }
        _ => {}
    }
}

fn extract_rpgmaker(game_dir: &Path, out: &mut Extracted, opts: &ExtractOptions) {
    const SHOW_CODES: &[i64] = &[101, 401, 405];
    const CHOICES_CODES: &[i64] = &[102];
    const NAME_CODES: &[i64] = &[320, 324];
    fn walk(node: &Value, out: &mut Extracted, opts: &ExtractOptions) {
        match node {
            Value::Object(obj) => {
                if let (Some(code), Some(params)) = (obj.get("code").and_then(|v| v.as_i64()), obj.get("parameters")) {
                    if let Some(arr) = params.as_array() {
                        if let Some(first) = arr.first() {
                            if SHOW_CODES.contains(&code) || NAME_CODES.contains(&code) {
                                if let Some(s) = first.as_str() {
                                    out.add(s, opts);
                                }
                            } else if CHOICES_CODES.contains(&code) {
                                if let Some(list) = first.as_array() {
                                    for item in list {
                                        if let Some(s) = item.as_str() {
                                            out.add(s, opts);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                for v in obj.values() {
                    walk(v, out, opts);
                }
            }
            Value::Array(a) => {
                for v in a {
                    walk(v, out, opts);
                }
            }
            _ => {}
        }
    }

    let www_data = game_dir.join("www").join("data");
    let data_dir = if www_data.is_dir() { www_data } else { game_dir.to_path_buf() };
    let db_names = [
        "Actors.json", "Classes.json", "Skills.json", "Items.json", "Weapons.json",
        "Armors.json", "Enemies.json", "States.json", "MapInfos.json", "System.json",
        "Tilesets.json", "Animations.json",
    ];
    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir(&data_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x.eq_ignore_ascii_case("json")).unwrap_or(false) {
                files.push(p);
            }
        }
    }
    files.sort();
    for p in files {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let low = name.to_lowercase();
        if low.starts_with("map") && low != "mapinfos.json" {
            if let Ok(raw) = fs::read(&p) {
                let text = match decode_bytes(&raw) {
                    Some((t, _)) => t,
                    None => continue,
                };
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    out.stat.files_scanned += 1;
                    walk(&v, out, opts);
                }
            }
        } else if db_names.iter().any(|d| *d == name) {
            if let Ok(raw) = fs::read(&p) {
                let Ok(v) = serde_json::from_slice::<Value>(&raw) else { continue };
                out.stat.files_scanned += 1;
                // 数据库字段：递归提取所有字符串里的 name/message/description/displayName/nickname/note/label/name 等
                fn db_walk(v: &Value, out: &mut Extracted, opts: &ExtractOptions, in_system: bool) {
                    match v {
                        Value::Object(m) => {
                            for (k, val) in m {
                                let kl = k.to_lowercase();
                                let take = matches!(
                                    kl.as_str(),
                                    "name" | "message" | "description" | "displayname" | "nickname"
                                        | "profile" | "battleback1name" | "battleback2name"
                                        | "terms" | "title1name" | "title2name" | "currencyunit"
                                        | "elements" | "skilltypes" | "weapontypes" | "armortypes"
                                        | "equiptypes" | "misfortunetext" | "victorytext" | "defeattext"
                                        | "spelltext" | "leveluptext" | "gameovertext" | "invitetext"
                                        | "itemtext" | "titletext" | "defaulttext" | "enemytext"
                                        | "actorstext" | "skilltext" | "statustext"
                                        | "basic" | "commands" | "params" | "messages" | "commands2"
                                ) && (kl == "name" || kl == "message" || kl == "description" || kl == "displayname" || kl == "nickname" || kl == "profile" || kl == "currencyunit" || kl == "terms" || in_system);
                                if take {
                                    if let Value::String(s) = val {
                                        out.add(s, opts);
                                    }
                                }
                                db_walk(val, out, opts, in_system || kl == "terms");
                            }
                        }
                        Value::Array(a) => {
                            for x in a {
                                db_walk(x, out, opts, in_system);
                            }
                        }
                        Value::String(s) if in_system => out.add(s, opts),
                        _ => {}
                    }
                }
                let is_system = name == "System.json";
                db_walk(&v, out, opts, is_system);
            }
        }
    }
}

// ==================== Unity 提取 ====================

fn is_skipped_dir_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "_mtool_output" | "_data_backup" | "_font_backup" | "tl" | "translate" | "node_modules" | ".git"
    )
}

fn collect_files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    fn rec(root: &Path, dir: &Path, files: &mut Vec<(PathBuf, String)>, depth: usize) {
        if depth > 12 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name.starts_with('.') || is_skipped_dir_name(&name) {
                    continue;
                }
                rec(root, &p, files, depth + 1);
            } else if p.is_file() {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                files.push((p, rel));
            }
        }
    }
    rec(root, root, &mut files, 0);
    files.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    files
}

fn extract_unity(game_dir: &Path, out: &mut Extracted, opts: &ExtractOptions) {
    let files = collect_files(game_dir);
    // 分离文本类文件与二进制核心文件
    for (path, rel) in files {
        let low = rel.to_lowercase();
        if low.contains("_mtool") || low.contains("_meta.json") || low.ends_with("translation.json") {
            continue;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_output = low.ends_with(".translated.json") || low.contains(".translated.");
        if is_output {
            continue;
        }
        let in_streaming = low.starts_with("streamingassets/") || low.contains("/streamingassets/");
        let in_resources = low.contains("/resources/") || low.starts_with("resources/");
        let in_data_dir = low.contains("_data/");
        let is_resource_candidate = ["txt", "json", "csv", "tsv", "xml", "bytes"].contains(&ext.as_str());

        if is_resource_candidate && (in_streaming || in_resources || in_data_dir || low.contains("/lang/") || low.contains("/locale/") || low.contains("localization") || low.contains("language") || low.contains("dialogue") || low.contains("messages")) {
            if let Ok(raw) = fs::read(&path) {
                if raw.len() > 16 * 1024 * 1024 {
                    continue;
                }
                if let Some((text, _)) = decode_bytes(&raw) {
                    out.stat.files_scanned += 1;
                    if ext == "json" {
                        if let Ok(v) = serde_json::from_str::<Value>(&text) {
                            walk_json_texts(&v, out, opts);
                        }
                    } else if ext == "csv" || ext == "tsv" {
                        let delim = if ext == "tsv" { '\t' } else { ',' };
                        for line in text.lines() {
                            for cell in split_csv_line(line, delim) {
                                if is_valid_text(&cell, opts.min_len) {
                                    out.add(&cell, opts);
                                }
                            }
                        }
                    } else {
                        for line in text.lines() {
                            let line = line.trim();
                            if is_valid_text(line, opts.min_len) {
                                out.add(line, opts);
                            }
                        }
                    }
                }
            }
        }

        let is_unity_asset = ext == "assets"
            || ext == "ress"
            || ext == "resource"
            || ext == "sharedassets"
            || ext == "unity3d"
            || ext == "bundle"
            || ext == "level"
            || low.ends_with("globalgamemanagers")
            || low.ends_with("globalgamemanagers.assets")
            || low.contains("resources.assets");
        if is_unity_asset && !low.ends_with(".resS") && !low.ends_with(".resource") {
            if let Ok(raw) = fs::read(&path) {
                if raw.len() > 200 * 1024 * 1024 {
                    continue;
                }
                if ext == "assets" || ext == "sharedassets" || ext == "unity3d" || ext == "bundle" || ext.ends_with("assets") {
                    out.stat.files_scanned += 1;
                    scan_prefixed(&raw, out, opts);
                }
                if ext == "unity3d" || ext == "bundle" || ext == "ress" {
                    scan_utf16_runs(&raw, out, opts);
                    scan_raw_runs(&raw, out, opts);
                }
                if opts.deep && (ext == "assets" || ext == "sharedassets" || low.ends_with("globalgamemanagers")) {
                    scan_utf16_runs(&raw, out, opts);
                    scan_raw_runs(&raw, out, opts);
                }
            }
        }
        if opts.deep {
            // 深度扫描：所有小体积文本/未知文件可读字符串
            if let Ok(raw) = fs::read(&path) {
                if raw.len() <= 8 * 1024 * 1024 && !is_unity_asset {
                    let probe = &raw[..raw.len().min(8192)];
                    let looks_text = !probe.contains(&0)
                        && probe.iter().all(|b| *b >= 9 || matches!(*b, 0));
                    if looks_text {
                        if let Some((text, _)) = decode_bytes(&raw) {
                            if textish(&text) {
                                let quoted = Regex::new(r#"(?<!\\)["']([^"'\n\r]{2,})["']"#).unwrap();
                                for cap in quoted.captures_iter(&text) {
                                    if let Some(m) = cap.get(1) {
                                        if is_valid_text(m.as_str(), opts.min_len) {
                                            out.add(m.as_str(), opts);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn split_csv_line(line: &str, delim: char) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == delim {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

/// Unity 长度前缀字符串扫描（int32 LE + UTF-8/UTF-16LE/CP932）。
pub fn scan_prefixed(data: &[u8], out: &mut Extracted, opts: &ExtractOptions) {
    let n = data.len();
    let mut i = 0;
    while i + 4 <= n {
        let ln = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        if (1..=8192).contains(&ln) && i + 4 + ln <= n {
            let b = &data[i + 4..i + 4 + ln];
            if let Ok(s) = std::str::from_utf8(b) {
                if s.chars().count() >= opts.min_len && textish(s) {
                    out.add(s, opts);
                    i += 1;
                    continue;
                }
            }
            if ln % 2 == 0 {
                let s = crate::text::decode_utf16(b, true);
                if s.chars().count() >= opts.min_len && textish(&s) {
                    out.add(&s, opts);
                    i += 1;
                    continue;
                }
            }
            let (cow, _, err) = encoding_rs::SHIFT_JIS.decode(b);
            if !err && cow.chars().count() >= opts.min_len && textish(&cow) {
                out.add(&cow, opts);
            }
        }
        i += 1;
    }
}

fn run_text_ok(s: &str) -> bool {
    if s.is_ascii() {
        return true;
    }
    let n = s.chars().count().max(1) as f32;
    let kana = s.chars().filter(|c| ('\u{3040}'..='\u{30ff}').contains(c)).count();
    if kana >= 2 && kana as f32 / n >= 0.12 && n >= 6.0 {
        return true;
    }
    let cjk = s.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count();
    cjk >= 4 && cjk as f32 / n >= 0.5
}

fn scan_raw_runs(data: &[u8], out: &mut Extracted, opts: &ExtractOptions) {
    let min_run = (12).max(opts.min_len * 2);
    let mut start = 0;
    let push = |slice: &[u8], out: &mut Extracted| {
        if slice.len() < min_run {
            return;
        }
        if let Ok(s) = std::str::from_utf8(slice) {
            let t = s.trim();
            if t.chars().count() >= opts.min_len && textish(t) && run_text_ok(t) {
                out.add(t, opts);
            }
            return;
        }
        let (cow, _, err) = encoding_rs::SHIFT_JIS.decode(slice);
        if !err {
            let t = cow.trim();
            if t.chars().count() >= opts.min_len && textish(t) && run_text_ok(t) {
                out.add(t, opts);
            }
        }
    };
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let printable = (0x20..=0x7e).contains(&b) || b >= 0xC0 || matches!(b, 9 | 10 | 13);
        if !printable {
            push(&data[start..i], out);
            start = i + 1;
        }
        i += 1;
    }
    push(&data[start..], out);
}

/// UTF-16LE/BE 文本 run 扫描（带端点锚定与质量排序，移植自 UnityDeepExtractor._scan_utf16_runs）。
pub fn scan_utf16_runs(data: &[u8], out: &mut Extracted, opts: &ExtractOptions) {
    let min_bytes = opts.min_len.max(2) * 2;
    let n = data.len();
    let is_ok = |c: u16| {
        matches!(c, 9 | 10 | 13)
            || (0x20..=0x7e).contains(&c)
            || (0xa0..=0xd7a3).contains(&c)
            || (0xff61..=0xff9f).contains(&c)
    };
    let quality = |s: &str| -> f32 {
        let l = s.chars().count().max(1) as f32;
        let mut kana = 0.0;
        let mut cjk = 0.0;
        let mut asc = 0.0;
        for c in s.chars() {
            if ('\u{3040}'..='\u{30ff}').contains(&c) {
                kana += 1.0;
            } else if ('\u{4e00}'..='\u{9fff}').contains(&c) {
                cjk += 1.0;
            } else if c.is_ascii_alphanumeric() || c == ' ' {
                asc += 1.0;
            }
        }
        (2.0 * kana + 1.5 * asc + 1.2 * cjk) / l
    };
    struct Cand {
        start: usize,
        end: usize,
        q: f32,
        ci: usize,
        s: String,
        anchored: bool,
    }
    let mut cands: Vec<Cand> = Vec::new();
    let combos = [(true, 0usize), (true, 1), (false, 0), (false, 1)];
    for (ci, (le, phase)) in combos.iter().copied().enumerate() {
        let mut i = phase;
        while i + 1 < n {
            let c = if le { u16::from_le_bytes([data[i], data[i + 1]]) } else { u16::from_be_bytes([data[i], data[i + 1]]) };
            if is_ok(c) {
                let mut j = i;
                let mut cur = Vec::new();
                let mut kana_pairs = 0usize;
                let mut ascii_pairs = 0usize;
                let mut total_pairs = 0usize;
                while j + 1 < n {
                    let c2 = if le { u16::from_le_bytes([data[j], data[j + 1]]) } else { u16::from_be_bytes([data[j], data[j + 1]]) };
                    if !is_ok(c2) {
                        break;
                    }
                    cur.extend_from_slice(&data[j..j + 2]);
                    j += 2;
                    total_pairs += 1;
                    if (0x3040..=0x30ff).contains(&c2) {
                        kana_pairs += 1;
                    } else if (0x20..=0x7e).contains(&c2) {
                        ascii_pairs += 1;
                    }
                }
                if cur.len() >= min_bytes {
                    let start_ok = (i >= 2 && data[i - 2] == 0 && data[i - 1] == 0) || i == 0;
                    let end_ok = j + 2 > n || (data[j] == 0 && data[j + 1] == 0);
                    let anchored = start_ok && end_ok;
                    if anchored || kana_pairs >= 2 || ascii_pairs == total_pairs {
                        let s = crate::text::decode_utf16(&cur, le);
                        let s_t = s.trim().to_string();
                        if s_t.chars().count() >= opts.min_len && textish(&s_t) {
                            cands.push(Cand { start: i, end: j, q: quality(&s_t), ci, s: s_t, anchored });
                        }
                    }
                }
                if j > i {
                    i = j;
                } else {
                    i += 2;
                }
            } else {
                i += 2;
            }
        }
    }
    let mut anchored_bytes: BTreeMap<usize, usize> = BTreeMap::new();
    for c in &cands {
        if c.anchored {
            *anchored_bytes.entry(c.ci).or_insert(0) += c.end - c.start;
        }
    }
    let final_cands: Vec<&Cand> = if !anchored_bytes.is_empty() {
        let win = anchored_bytes.iter().max_by_key(|(ci, bytes)| (**bytes, std::cmp::Reverse(**ci))).map(|(ci, _)| *ci).unwrap_or(0);
        cands.iter().filter(|c| c.ci == win && c.anchored).collect()
    } else {
        cands.iter().collect()
    };
    let mut order = final_cands;
    order.sort_by(|a, b| {
        b.q.partial_cmp(&a.q)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
            .then_with(|| a.ci.cmp(&b.ci))
    });
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for c in order {
        if taken.iter().any(|(a, b)| c.start < *b && c.end > *a) {
            continue;
        }
        taken.push((c.start, c.end));
        let ok = if c.anchored {
            run_text_ok(&c.s)
        } else {
            c.s.is_ascii() || {
                let kana = c.s.chars().filter(|ch| ('\u{3040}'..='\u{30ff}').contains(ch)).count();
                kana >= 3 && kana as f32 / c.s.chars().count().max(1) as f32 >= 0.15
            }
        };
        if ok {
            out.add(&c.s, opts);
        }
    }
}

/// 导出格式（对应原插件 format_combo 的 9 种格式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    JsonDictLines,
    JsonDictLinesCopy,
    JsonGalTransl,
    JsonDictParagraphs,
    JsonDictParagraphsCopy,
    TxtLines,
    TxtMessages,
    JsonListMessages,
    JsonListLines,
}

impl ExportFormat {
    pub fn parse(s: &str) -> Option<Self> {
        let v = s.trim().to_ascii_lowercase();
        Some(match v.as_str() {
            "0" | "json_lines" | "json_dict_lines" | "mtool_lines" => Self::JsonDictLines,
            "1" | "json_lines_copy" | "json_dict_lines_copy" => Self::JsonDictLinesCopy,
            "2" | "galtransl" | "json_galtransl" => Self::JsonGalTransl,
            "3" | "json" | "json_dict" | "json_paragraphs" | "mtool" => Self::JsonDictParagraphs,
            "4" | "json_paragraphs_copy" | "json_dict_paragraphs_copy" => Self::JsonDictParagraphsCopy,
            "5" | "txt_lines" => Self::TxtLines,
            "6" | "txt_messages" | "txt" => Self::TxtMessages,
            "7" | "json_list_messages" | "json_list" => Self::JsonListMessages,
            "8" | "json_list_lines" => Self::JsonListLines,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::JsonDictLines => "JSON 原文对照表（MTool 兼容）",
            Self::JsonDictLinesCopy => "JSON 原文对照表（复制用，仅原文）",
            Self::JsonGalTransl => "JSON GalTransl 格式（行级，带索引）",
            Self::JsonDictParagraphs => "JSON 段落对照表（推荐默认）",
            Self::JsonDictParagraphsCopy => "JSON 段落对照表（复制用）",
            Self::TxtLines => "纯文本 逐行原文",
            Self::TxtMessages => "纯文本 仅消息内容",
            Self::JsonListMessages => "JSON 数组 仅消息内容",
            Self::JsonListLines => "JSON 数组 逐行原文",
        }
    }
}

pub fn export_content(extracted: &Extracted, format: ExportFormat, engine: Option<&str>) -> String {
    let lines = &extracted.lines;
    match format {
        ExportFormat::JsonDictLines | ExportFormat::JsonDictLinesCopy => {
            let mut m = Map::new();
            for line in lines {
                m.insert(line.clone(), Value::String(String::new()));
            }
            serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default()
        }
        ExportFormat::JsonGalTransl => {
            let arr: Vec<Value> = lines
                .iter()
                .enumerate()
                .map(|(i, line)| json!({"index": i, "name": "", "message": line}))
                .collect();
            serde_json::to_string_pretty(&Value::Array(arr)).unwrap_or_default()
        }
        ExportFormat::JsonDictParagraphs | ExportFormat::JsonDictParagraphsCopy => {
            let mut m = Map::new();
            for line in lines {
                m.insert(line.clone(), Value::String(String::new()));
            }
            if format == ExportFormat::JsonDictParagraphs {
                if let Some(eng) = engine.or(Some(extracted.engine)) {
                    m.insert("_mtool_meta".into(), json!({"engine": eng}));
                }
            }
            serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default()
        }
        ExportFormat::TxtLines => lines.join("\n"),
        ExportFormat::TxtMessages => lines.join("\n"),
        ExportFormat::JsonListMessages => {
            let arr: Vec<Value> = lines.iter().map(|s| json!({"message": s})).collect();
            serde_json::to_string_pretty(&Value::Array(arr)).unwrap_or_default()
        }
        ExportFormat::JsonListLines => {
            let arr: Vec<Value> = lines.iter().map(|s| Value::String(s.clone())).collect();
            serde_json::to_string_pretty(&Value::Array(arr)).unwrap_or_default()
        }
    }
}

/// 提取并写入输出文件；返回统计与输出路径。
pub fn extract_to_file(game_dir: &Path, output: &Path, opts: &ExtractOptions, format: Option<ExportFormat>) -> Result<(Extracted, PathBuf), String> {
    let extracted = extract(game_dir, opts)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let fmt = format.unwrap_or_else(|| {
        if output.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("txt")).unwrap_or(false) {
            ExportFormat::TxtLines
        } else {
            ExportFormat::JsonDictParagraphs
        }
    });
    let content = export_content(&extracted, fmt, None);
    fs::write(output, content).map_err(|e| format!("写入输出失败 {}: {e}", output.display()))?;
    if fmt != ExportFormat::TxtLines && fmt != ExportFormat::TxtMessages {
        let meta_path = output.with_extension("meta.json");
        let meta = json!({
            "engine": extracted.engine,
            "engine_name": if extracted.engine == "unity" { "Unity" } else { "RPG Maker MV/MZ" },
            "count": extracted.lines.len(),
        });
        let _ = fs::write(meta_path, serde_json::to_string_pretty(&meta).unwrap_or_default());
    }
    Ok((extracted, output.to_path_buf()))
}

/// 合并所有游戏文件与已提取原文的简单校验辅助。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validity_rules() {
        assert!(is_valid_text("こんにちは、冒険者さん！", 2));
        assert!(!is_valid_text("Assets/Scenes/Main.unity", 2));
        assert!(!is_valid_text("foo_bar_2", 2));
        assert!(!is_valid_text("Hidden/Internal-Colored", 2));
    }

    #[test]
    fn exports_formats() {
        let mut e = Extracted { engine: "rpgmaker", ..Default::default() };
        e.lines = vec!["第一句".into(), "第二句".into()];
        e.seen.extend(e.lines.iter().cloned());
        let s = export_content(&e, ExportFormat::JsonGalTransl, None);
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v[0]["message"], "第一句");
        let s = export_content(&e, ExportFormat::TxtLines, None);
        assert_eq!(s, "第一句\n第二句");
    }
}