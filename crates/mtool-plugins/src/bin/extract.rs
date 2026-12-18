//! 原生 Rust 游戏文本提取插件（替代 `extract_unity_rpgmaker.py`）。
//! 用法：mtool-plugin-extract --input <游戏目录> [--output <输出.json/txt>] [--engine auto|unity|rpgmaker]
//!       [--format json|json_lines|galtransl|txt|...] [--min-len 2] [--deep] [--filter] [--mode 标准]

use mtool_plugins::cli::Args;
use mtool_plugins::extract::{self, ExportFormat, ExtractEngine, ExtractOptions};
use std::path::PathBuf;

fn main() {
    let args = Args::parse(std::env::args());
    if args.has("help") || args.has("h") {
        println!("用法: mtool-plugin-extract --input <游戏目录> [--output <输出文件>] [--engine auto|unity|rpgmaker] [--format json|txt|galtransl|json_lines|json_list_messages] [--min-len N] [--deep] [--filter] [--mode 标准|严格|激进]");
        return;
    }
    let Some(input) = args.get("input") else {
        eprintln!("错误：缺少 --input <游戏目录>");
        std::process::exit(2);
    };
    let game_dir = PathBuf::from(input);
    let engine = match ExtractEngine::parse(args.get("engine").unwrap_or("auto")) {
        Some(e) => e,
        None => {
            eprintln!("错误：未知引擎类型 {}", args.get("engine").unwrap_or(""));
            std::process::exit(2);
        }
    };
    let opts = ExtractOptions {
        engine,
        min_len: args.get("min-len").and_then(|v| v.parse().ok()).unwrap_or(2),
        skip_translated: !args.has("no-skip-translated"),
        deep: args.has("deep"),
        filter_enabled: args.has("filter"),
        filter_mode: args.flag_or("mode", "标准"),
    };
    if args.has("detect") {
        match extract::detect_engine(&game_dir) {
            Some((name, id)) => println!("检测到引擎: {name} ({id})"),
            None => println!("未检测到受支持的引擎（Unity / RPG Maker MV/MZ）"),
        }
        return;
    }
    let output = args
        .get("output")
        .map(PathBuf::from)
        .unwrap_or_else(|| game_dir.join("ManualTransFile.json"));
    let format = args.get("format").and_then(ExportFormat::parse);
    match extract::extract_to_file(&game_dir, &output, &opts, format) {
        Ok((extracted, path)) => {
            println!(
                "提取完成：引擎 {}，扫描文件 {} 个，共 {} 条 -> {}",
                extracted.engine,
                extracted.stat.files_scanned,
                extracted.lines.len(),
                path.display()
            );
        }
        Err(e) => {
            eprintln!("提取失败：{e}");
            std::process::exit(1);
        }
    }
}