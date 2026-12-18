//! 原生 Rust 万能本地化插件（替代 `MTool_GameLocalization.py` + `xp3_adapter.py`）。
//! 用法：mtool-plugin-localizer --action engines|detect|extract|inject --input <游戏目录> [--output <文件/输出目录>]
//!       [--engine auto|Unity|RPGMV|JSON|CSV|TXT|Krkr_Reg] [--translation <翻译.json>] [--min-len 2]
//!       [--no-filter] [--mode 标准] [--deep] [--no-xp3] [--no-split-lines]

use mtool_plugins::cli::Args;
use mtool_plugins::localize::{self, LocalizeOptions};
use std::path::PathBuf;

fn main() {
    let args = Args::parse(std::env::args());
    if args.has("help") || args.has("h") {
        println!("用法: mtool-plugin-localizer --action engines|detect|extract|inject --input <游戏目录> [--output <输出>] [--engine auto|Unity|RPGMV|JSON|CSV|TXT|Krkr_Reg] [--translation <翻译.json>] [--min-len 2] [--no-filter] [--mode 标准] [--deep] [--no-xp3] [--no-split-lines]");
        return;
    }
    let action = args.get("action").unwrap_or("extract").to_lowercase();
    if action == "engines" {
        for e in localize::list_engines() {
            println!("{:<10} {:<20} {}", e.id, e.label, e.description);
        }
        return;
    }
    let Some(input) = args.get("input") else {
        eprintln!("错误：缺少 --input <游戏目录>");
        std::process::exit(2);
    };
    let root = PathBuf::from(input);
    if action == "detect" {
        let cands = localize::autodetect(&root);
        if cands.is_empty() {
            println!("未识别到引擎，将回退为 TXT");
        } else {
            for c in cands.iter().take(6) {
                println!("{:<10} 分数 {:<6.1} {}", c.engine, c.score, c.reasons.join("；"));
            }
        }
        return;
    }
    let engine = args.get("engine").unwrap_or("auto").to_string();
    let opts = LocalizeOptions {
        min_len: args.get("min-len").and_then(|v| v.parse().ok()).unwrap_or(2),
        filter_enabled: !args.has("no-filter"),
        filter_mode: args.flag_or("mode", "标准"),
        deep: !args.has("no-deep"),
        include_xp3: !args.has("no-xp3"),
        split_lines: !args.has("no-split-lines"),
    };
    match action.as_str() {
        "extract" => {
            let out_arg = args.get("output").map(PathBuf::from);
            match localize::extract(&root, &engine, &opts) {
                Ok(res) => {
                    let output = out_arg.unwrap_or_else(|| root.join("ManualTransFile.json"));
                    if let Some(parent) = output.parent() {
                        if !parent.as_os_str().is_empty() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                    }
                    let mut map = res.entries.clone();
                    map.insert("_mtool_meta".into(), serde_json::json!({"engine": res.engine}));
                    match std::fs::write(&output, serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default()) {
                        Ok(_) => {
                            println!("提取完成：引擎 {}，扫描 {} 个文件，共 {} 条 -> {}", res.engine, res.files, res.entries.len(), output.display());
                            for e in res.errors.iter().take(5) {
                                eprintln!("警告：{e}");
                            }
                        }
                        Err(e) => {
                            eprintln!("写入输出失败：{e}");
                            std::process::exit(1);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("提取失败：{e}");
                    std::process::exit(1);
                }
            }
        }
        "inject" => {
            let Some(translation) = args.get("translation").or_else(|| args.get("output").filter(|o| o.ends_with(".json"))) else {
                eprintln!("错误：需要 --translation <翻译.json>");
                std::process::exit(2);
            };
            let out_dir = args.get("output").map(PathBuf::from).filter(|p| !p.to_string_lossy().ends_with(".json"));
            match localize::inject(&root, &engine, std::path::Path::new(translation), out_dir.as_deref(), &opts) {
                Ok(res) => {
                    println!(
                        "写回完成：引擎 {}，复制 {} 个文件，替换 {} 处 -> {}",
                        res.engine, res.files, res.replaced, res.out_dir
                    );
                    if let Some(d) = res.dll_replaced {
                        println!("  DLL #US 覆写 {d} 处");
                    }
                    if let Some(b) = res.blob_replaced {
                        println!("  资源串原位覆写 {b} 处");
                    }
                    if let Some(t) = res.text_replaced {
                        println!("  散落文本回写 {t} 处");
                    }
                    for e in res.errors.iter().take(5) {
                        eprintln!("警告：{e}");
                    }
                }
                Err(e) => {
                    eprintln!("写回失败：{e}");
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("错误：未知动作 {other}");
            std::process::exit(2);
        }
    }
}