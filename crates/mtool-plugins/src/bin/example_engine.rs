//! 原生 Rust 示例翻译引擎插件（替代原 `example_plugin.py`）。
//! 协议：stdin 一行 JSON `{"action":"translate","text":"..."}` → stdout `{"translation":"..."}`。

use std::io::{self, BufRead, Write};

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<serde_json::Value>(&line) {
            Ok(v) => {
                let action = v.get("action").and_then(|a| a.as_str()).unwrap_or("translate");
                let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("");
                if action == "ping" {
                    serde_json::json!({"ok": true, "plugin": "rs_example", "version": env!("CARGO_PKG_VERSION")})
                } else if text.is_empty() {
                    serde_json::json!({"error": "缺少 text 字段"})
                } else {
                    serde_json::json!({"translation": format!("【示例译文】{text}")})
                }
            }
            Err(e) => serde_json::json!({"error": format!("非法 JSON 请求: {e}")}),
        };
        let _ = writeln!(stdout, "{}", resp);
        let _ = stdout.flush();
    }
}