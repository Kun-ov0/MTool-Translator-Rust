//! 内嵌汉化（移植自 `plugins/embed_rpgmaker_xunity.py`）：
//! - RPG Maker MV/MZ 译文写回 JSON（字段级黑名单、原件备份 `_data_backup`、可恢复）
//! - Unity XUnity AutoTranslator 部署（BepInEx + winhttp/doorstop）、翻译注入与启动

use crate::text::{load_translations, translation_for};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

pub const BACKUP_DIR: &str = "_data_backup";
pub const XUNITY_LANG: &str = "zh";
const XUNITY_ROOT_FILES: &[&str] = &["winhttp.dll", "doorstop_config.ini", ".doorstop_version"];
const XUNITY_EXCLUDE_EXE: &[&str] = &[
    "unitycrashhandler64", "unitycrashhandler", "install", "unins", "setup", "updater",
    "crash", "patch and run", "报错",
];

#[derive(Debug, Clone, Default)]
pub struct TransDict {
    pub map: std::collections::HashMap<String, String>,
    pub total: usize,
    pub done: usize,
}

/// 加载 {原文: 译文} 字典；`split_lines` 时额外按行配对多行条目（完整条目优先）。
pub fn load_trans_dict(path: &Path, split_lines: bool) -> Result<TransDict, String> {
    let raw = load_translations(path)?;
    let mut full = std::collections::HashMap::new();
    let mut line_map = std::collections::HashMap::new();
    let mut total = 0;
    let mut done = 0;
    for (k, _v) in raw.iter() {
        let Some(dst) = translation_for(&raw, k) else { continue };
        total += 1;
        if dst != k {
            done += 1;
            full.insert(k.clone(), dst.to_string());
            if split_lines && k.contains('\n') && dst.contains('\n') {
                let ls: Vec<&str> = k.split('\n').collect();
                let lt: Vec<&str> = dst.split('\n').collect();
                if ls.len() == lt.len() {
                    for (a, b) in ls.iter().zip(lt.iter()) {
                        if !a.is_empty() && !b.is_empty() && a != b {
                            line_map.entry(a.to_string()).or_insert_with(|| b.to_string());
                        }
                    }
                }
            }
        }
    }
    let mut map = line_map;
    map.extend(full);
    Ok(TransDict { map, total, done })
}

#[derive(Debug, Clone)]
pub struct RpgFileMatches {
    pub rel: String,
    pub full: PathBuf,
    pub matches: usize,
    pub already_backed_up: bool,
}

static RE_BLACKLIST_ADDR: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)/events/\d+/name$",
        r"(?i)/Tilesets/\d+/name$",
        r"(?i)/MapInfos/\d+/name$",
        r"(?i)/Animations/\d+/name$",
        r"(?i)/CommonEvents/\d+/name$",
        r"(?i)/filename$",
        r"(?i)/name$",
    ]
    .iter()
    .map(|p| Regex::new(p).unwrap())
    .collect()
});
static RE_BLACKLIST_VAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^MZ Plugin Command").unwrap());

pub fn is_skip_path(path: &str, value: &str) -> bool {
    RE_BLACKLIST_ADDR.iter().any(|r| r.is_match(path)) || RE_BLACKLIST_VAL.is_match(value)
}

/// 递归遍历 JSON（只替换字符串值，不动键名），返回命中/替换次数。
pub fn walk_and_replace(
    obj: &mut Value,
    trans: &std::collections::HashMap<String, String>,
    replace: bool,
    matched: Option<&mut HashSet<String>>,
    key_path: &str,
) -> usize {
    let mut n = 0;
    let mut matched = matched;
    match obj {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                let path = format!("{key_path}/{k}");
                let mut take = None;
                let mut recurse = false;
                if let Some(v) = map.get_mut(&k) {
                    if let Value::String(s) = v {
                        if let Some(dst) = trans.get(s.as_str()) {
                            if !is_skip_path(&path, s) {
                                if let Some(m) = matched.as_deref_mut() {
                                    m.insert(s.clone());
                                }
                                if replace {
                                    take = Some(dst.clone());
                                }
                                n += 1;
                            }
                        }
                    } else {
                        recurse = true;
                    }
                    if let Some(dst) = take {
                        *v = Value::String(dst);
                    }
                }
                if recurse {
                    if let Some(v) = map.get_mut(&k) {
                        n += walk_and_replace(v, trans, replace, matched.as_deref_mut(), &path);
                    }
                }
            }
        }
        Value::Array(arr) => {
            for i in 0..arr.len() {
                let path = format!("{key_path}/{i}");
                let mut take = None;
                let mut recurse = false;
                if let Value::String(s) = &arr[i] {
                    if let Some(dst) = trans.get(s.as_str()) {
                        if !is_skip_path(&path, s) {
                            if let Some(m) = matched.as_deref_mut() {
                                m.insert(s.clone());
                            }
                            if replace {
                                take = Some(dst.clone());
                            }
                            n += 1;
                        }
                    }
                } else {
                    recurse = true;
                }
                if let Some(dst) = take {
                    arr[i] = Value::String(dst);
                }
                if recurse {
                    n += walk_and_replace(&mut arr[i], trans, replace, matched.as_deref_mut(), &path);
                }
            }
        }
        _ => {}
    }
    n
}

fn is_skip_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "_data_backup" | "_font_backup" | "save" | "saves" | "savedata" | "node_modules" | "__pycache__" | "thumbnails"
    ) || name.starts_with('.')
}

pub fn scan_json_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    fn rec(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if is_skip_dir(&name) || name == "_mtool_output" {
                    continue;
                }
                rec(root, &p, out);
            } else if name.to_ascii_lowercase().ends_with(".json") {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push((rel, p));
            }
        }
    }
    rec(root, root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn source_of(root: &Path, rel: &str, full: &Path) -> PathBuf {
    let bak = root.join(BACKUP_DIR).join(rel);
    if bak.exists() { bak } else { full.to_path_buf() }
}

/// 扫描 RPG Maker JSON 文件，返回每个文件的命中替换数。
pub fn scan_rpgmaker(root: &Path, trans: &TransDict) -> Result<Vec<RpgFileMatches>, String> {
    if !root.is_dir() {
        return Err(format!("游戏目录不存在: {}", root.display()));
    }
    let mut out = Vec::new();
    for (rel, full) in scan_json_files(root) {
        let src = source_of(root, &rel, &full);
        let raw = match fs::read(&src) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
        let Ok(mut data) = serde_json::from_slice::<Value>(raw) else { continue };
        let mut matched = HashSet::new();
        let n = walk_and_replace(&mut data, &trans.map, false, Some(&mut matched), "");
        if n > 0 {
            out.push(RpgFileMatches {
                rel: rel.clone(),
                full: full.clone(),
                matches: n,
                already_backed_up: root.join(BACKUP_DIR).join(&rel).exists(),
            });
        }
    }
    Ok(out)
}

/// 把译文写回单个 RPG Maker JSON：从原始来源读取 → 替换 → 首次备份原件 → 写回。
pub fn embed_rpgmaker_file(root: &Path, rel: &str, full: &Path, trans: &TransDict) -> Result<usize, String> {
    let src = source_of(root, rel, full);
    let raw = fs::read(&src).map_err(|e| format!("读取失败 {}: {e}", src.display()))?;
    let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
    let mut data: Value = serde_json::from_slice(raw).map_err(|e| format!("解析 JSON 失败 {}: {e}", src.display()))?;
    let n = walk_and_replace(&mut data, &trans.map, true, None, "");
    if n == 0 {
        return Ok(0);
    }
    let bak = root.join(BACKUP_DIR).join(rel);
    if !bak.exists() {
        if let Some(parent) = bak.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建备份目录失败: {e}"))?;
        }
        if full.exists() {
            fs::copy(full, &bak).map_err(|e| format!("备份原文件失败: {e}"))?;
        }
    }
    let text = serde_json::to_string(&data).map_err(|e| format!("序列化失败: {e}"))?;
    fs::write(full, text).map_err(|e| format!("写入失败 {}: {e}", full.display()))?;
    Ok(n)
}

/// 批量嵌入所有匹配的 RPG Maker 文件，返回 (文件数, 替换次数)。
pub fn embed_rpgmaker_all(root: &Path, trans: &TransDict, matches: &[RpgFileMatches]) -> Result<(usize, usize), String> {
    let mut files = 0;
    let mut total = 0;
    for m in matches {
        let n = embed_rpgmaker_file(root, &m.rel, &m.full, trans)?;
        if n > 0 {
            files += 1;
            total += n;
        }
    }
    Ok((files, total))
}

/// 恢复 RPG Maker 原始文件（从 `_data_backup` 复制回原位置），返回恢复文件数。
pub fn restore_rpgmaker(root: &Path) -> Result<usize, String> {
    let br = root.join(BACKUP_DIR);
    if !br.is_dir() {
        return Ok(0);
    }
    let mut n = 0;
    fn rec(br: &Path, dir: &Path, root: &Path, n: &mut usize) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                rec(br, &p, root, n);
            } else if let Ok(rel) = p.strip_prefix(br) {
                let dst = root.join(rel);
                if let Some(parent) = dst.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::copy(&p, &dst).is_ok() {
                    *n += 1;
                }
            }
        }
    }
    rec(&br, &br, root, &mut n);
    Ok(n)
}

// ==================== 引擎检测 ====================

/// 与 Python 插件一致的检测：package.json/www → RPG Maker；*_Data/*.assets → Unity。
pub fn detect_engine(root: &Path) -> (&'static str, &'static str) {
    if !root.is_dir() {
        return ("", "未知");
    }
    if root.join("package.json").is_file() || root.join("www").is_dir() {
        return ("rpgmaker", "RPG Maker MV/MZ (JSON明文数据, 可内嵌)");
    }
    let mut unity = false;
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if e.path().is_dir() && name.ends_with("_data") {
                unity = true;
                break;
            }
        }
    }
    if !unity {
        // 最多找 2 层内的 .assets
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > 2 {
                continue;
            }
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push((p, depth + 1));
                } else if p.extension().map(|s| s.eq_ignore_ascii_case("assets")).unwrap_or(false) {
                    unity = true;
                    break;
                }
            }
            if unity {
                break;
            }
        }
    }
    if unity {
        return ("unity", "Unity (XUnity AutoTranslator 注入: 部署框架+注入翻译+启动)");
    }
    ("", "通用引擎(仅文本存于JSON的引擎可内嵌)")
}

// ==================== Unity / XUnity ====================

pub fn find_game_exe(game_dir: &Path) -> Option<PathBuf> {
    if !game_dir.is_dir() {
        return None;
    }
    let mut exes: Vec<PathBuf> = fs::read_dir(game_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().map(|s| s.eq_ignore_ascii_case("exe")).unwrap_or(false))
        .collect();
    exes.sort();
    for exe in exes {
        let base = exe
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if XUNITY_EXCLUDE_EXE.iter().any(|x| base.contains(x)) {
            continue;
        }
        return Some(exe);
    }
    None
}

pub fn has_non_ascii(s: &str) -> bool {
    !s.is_ascii()
}

/// 若游戏路径含非 ASCII 字符，在英文路径下创建目录 junction 兼容入口并返回它。
pub fn ensure_ascii_game_dir(game_dir: &Path, log: &mut dyn FnMut(&str)) -> PathBuf {
    if !game_dir.is_dir() {
        return game_dir.to_path_buf();
    }
    let dir_str = game_dir.to_string_lossy().to_string();
    if !has_non_ascii(&dir_str) {
        return game_dir.to_path_buf();
    }
    #[cfg(not(windows))]
    {
        log("[警告] 非 Windows 环境跳过英文 junction 创建");
        return game_dir.to_path_buf();
    }
    #[cfg(windows)]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(prefix) = game_dir.components().next() {
            let drive = prefix.as_os_str().to_string_lossy().to_string();
            if drive.len() == 2 && drive.ends_with(':') {
                candidates.push(PathBuf::from(format!("{drive}\\XUnityJunctions")));
            }
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.is_empty() && !has_non_ascii(&local) {
                candidates.push(PathBuf::from(local).join("XUnityJunctions"));
            }
        }
        let mut root = None;
        for c in candidates {
            if fs::create_dir_all(&c).is_ok() {
                root = Some(c);
                break;
            }
        }
        let Some(root) = root else {
            log("[警告] 无法创建英文联接目录，将按原路径继续（中日文路径会导致 XUnity 钩子全部失效）");
            return game_dir.to_path_buf();
        };
        use md5::{Digest, Md5};
        let hash = format!("{:x}", Md5::digest(dir_str.as_bytes()));
        let base_link = root.join(format!("game_{}", &hash[..10]));
        if base_link.is_dir() {
            return base_link;
        }
        let link = if !base_link.exists() {
            base_link.clone()
        } else {
            let mut found = None;
            for i in 2..100 {
                let cand = root.join(format!("game_{}_{}", &hash[..10], i));
                if !cand.exists() {
                    found = Some(cand);
                    break;
                }
            }
            let Some(l) = found else {
                log("[警告] 联接入口已占用且无法复用");
                return game_dir.to_path_buf();
            };
            l
        };
        let mut cmd = Command::new("cmd");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let status = cmd.arg("/c").arg("mklink").arg("/J").arg(&link).arg(game_dir).status();
        if status.map(|s| s.success()).unwrap_or(false) && link.is_dir() {
            log(&format!("[兼容] 检测到中文/日文路径，已自动创建兼容入口: {}", link.display()));
            log("       后续部署/注入/启动将使用该入口（原目录文件不动）。");
            link
        } else {
            log("[警告] 创建兼容入口失败，将按原路径继续（中日文路径会导致 XUnity 钩子全部失效）");
            game_dir.to_path_buf()
        }
    }
}

pub fn check_installed(game_dir: &Path) -> (bool, &'static str) {
    if !game_dir.is_dir() {
        return (false, "目录无效");
    }
    let has_bep = game_dir.join("BepInEx").join("core").is_dir();
    let has_at = game_dir.join("BepInEx").join("plugins").join("XUnity.AutoTranslator").is_dir();
    let has_wh = game_dir.join("winhttp.dll").exists();
    if has_bep && has_at && has_wh {
        (true, "已安装 XUnity 框架")
    } else {
        (false, "未安装框架(BepInEx/winhttp 缺失)")
    }
}

/// 查找 xunity_template 目录：参数优先，其次 exe 目录、环境变量、当前目录 plugins 等。
pub fn find_xunity_template(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if p.is_dir() {
            return Some(p.to_path_buf());
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(env) = std::env::var("MTOOL_XUNITY_TEMPLATE") {
        if !env.trim().is_empty() {
            candidates.push(PathBuf::from(env));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("xunity_template"));
            candidates.push(dir.join("plugins").join("embed_rpgmaker_xunity").join("xunity_template"));
            candidates.push(dir.join("plugins").join("xunity_template"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("xunity_template"));
                candidates.push(parent.join("plugins").join("xunity_template"));
                candidates.push(parent.join("plugins").join("game_embedder").join("xunity_template"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("xunity_template"));
        candidates.push(cwd.join("plugins").join("xunity_template"));
        candidates.push(cwd.join("plugins").join("embed_rpgmaker_xunity").join("xunity_template"));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("plugins")
            .join("xunity_template"),
    );
    candidates.into_iter().find(|p| p.is_dir())
}

fn copy_dir_filtered(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "LogOutput.log" || name == "cache" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            copy_dir_filtered(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 部署 BepInEx + XUnity AutoTranslator 到游戏目录。
pub fn deploy_framework(game_dir: &Path, template_dir: &Path, log: &mut dyn FnMut(&str)) -> bool {
    if !template_dir.is_dir() {
        log(&format!("[错误] 找不到模板目录: {}", template_dir.display()));
        log("      请确认 xunity_template 文件夹与插件在同一目录");
        return false;
    }
    if find_game_exe(game_dir).is_none() {
        log("[错误] 游戏目录下没找到主 .exe，请确认选择的是游戏根目录");
        return false;
    }
    log("开始部署 XUnity 框架...");
    let src_be = template_dir.join("BepInEx");
    let dst_be = game_dir.join("BepInEx");
    if src_be.is_dir() {
        if let Err(e) = copy_dir_filtered(&src_be, &dst_be) {
            log(&format!("[错误] 复制 BepInEx 失败: {e}"));
            return false;
        }
        log(&format!("  BepInEx 框架 -> {}", dst_be.display()));
    }
    for rf in XUNITY_ROOT_FILES {
        let s = template_dir.join(rf);
        let d = game_dir.join(rf);
        if s.exists() {
            if let Err(e) = fs::copy(&s, &d) {
                log(&format!("[错误] 复制 {rf} 失败: {e}"));
                return false;
            }
            log(&format!("  {rf}"));
        }
    }
    log("部署完成！启动游戏即加载 XUnity AutoTranslator。");
    true
}

/// 把 MTool 翻译 JSON 转成 XUnity `_ManualTranslations.txt` 并注入。
pub fn inject_translation(game_dir: &Path, json_path: &Path, log: &mut dyn FnMut(&str)) -> bool {
    if !json_path.exists() {
        log("[错误] 请选择 MTool 翻译后的 JSON 文件");
        return false;
    }
    if !game_dir.is_dir() {
        log("[错误] 请先选择游戏目录");
        return false;
    }
    let raw = match load_translations(json_path) {
        Ok(m) => m,
        Err(e) => {
            log(&format!("[错误] {e}"));
            return false;
        }
    };
    let mut lines = Vec::new();
    let (mut empty, mut same, mut long, mut meta) = (0usize, 0usize, 0usize, 0usize);
    for (src, _) in raw.iter() {
        if src.starts_with("_mtool_") {
            meta += 1;
            continue;
        }
        let Some(dst) = translation_for(&raw, src) else {
            empty += 1;
            continue;
        };
        let src = src.replace('\r', "").replace('\n', "\\n").trim().to_string();
        let dst = dst.replace('\r', "").replace('\n', "\\n").trim().to_string();
        if src.is_empty() || dst.is_empty() {
            empty += 1;
            continue;
        }
        if src == dst {
            same += 1;
            continue;
        }
        if src.chars().count() > 950 || dst.chars().count() > 950 {
            long += 1;
            continue;
        }
        lines.push(format!("{src}={dst}"));
    }
    let text_dir = game_dir.join("BepInEx").join("Translation").join(XUNITY_LANG).join("Text");
    if let Err(e) = fs::create_dir_all(&text_dir) {
        log(&format!("[错误] 创建翻译目录失败: {e}"));
        return false;
    }
    let out_path = text_dir.join("_ManualTranslations.txt");
    let content = lines.join("\n");
    if let Err(e) = crate::text::write_utf8_bom(&out_path, &content) {
        log(&format!("[错误] 写入翻译文件失败: {e}"));
        return false;
    }
    log(&format!("注入完成！共 {} 条 ->", lines.len()));
    log(&format!("  {}", out_path.display()));
    if empty + same + long + meta > 0 {
        log(&format!(
            "（跳过: 空 {empty} | 原文译文相同 {same} | 超长 {long} | 元数据 {meta}）"
        ));
    }
    true
}

/// 启动游戏主程序（返回启动的 exe 名称）。
pub fn launch_game(game_dir: &Path, log: &mut dyn FnMut(&str)) -> bool {
    let Some(exe) = find_game_exe(game_dir) else {
        log("[错误] 找不到游戏主程序");
        return false;
    };
    match Command::new(&exe).current_dir(game_dir).spawn() {
        Ok(_) => {
            log(&format!("已启动: {}", exe.file_name().and_then(|s| s.to_str()).unwrap_or("game.exe")));
            true
        }
        Err(e) => {
            log(&format!("[错误] 启动失败: {e}"));
            false
        }
    }
}

/// 一键：部署框架 + 注入翻译 + 启动游戏。
pub fn deploy_inject_launch(
    game_dir: &Path,
    trans_json: Option<&Path>,
    template_dir: &Path,
    launch: bool,
    log: &mut dyn FnMut(&str),
) -> bool {
    let real_dir = ensure_ascii_game_dir(game_dir, log);
    if !deploy_framework(&real_dir, template_dir, log) {
        return false;
    }
    if let Some(tp) = trans_json {
        if !inject_translation(&real_dir, tp, log) {
            return false;
        }
    } else {
        log("[提示] 未提供翻译 JSON，仅部署框架。");
    }
    if launch {
        launch_game(&real_dir, log);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(tag: &str) -> PathBuf {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("mtool-embed-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn rpgmaker_embed_skips_editor_names_and_restores() {
        let root = tmp("rpg");
        let data = root.join("www").join("data");
        fs::create_dir_all(&data).unwrap();
        let file = data.join("Map001.json");
        let original = json!({
            "events": [{"id": 1, "name": "EV001", "pages": [{"list": [
                {"code": 101, "parameters": ["勇者", 0, 0, 2]},
                {"code": 401, "parameters": ["こんにちは"]}
            ]}]}]
        });
        fs::write(&file, serde_json::to_string(&original).unwrap()).unwrap();
        let tp = root.join("trans.json");
        let mut m = serde_json::Map::new();
        m.insert("こんにちは".into(), Value::String("你好".into()));
        m.insert("EV001".into(), Value::String("事件一".into()));
        fs::write(&tp, serde_json::to_string(&Value::Object(m)).unwrap()).unwrap();
        let td = load_trans_dict(&tp, true).unwrap();
        assert_eq!(td.done, 2);
        let matches = scan_rpgmaker(&root, &td).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].matches, 1);
        let (files, total) = embed_rpgmaker_all(&root, &td, &matches).unwrap();
        assert_eq!((files, total), (1, 1));
        let after: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(after["events"][0]["name"], "EV001");
        assert_eq!(after["events"][0]["pages"][0]["list"][1]["parameters"][0], "你好");
        assert!(root.join(BACKUP_DIR).join("www/data/Map001.json").exists());
        let restored = restore_rpgmaker(&root).unwrap();
        assert_eq!(restored, 1);
        let restored_v: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(restored_v["events"][0]["pages"][0]["list"][1]["parameters"][0], "こんにちは");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn xunity_inject_writes_bom_file() {
        let root = tmp("xunity");
        fs::create_dir_all(&root).unwrap();
        let json = root.join("trans.json");
        fs::write(&json, r#"{"こんにちは":"你好","_mtool_meta":{"engine":"unity"},"same":"same"}"#).unwrap();
        let mut logs = Vec::new();
        assert!(inject_translation(&root, &json, &mut |s| logs.push(s.to_string())));
        let out = root.join("BepInEx/Translation/zh/Text/_ManualTranslations.txt");
        let raw = fs::read(&out).unwrap();
        assert!(raw.starts_with(&[0xef, 0xbb, 0xbf]));
        let text = String::from_utf8_lossy(&raw[3..]).to_string();
        assert!(text.contains("こんにちは=你好"));
        assert!(!text.contains("_mtool_meta"));
        let _ = fs::remove_dir_all(&root);
    }
}