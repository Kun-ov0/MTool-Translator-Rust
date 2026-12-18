//! 插件系统：扫描 `plugins/` 目录，加载统一命令插件（`plugin.json` 清单）。
//!
//! Rust 版不再内嵌 Python 解释器，因此采用语言无关的「外部命令协议」：
//! - 插件清单 `plugins/<目录>/plugin.json`（或 `plugins/<name>.plugin.json`）：
//!   ```json
//!   {
//!     "id": "my_engine",
//!     "name": "我的翻译引擎",
//!     "version": "1.0.0",
//!     "description": "可选说明",
//!     "kind": "engine",              // engine=翻译引擎（出现在引擎下拉框）；tool=功能工具
//!     "command": "python",
//!     "args": ["my_engine.py"],
//!     "timeout_secs": 60
//!   }
//!   ```
//! - engine 插件协议：启动进程后向 stdin 写入一行 JSON
//!   `{"action":"translate","text":"...","source_lang":"ja","target_lang":"zh-CN"}`，
//!   进程向 stdout 输出 JSON `{"translation":"..."}`（或 `{"error":"..."}`）。
//! - tool 插件协议：执行 `command args... --input <输入文件> --output <输出文件>`，输出文本显示在日志中。
//!
//! 原有 Python 插件已全部用 Rust 重写为原生可执行文件，随 `plugins/<目录>/` 分发；
//! 扫描器仍兼容识别用户自行放入的旧版 `.py` 插件并提示迁移。

use crate::engine::{EngineConfig, SingleRequest, Translator};
use crate::error::{EngineError, EngineResult};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Engine,
    Tool,
}

fn default_timeout() -> u64 {
    60
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub kind: PluginKind,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: PluginKind,
    /// 旧版 Python 插件：仅识别展示，不能由 Rust 版进程内加载。
    pub legacy_python: bool,
    pub manifest: Option<PluginManifest>,
    pub path: PathBuf,
}

/// 解析插件目录：环境变量 `MTOOL_PLUGIN_DIR` 优先，其次 exe 同级/上级与当前目录下的 `plugins`。
pub fn plugin_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("MTOOL_PLUGIN_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("plugins"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("plugins"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("plugins"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins"));
    for c in &candidates {
        if c.is_dir() {
            return c.clone();
        }
    }
    candidates.into_iter().next().unwrap_or_else(|| PathBuf::from("plugins"))
}

fn read_manifest(path: &Path) -> Option<PluginManifest> {
    let text = std::fs::read_to_string(path).ok()?;
    let m: PluginManifest = serde_json::from_str(&text).ok()?;
    if m.id.trim().is_empty() || m.command.trim().is_empty() {
        return None;
    }
    Some(m)
}

fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn looks_like_legacy_python_plugin(text: &str) -> bool {
    text.contains("def init_plugin")
        || text.contains("plugin_is_engine")
        || (text.contains("class ") && text.contains("name =") && text.contains("translate"))
}

/// 扫描插件目录，返回所有原生清单插件与旧版 Python 插件。
pub fn discover_plugins(dir: &Path) -> Vec<PluginInfo> {
    let mut out: Vec<PluginInfo> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut names: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    names.sort();

    // 根目录：*.plugin.json / plugin.json / 旧版 *.py
    for path in &names {
        if path.is_file() {
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if fname.ends_with(".json") && (fname.ends_with(".plugin.json") || fname == "plugin.json") {
                if let Some(m) = read_manifest(path) {
                    out.push(info_from_manifest(m, path.clone()));
                }
            } else if fname.ends_with(".py") && !fname.starts_with('_') {
                let text = read_text(path);
                if looks_like_legacy_python_plugin(&text) {
                    let name = fname.trim_end_matches(".py").to_string();
                    out.push(PluginInfo {
                        id: format!("legacy_py_{name}"),
                        name: format!("[Python旧版] {name}"),
                        description: "旧版 Python 插件：Rust 版不内置 Python 解释器，请使用原 Python 版或外部 Python 运行；可改写为 plugin.json 命令插件。".into(),
                        kind: PluginKind::Tool,
                        legacy_python: true,
                        manifest: None,
                        path: path.clone(),
                    });
                }
            }
        }
    }

    // 子目录：plugin.json，或旧版入口 .py
    for path in &names {
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("plugin.json");
        if manifest_path.is_file() {
            if let Some(m) = read_manifest(&manifest_path) {
                out.push(info_from_manifest(m, manifest_path));
            }
            continue;
        }
        let Ok(sub) = std::fs::read_dir(path) else { continue };
        let mut files: Vec<PathBuf> = sub.filter_map(|e| e.ok().map(|e| e.path())).collect();
        files.sort();
        let preferred = files.iter().find_map(|f| {
            if f.extension().and_then(|e| e.to_str()) == Some("py")
                && !f.file_name().and_then(|n| n.to_str()).unwrap_or("").starts_with('_')
            {
                let text = read_text(f);
                if text.contains("def init_plugin") {
                    return Some((f.clone(), text));
                }
            }
            None
        });
        let dirname = path.file_name().and_then(|n| n.to_str()).unwrap_or("plugin");
        if let Some((f, _)) = preferred {
            let fname = f.file_name().and_then(|n| n.to_str()).unwrap_or("plugin.py");
            out.push(PluginInfo {
                id: format!("legacy_py_{dirname}"),
                name: format!("[Python旧版] {dirname}/{fname}"),
                description: "旧版 Python 功能插件：Rust 版不内置 Python 解释器，请使用原 Python 版或外部 Python 运行。".into(),
                kind: PluginKind::Tool,
                legacy_python: true,
                manifest: None,
                path: f,
            });
        }
    }
    out
}

fn info_from_manifest(m: PluginManifest, path: PathBuf) -> PluginInfo {
    PluginInfo {
        id: m.id.clone(),
        name: m.name.clone(),
        description: if m.description.is_empty() {
            format!("命令插件（{}）", m.command)
        } else {
            m.description.clone()
        },
        kind: m.kind,
        legacy_python: false,
        manifest: Some(m),
        path,
    }
}

/// 查找指定 id 的插件清单。
pub fn find_manifest(id: &str) -> Option<PluginManifest> {
    discover_plugins(&plugin_dir())
        .into_iter()
        .filter_map(|p| p.manifest)
        .find(|m| m.id == id)
}

/// 执行功能插件（`tool` 类型），返回进程输出摘要。
/// 解析插件可执行文件：优先清单同目录 / 主程序同级，其次回退到原始命令名。
pub fn resolve_command(command: &str) -> PathBuf {
    let raw = PathBuf::from(command);
    if raw.is_absolute() || command.contains('/') || command.contains('\\') {
        return raw;
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    let pdir = plugin_dir();
    candidates.push(pdir.join(command));
    if let Ok(rd) = std::fs::read_dir(&pdir) {
        let mut subs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        subs.sort();
        for sub in subs {
            candidates.push(sub.join(command));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(command));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("plugins").join(command));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(command));
    }
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    raw
}

pub fn run_tool_plugin(manifest: &PluginManifest, input: Option<&str>, output: Option<&str>) -> Result<String, String> {
    let dir = plugin_dir();
    let mut cmd = Command::new(resolve_command(&manifest.command));
    cmd.args(&manifest.args);
    if let Some(i) = input {
        cmd.arg("--input").arg(i);
    }
    if let Some(o) = output {
        cmd.arg("--output").arg(o);
    }
    cmd.current_dir(&dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("启动插件失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(format!("插件退出码 {:?}：{}{}", out.status.code(), stdout, if stderr.is_empty() { String::new() } else { format!("\n{stderr}") }));
    }
    if stdout.is_empty() && !stderr.is_empty() {
        Ok(stderr)
    } else if !stderr.is_empty() {
        Ok(format!("{stdout}\n{stderr}"))
    } else {
        Ok(stdout)
    }
}

/// 外部命令插件翻译器。
pub struct CommandTranslator {
    manifest: PluginManifest,
}

impl CommandTranslator {
    pub fn new(manifest: PluginManifest) -> Self {
        Self { manifest }
    }
}

fn run_command_translate(m: &PluginManifest, text: &str, source: &str, target: &str) -> EngineResult<String> {
    use std::io::Write;
    let dir = plugin_dir();
    let mut cmd = Command::new(resolve_command(&m.command));
    cmd.args(&m.args);
    cmd.current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| EngineError::config(format!("启动插件引擎 {} 失败: {e}", m.name)))?;
    let payload = serde_json::json!({
        "action": "translate",
        "text": text,
        "source_lang": source,
        "target_lang": target,
    });
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
        let _ = stdin.write_all(b"\n");
    }
    let out = child
        .wait_with_output()
        .map_err(|e| EngineError::api(format!("插件引擎 {} 执行失败: {e}", m.name)))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(EngineError::api(format!(
            "插件引擎 {} 退出码 {:?}: {} {}",
            m.name,
            out.status.code(),
            stdout.chars().take(120).collect::<String>(),
            stderr.chars().take(120).collect::<String>()
        )));
    }
    let parsed: serde_json::Value = serde_json::from_str(&stdout).map_err(|_| {
        EngineError::api(format!(
            "插件引擎 {} 输出不是有效 JSON: {}",
            m.name,
            stdout.chars().take(160).collect::<String>()
        ))
    })?;
    if let Some(err) = parsed.get("error").and_then(|e| e.as_str()) {
        return Err(EngineError::api(format!("插件错误: {err}")));
    }
    parsed
        .get("translation")
        .and_then(|t| t.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| EngineError::api(format!("插件引擎 {} 未返回 translation 字段", m.name)))
}

impl Translator for CommandTranslator {
    fn name(&self) -> &'static str {
        "命令插件引擎"
    }

    fn supports_batch(&self) -> bool {
        false
    }

    fn translate<'a>(&'a self, req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        let m = self.manifest.clone();
        let text = req.text.to_string();
        let source = req.source.to_string();
        let target = req.target.to_string();
        Box::pin(async move {
            let res = tokio::task::spawn_blocking(move || run_command_translate(&m, &text, &source, &target))
                .await
                .map_err(|e| EngineError::api(format!("插件任务执行异常: {e}")))?;
            res
        })
    }

    fn complete<'a>(&'a self, _messages: Vec<serde_json::Value>) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async {
            Err(EngineError::config("命令插件引擎不支持对话补全"))
        })
    }
}

struct MissingPluginTranslator {
    message: String,
}

impl Translator for MissingPluginTranslator {
    fn name(&self) -> &'static str {
        "缺失插件"
    }
    fn translate<'a>(&'a self, _req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        let msg = self.message.clone();
        Box::pin(async move { Err(EngineError::config(msg)) })
    }
}

pub fn create_plugin_translator(cfg: &EngineConfig) -> std::sync::Arc<dyn Translator> {
    if cfg.plugin_id.trim().is_empty() {
        return std::sync::Arc::new(MissingPluginTranslator {
            message: "未选择自定义插件引擎（EngineConfig.plugin_id 为空）".into(),
        });
    }
    match find_manifest(cfg.plugin_id.trim()) {
        Some(m) => std::sync::Arc::new(CommandTranslator::new(m)),
        None => std::sync::Arc::new(MissingPluginTranslator {
            message: format!("未在 {} 找到插件清单 id={}", plugin_dir().display(), cfg.plugin_id),
        }),
    }
}

/// 生成新插件清单模板内容。
pub fn manifest_template(id: &str, name: &str, kind: PluginKind) -> String {
    let kind_str = match kind {
        PluginKind::Engine => "engine",
        PluginKind::Tool => "tool",
    };
    format!(
        "{{\n  \"id\": \"{}\",\n  \"name\": \"{}\",\n  \"version\": \"1.0.0\",\n  \"description\": \"自定义插件\",\n  \"kind\": \"{}\",\n  \"command\": \"mtool-plugin-example.exe\",\n  \"args\": [],\n  \"timeout_secs\": 60\n}}\n",
        id, name, kind_str
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_plugin_dir(tag: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp").join(format!(
            "mtool-plugin-test-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discovers_manifests_and_legacy_python() {
        let dir = temp_plugin_dir("discover");
        std::fs::create_dir_all(dir.join("my_engine")).unwrap();
        std::fs::write(
            dir.join("my_engine").join("plugin.json"),
            r#"{"id":"my_engine","name":"我的引擎","kind":"engine","command":"python","args":["run.py"]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("legacy_tool.py"), "def init_plugin(app):\n    pass\n").unwrap();
        std::fs::write(dir.join("note.txt"), "ignore").unwrap();
        let plugins = discover_plugins(&dir);
        assert_eq!(plugins.len(), 2, "{plugins:?}");
        assert!(plugins.iter().any(|p| p.id == "my_engine" && p.kind == PluginKind::Engine && !p.legacy_python));
        assert!(plugins.iter().any(|p| p.legacy_python && p.name.contains("legacy_tool")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_manifest_returns_error_translator() {
        let mut cfg = EngineConfig::new(crate::engine::EngineKind::Plugin);
        cfg.plugin_id = "definitely_not_exists".into();
        let tr = create_plugin_translator(&cfg);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let res = rt.block_on(tr.translate(SingleRequest {
            text: "hi",
            source: "en",
            target: "zh-CN",
            context: &[],
            glossary: None,
        }));
        assert!(res.is_err());
    }
}