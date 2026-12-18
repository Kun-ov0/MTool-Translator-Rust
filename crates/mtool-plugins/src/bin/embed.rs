//! 原生 Rust 内嵌汉化插件（替代 `embed_rpgmaker_xunity.py`）。
//! 用法：mtool-plugin-embed --input <游戏目录> [--action detect|scan|embed|restore|deploy|inject|launch|all]
//!       [--translation <翻译.json>] [--engine auto|rpgmaker|unity] [--template <xunity_template>]

use mtool_plugins::cli::Args;
use mtool_plugins::embed;
use std::path::{Path, PathBuf};

fn guess_translation(root: &Path, args: &Args) -> Option<PathBuf> {
    if let Some(t) = args.get("translation") {
        let p = PathBuf::from(t);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(o) = args.get("output") {
        let p = PathBuf::from(o);
        if p.is_file() && p.extension().map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) {
            return Some(p);
        }
    }
    for rel in ["ManualTransFile.json", "www/ManualTransFile.json", "translation.json", "translated.json"] {
        let p = root.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn main() {
    let args = Args::parse(std::env::args());
    if args.has("help") || args.has("h") {
        println!("用法: mtool-plugin-embed --input <游戏目录> [--action detect|scan|embed|restore|deploy|inject|launch|all] [--translation <翻译.json>] [--engine auto|rpgmaker|unity] [--template <xunity_template>] [--split-lines]");
        return;
    }
    let Some(input) = args.get("input") else {
        eprintln!("错误：缺少 --input <游戏目录>");
        std::process::exit(2);
    };
    let root = PathBuf::from(input);
    let engine_arg = args.get("engine").unwrap_or("auto").to_lowercase();
    let action = args.get("action").unwrap_or("auto").to_lowercase();

    // 检测
    let (detected, desc) = embed::detect_engine(&root);
    let engine = if engine_arg == "rpgmaker" || engine_arg.starts_with("rpg") {
        "rpgmaker"
    } else if engine_arg == "unity" {
        "unity"
    } else {
        detected
    };
    if action == "auto" && args.get("translation").is_none() && args.get("output").is_none() && args.get("action").is_none() {
        // 工具协议只传 --input：输出检测结果
        println!("引擎: {} ({})", desc, if engine.is_empty() { "unknown" } else { engine });
        return;
    }
    if action == "detect" {
        println!("引擎: {} ({})", desc, if engine.is_empty() { "unknown" } else { engine });
        println!("主程序: {}", embed::find_game_exe(&root).map(|p| p.display().to_string()).unwrap_or_else(|| "未找到".into()));
        let (ok, msg) = embed::check_installed(&root);
        println!("XUnity: {} ({msg})", if ok { "已安装" } else { "未安装" });
        return;
    }

    let trans_path = guess_translation(&root, &args);
    let split = args.has("split-lines");

    if engine == "rpgmaker" || (engine.is_empty() && (action == "scan" || action == "embed" || action == "restore")) {
        match action.as_str() {
            "restore" => match embed::restore_rpgmaker(&root) {
                Ok(n) => println!("已恢复 {n} 个文件（来自 _data_backup）"),
                Err(e) => {
                    eprintln!("恢复失败：{e}");
                    std::process::exit(1);
                }
            },
            "scan" | "embed" | "auto" => {
                let Some(tp) = trans_path else {
                    eprintln!("错误：未找到翻译 JSON（请用 --translation 指定，或在游戏目录放 ManualTransFile.json）");
                    std::process::exit(2);
                };
                let td = match embed::load_trans_dict(&tp, split || args.get("split-lines").is_none()) {
                    Ok(t) => t,
                    Err(e) => {
                        eprintln!("错误：{e}");
                        std::process::exit(1);
                    }
                };
                println!("翻译字典：共 {} 条，已翻译 {} 条（{}）", td.total, td.done, tp.display());
                let matches = match embed::scan_rpgmaker(&root, &td) {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("错误：{e}");
                        std::process::exit(1);
                    }
                };
                let total_matches: usize = matches.iter().map(|m| m.matches).sum();
                if action == "scan" {
                    for m in &matches {
                        println!("  {:<40} 命中 {} 处{}", m.rel, m.matches, if m.already_backed_up { "（已有备份）" } else { "" });
                    }
                    println!("扫描完成：{} 个文件，共 {} 处可替换", matches.len(), total_matches);
                } else {
                    match embed::embed_rpgmaker_all(&root, &td, &matches) {
                        Ok((files, n)) => println!("嵌入完成：{} 个文件，共替换 {} 处（原件已备份到 _data_backup）", files, n),
                        Err(e) => {
                            eprintln!("嵌入失败：{e}");
                            std::process::exit(1);
                        }
                    }
                }
            }
            other => {
                eprintln!("错误：RPG Maker 不支持动作 {other}");
                std::process::exit(2);
            }
        }
        return;
    }

    // Unity / XUnity
    let template = embed::find_xunity_template(args.get("template").map(Path::new));
    let mut log = |s: &str| {
        println!("{s}");
    };
    let launched = match action.as_str() {
        "deploy" => {
            let Some(tpl) = template.as_deref() else {
                eprintln!("错误：找不到 xunity_template 目录，可用 --template 指定");
                std::process::exit(1);
            };
            let real = embed::ensure_ascii_game_dir(&root, &mut log);
            if !embed::deploy_framework(&real, tpl, &mut log) {
                std::process::exit(1);
            }
            false
        }
        "inject" => {
            let Some(tp) = trans_path.as_deref() else {
                eprintln!("错误：未提供翻译 JSON（--translation）");
                std::process::exit(2);
            };
            let real = embed::ensure_ascii_game_dir(&root, &mut log);
            if !embed::inject_translation(&real, tp, &mut log) {
                std::process::exit(1);
            }
            false
        }
        "launch" => embed::launch_game(&embed::ensure_ascii_game_dir(&root, &mut log), &mut log),
        "all" | "auto" => {
            let Some(tpl) = template.as_deref() else {
                eprintln!("错误：找不到 xunity_template 目录，可用 --template 指定");
                std::process::exit(1);
            };
            embed::deploy_inject_launch(&root, trans_path.as_deref(), tpl, args.has("launch"), &mut log)
        }
        other => {
            eprintln!("错误：未知动作 {other}");
            std::process::exit(2);
        }
    };
    let _ = launched;
}