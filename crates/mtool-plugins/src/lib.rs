//! 原生 Rust 插件库：原 Python 插件（示例引擎 / 游戏提取 / 内嵌汉化 / 万能本地化）的 Rust 重构。
//!
//! - [`extract`]：Unity / RPG Maker MV-MZ 游戏文本提取与多格式导出（对应 `extract_unity_rpgmaker.py`）
//! - [`embed`]：RPG Maker 译文写回、备份/恢复、XUnity AutoTranslator 部署与注入（对应 `embed_rpgmaker_xunity.py`）
//! - [`localize`]：万能本地化引擎（RPG Maker / Unity / XP3 / JSON / CSV / TXT 提取与回填，对应 `MTool_GameLocalization.py`）
//! - [`xp3`]：KiriKiri XP3 封包解包/打包（对应 `xp3_adapter.py`）
//! - [`text`]：文本质量过滤、编码识别与译文表加载

pub mod embed;
pub mod extract;
pub mod localize;
pub mod text;
pub mod xp3;

/// 由 `mtool-plugin-extract` 等命令行插件共用的极简参数解析器。
pub mod cli {
    use std::collections::HashMap;

    #[derive(Debug, Clone, Default)]
    pub struct Args {
        pub flags: HashMap<String, String>,
        pub switches: Vec<String>,
        pub positional: Vec<String>,
    }

    impl Args {
        pub fn parse<I: IntoIterator<Item = String>>(iter: I) -> Self {
            let mut out = Args::default();
            let mut it = iter.into_iter().skip(1).peekable();
            while let Some(arg) = it.next() {
                if let Some(rest) = arg.strip_prefix("--") {
                    if let Some((k, v)) = rest.split_once('=') {
                        out.flags.insert(k.to_string(), v.to_string());
                    } else if let Some(next) = it.peek() {
                        if !next.starts_with("--") {
                            out.flags.insert(rest.to_string(), it.next().unwrap());
                        } else {
                            out.switches.push(rest.to_string());
                        }
                    } else {
                        out.switches.push(rest.to_string());
                    }
                } else {
                    out.positional.push(arg);
                }
            }
            out
        }

        pub fn get(&self, key: &str) -> Option<&str> {
            self.flags.get(key).map(|s| s.as_str())
        }

        pub fn has(&self, key: &str) -> bool {
            self.switches.iter().any(|s| s == key) || self.flags.contains_key(key)
        }

        pub fn flag_or(&self, key: &str, default: &str) -> String {
            self.get(key).unwrap_or(default).to_string()
        }
    }
}