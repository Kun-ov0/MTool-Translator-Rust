//! WebHook 通知：翻译完成/失败后推送通知，支持通用 JSON / 钉钉 / 企业微信群机器人。

use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookEvent {
    pub status: String,
    pub total_entries: usize,
    pub translated: usize,
    pub failed: usize,
    pub elapsed_seconds: f64,
    pub avg_speed: f64,
    pub engine: String,
    pub output_file: String,
}

pub fn build_payload(kind: &str, ev: &WebhookEvent, is_test: bool) -> serde_json::Value {
    let text = format!(
        "【MTool翻译工具】{}\n引擎：{}\n总条目：{}  成功：{}  失败：{}\n耗时：{:.1}秒  平均速度：{:.1}条/秒\n输出文件：{}\n时间：{}",
        ev.status,
        ev.engine,
        ev.total_entries,
        ev.translated,
        ev.failed,
        ev.elapsed_seconds,
        ev.avg_speed,
        ev.output_file,
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    match kind {
        "dingtalk" | "wecom" => json!({"msgtype": "text", "text": {"content": text}}),
        _ => json!({
            "event": if is_test { "test" } else { "translation_complete" },
            "app": "MTool翻译工具",
            "version": crate::update::APP_VERSION,
            "timestamp": chrono::Local::now().to_rfc3339(),
            "status": ev.status,
            "total_entries": ev.total_entries,
            "translated": ev.translated,
            "failed": ev.failed,
            "elapsed_seconds": ev.elapsed_seconds,
            "avg_speed": ev.avg_speed,
            "engine": ev.engine,
            "output_file": ev.output_file,
            "message": text,
        }),
    }
}

/// 发送 WebHook 通知；返回响应体摘要或错误信息。
pub async fn send_webhook(kind: &str, url: &str, ev: &WebhookEvent, is_test: bool) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("WebHook URL 为空".into());
    }
    let payload = build_payload(kind, ev, is_test);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.post(url).json(&payload).send().await.map_err(|e| format!("发送失败: {e}"))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), body.chars().take(200).collect::<String>()));
    }
    Ok(body.chars().take(200).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> WebhookEvent {
        WebhookEvent {
            status: "翻译完成（全部成功）".into(),
            total_entries: 10,
            translated: 9,
            failed: 0,
            elapsed_seconds: 12.5,
            avg_speed: 0.7,
            engine: "OpenAI兼容".into(),
            output_file: "out.json".into(),
        }
    }

    #[test]
    fn payload_shapes() {
        let ding = build_payload("dingtalk", &sample(), false);
        assert_eq!(ding["msgtype"], "text");
        assert!(ding["text"]["content"].as_str().unwrap().contains("MTool翻译工具"));
        let generic = build_payload("generic", &sample(), true);
        assert_eq!(generic["event"], "test");
        assert_eq!(generic["translated"], 9);
    }
}