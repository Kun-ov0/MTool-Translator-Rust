//! 传统翻译引擎：谷歌、必应、MyMemory、百度、有道、DeepL、Azure、腾讯、阿里、IBM Watson。

use super::{response_json, BatchOutput, BatchRequest, EngineConfig, EngineKind, SingleRequest, Translator};
use crate::error::{EngineError, EngineResult};
use crate::text::detect_lang;
use base64::Engine as _;
use chrono::Utc;
use futures::future::BoxFuture;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

struct BingToken {
    ig: String,
    iid: String,
    key: String,
    token: String,
    fetched_at: std::time::Instant,
}

pub struct TraditionalTranslator {
    cfg: EngineConfig,
    client: reqwest::Client,
    proxy_index: AtomicUsize,
    bing_token: Mutex<Option<BingToken>>,
    bing_sfx: AtomicU64,
}

fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
}
fn sha256_hex(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

fn rfc3986_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

impl TraditionalTranslator {
    fn new(cfg: &EngineConfig) -> Self {
        Self {
            client: super::build_http_client(cfg.timeout_secs),
            cfg: cfg.clone(),
            proxy_index: AtomicUsize::new(0),
            bing_token: Mutex::new(None),
            bing_sfx: AtomicU64::new(0),
        }
    }

    async fn post_form(&self, url: &str, form: &[(String, String)], headers: &[(&str, &str)]) -> EngineResult<Value> {
        let mut req = self.client.post(url).form(form);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.send().await.map_err(EngineError::classify_err)?;
        response_json(resp).await
    }

    async fn google(&self, text: &str, src: &str, tgt: &str) -> EngineResult<String> {
        let path = format!(
            "/translate_a/single?client=gtx&sl={}&tl={}&dt=t&q={}",
            src,
            tgt,
            rfc3986_encode(text)
        );
        let proxies: Vec<&String> = self.cfg.proxies.iter().filter(|p| !p.trim().is_empty()).collect();
        let mut last_err: Option<EngineError> = None;
        for attempt in 0..3usize {
            let url = if proxies.is_empty() {
                format!("https://translate.googleapis.com{path}")
            } else {
                let i = self.proxy_index.fetch_add(1, Ordering::Relaxed) % proxies.len();
                format!("{}{}", proxies[i].trim_end_matches('/'), path)
            };
            let resp = match self.client.get(&url).send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = Some(EngineError::classify_err(e));
                    continue;
                }
            };
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                last_err = Some(super::http_error(status, &body));
                tokio::time::sleep(std::time::Duration::from_millis(800 * (attempt as u64 + 1))).await;
                continue;
            }
            if body.contains("<!doctype") || body.contains("<html") {
                return Err(EngineError::api("谷歌翻译代理返回了网页而不是翻译接口，请检查 Worker 地址"));
            }
            let data: Value = serde_json::from_str(&body)
                .map_err(|e| EngineError::api(format!("谷歌响应解析失败: {e}")))?;
            let mut out = String::new();
            if let Some(segments) = data.get(0).and_then(|v| v.as_array()) {
                for seg in segments {
                    if let Some(s) = seg.get(0).and_then(|v| v.as_str()) {
                        out.push_str(s);
                    }
                }
            }
            if out.is_empty() {
                return Err(EngineError::api("谷歌翻译返回空结果"));
            }
            return Ok(out);
        }
        Err(last_err.unwrap_or_else(|| EngineError::api("谷歌翻译失败（已重试3次）")))
    }

    fn bing_base(&self) -> String {
        let proxies: Vec<&String> = self.cfg.proxies.iter().filter(|p| !p.trim().is_empty()).collect();
        if proxies.is_empty() {
            "https://cn.bing.com".to_string()
        } else {
            let i = self.proxy_index.fetch_add(1, Ordering::Relaxed) % proxies.len();
            proxies[i].trim_end_matches('/').to_string()
        }
    }

    async fn bing_token(&self, base: &str) -> EngineResult<(String, String, String, String)> {
        if let Some(tok) = self.bing_token.lock().as_ref() {
            if tok.fetched_at.elapsed().as_secs() < 3000 {
                return Ok((tok.ig.clone(), tok.iid.clone(), tok.key.clone(), tok.token.clone()));
            }
        }
        let resp = self
            .client
            .get(format!("{base}/translator"))
            .header("Accept-Language", "zh-CN,zh;q=0.9")
            .send()
            .await
            .map_err(|e| EngineError::api(format!("获取必应 token 失败: {e}")))?;
        let html = resp.text().await.map_err(|e| EngineError::api(format!("获取必应 token 失败: {e}")))?;
        let ig = Regex::new(r#"IG:"([A-F0-9]+)""#)
            .unwrap()
            .captures(&html)
            .map(|c| c[1].to_string())
            .ok_or_else(|| EngineError::api("无法从必应页面获取 IG"))?;
        let iid = Regex::new(r#"data-iid="([^"]+)""#)
            .unwrap()
            .captures(&html)
            .or_else(|| Regex::new(r#"IID:"([^"]+)""#).unwrap().captures(&html))
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| "translator.5023".to_string());
        let ap = Regex::new(r#"params_AbusePreventionHelper\s*=\s*\[\s*(\d+)\s*,\s*"([^"]+)""#)
            .unwrap()
            .captures(&html)
            .ok_or_else(|| EngineError::api("无法从必应页面获取防滥用 token"))?;
        let key = ap[1].to_string();
        let token = ap[2].to_string();
        *self.bing_token.lock() = Some(BingToken {
            ig: ig.clone(),
            iid: iid.clone(),
            key: key.clone(),
            token: token.clone(),
            fetched_at: std::time::Instant::now(),
        });
        Ok((ig, iid, key, token))
    }

    async fn bing(&self, text: &str, src: &str, tgt: &str) -> EngineResult<String> {
        let lang = |l: &str| match l.to_lowercase().as_str() {
            "auto" => "auto-detect".to_string(),
            "zh-cn" | "zh" => "zh-Hans".to_string(),
            "zh-tw" => "zh-Hant".to_string(),
            other => other.to_string(),
        };
        let base = self.bing_base();
        let (ig, iid, key, token) = self.bing_token(&base).await?;
        let sfx = self.bing_sfx.fetch_add(1, Ordering::Relaxed) + 1;
        let url = format!("{base}/ttranslatev3?isVertical=1&IG={ig}&IID={iid}&SFX={sfx}");
        let form = vec![
            ("text".to_string(), text.to_string()),
            ("fromLang".to_string(), lang(src)),
            ("toLang".to_string(), lang(tgt)),
            ("token".to_string(), token),
            ("key".to_string(), key),
            ("tryFetchingGenderDebiasedTranslations".to_string(), "true".to_string()),
        ];
        let data = self
            .post_form(
                &url,
                &form,
                &[
                    ("Origin", "https://cn.bing.com"),
                    ("Referer", "https://cn.bing.com/translator"),
                    ("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8"),
                ],
            )
            .await?;
        if data.get("ShowCaptcha").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Err(EngineError::new(crate::error::ErrorKind::RateLimit, "必应翻译要求验证码，请降低并发或稍后再试"));
        }
        if let Some(sc) = data.get("statusCode").and_then(|v| v.as_i64()) {
            if sc != 200 {
                *self.bing_token.lock() = None;
                return Err(EngineError::api(format!("必应翻译错误 statusCode={sc}")));
            }
        }
        let out = data
            .get(0)
            .or_else(|| if data.is_array() { data.get(0) } else { None })
            .and_then(|v| v.get("translations"))
            .and_then(|t| t.get(0))
            .and_then(|t| t.get("text"))
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        out.ok_or_else(|| EngineError::api(format!("必应翻译返回异常: {}", data.to_string().chars().take(200).collect::<String>())))
    }

    async fn mymemory(&self, text: &str, src: &str, tgt: &str) -> EngineResult<String> {
        let src = if src.eq_ignore_ascii_case("auto") { detect_lang(text) } else { src };
        let mut params: Vec<(&str, String)> = vec![
            ("q", text.to_string()),
            ("langpair", format!("{src}|{tgt}")),
        ];
        if !self.cfg.email.trim().is_empty() {
            params.push(("de", self.cfg.email.trim().to_string()));
        }
        let resp = self
            .client
            .get("https://api.mymemory.translated.net/get")
            .query(&params)
            .send()
            .await
            .map_err(EngineError::classify_err)?;
        let data = response_json(resp).await?;
        if data.get("responseStatus").and_then(|v| v.as_i64()) != Some(200) {
            let detail = data.get("responseDetails").and_then(|v| v.as_str()).unwrap_or("未知错误");
            return Err(EngineError::from_message(detail));
        }
        data.pointer("/responseData/translatedText")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| EngineError::api("MyMemory 返回格式异常"))
    }

    async fn baidu(&self, texts: &[String], src: &str, tgt: &str) -> EngineResult<Vec<String>> {
        let combined = texts.join("\n");
        let salt = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() % 30000 + 32768).to_string();
        let sign = md5_hex(&format!("{}{}{}{}", self.cfg.api_id, combined, salt, self.cfg.api_key));
        let form = vec![
            ("q".to_string(), combined),
            ("from".to_string(), src.to_string()),
            ("to".to_string(), tgt.to_string()),
            ("appid".to_string(), self.cfg.api_id.clone()),
            ("salt".to_string(), salt),
            ("sign".to_string(), sign),
        ];
        let data = self
            .post_form("https://fanyi-api.baidu.com/api/trans/vip/translate", &form, &[])
            .await?;
        if let Some(code) = data.get("error_code") {
            let msg = data.get("error_msg").and_then(|v| v.as_str()).unwrap_or("");
            return Err(EngineError::api(format!("百度错误 {code}: {msg}")));
        }
        let items: Vec<String> = data
            .get("trans_result")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.get("dst").and_then(|s| s.as_str()).map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if items.is_empty() {
            return Err(EngineError::api("百度翻译返回空结果"));
        }
        Ok(items)
    }

    async fn youdao(&self, texts: &[String], src: &str, tgt: &str) -> EngineResult<Vec<String>> {
        let combined = texts.join("\n");
        let salt = ((std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() % 30000) + 32768).to_string();
        let curtime = Utc::now().timestamp().to_string();
        let chars: Vec<char> = combined.chars().collect();
        let q = if chars.len() <= 20 {
            combined.clone()
        } else {
            let head: String = chars.iter().take(10).collect();
            let tail: String = chars.iter().skip(chars.len() - 10).collect();
            format!("{}{}{}", head, chars.len(), tail)
        };
        let sign = sha256_hex(&format!("{}{}{}{}{}", self.cfg.api_id, q, salt, curtime, self.cfg.api_key));
        let form = vec![
            ("q".to_string(), combined),
            ("from".to_string(), src.to_string()),
            ("to".to_string(), tgt.to_string()),
            ("appKey".to_string(), self.cfg.api_id.clone()),
            ("salt".to_string(), salt),
            ("sign".to_string(), sign),
            ("signType".to_string(), "v3".to_string()),
            ("curtime".to_string(), curtime),
        ];
        let data = self.post_form("https://openapi.youdao.com/api", &form, &[]).await?;
        let code = data.get("errorCode").and_then(|v| v.as_str()).unwrap_or("0");
        if code != "0" {
            return Err(EngineError::api(format!("有道错误: {code}")));
        }
        Ok(data
            .get("translation")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default())
    }

    async fn deepl(&self, texts: &[String], src: &str, tgt: &str) -> EngineResult<Vec<String>> {
        let key = self.cfg.api_key.trim();
        let base = if key.ends_with(":fx") { "https://api-free.deepl.com" } else { "https://api.deepl.com" };
        let target = tgt.to_uppercase().replace("ZH-CN", "ZH").replace("ZH-TW", "ZH");
        let mut form: Vec<(String, String)> = vec![("target_lang".to_string(), target)];
        if !src.eq_ignore_ascii_case("auto") {
            form.push(("source_lang".to_string(), src.to_uppercase()));
        }
        for t in texts {
            form.push(("text".to_string(), t.clone()));
        }
        let auth = format!("DeepL-Auth-Key {key}");
        let data = self
            .post_form(&format!("{base}/v2/translate"), &form, &[("Authorization", auth.as_str())])
            .await?;
        let out: Vec<String> = data
            .get("translations")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|t| t.get("text").and_then(|s| s.as_str()).map(|s| s.to_string())).collect())
            .unwrap_or_default();
        if out.is_empty() {
            return Err(EngineError::api("DeepL 返回空结果"));
        }
        Ok(out)
    }

    async fn azure(&self, texts: &[String], src: &str, tgt: &str) -> EngineResult<Vec<String>> {
        let endpoint = if self.cfg.base_url.trim().is_empty() {
            "https://api.cognitive.microsofttranslator.com"
        } else {
            self.cfg.base_url.trim().trim_end_matches('/')
        };
        let url = format!("{endpoint}/translate?api-version=3.0&from={src}&to={tgt}");
        let body: Vec<Value> = texts.iter().map(|t| json!({"text": t})).collect();
        let mut req = self
            .client
            .post(&url)
            .header("Ocp-Apim-Subscription-Key", &self.cfg.api_key)
            .json(&body);
        if !self.cfg.api_id.trim().is_empty() {
            req = req.header("Ocp-Apim-Subscription-Region", &self.cfg.api_id);
        }
        let resp = req.send().await.map_err(EngineError::classify_err)?;
        let data = response_json(resp).await?;
        if let Some(err) = data.get("error") {
            let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("Azure 错误");
            return Err(EngineError::from_message(msg));
        }
        Ok(data
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|d| {
                        d.pointer("/translations/0/text")
                            .and_then(|s| s.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn tencent(&self, text: &str, src: &str, tgt: &str) -> EngineResult<String> {
        let secret_id = self.cfg.api_id.trim();
        let secret_key = self.cfg.api_key.trim();
        let service = "tmt";
        let host = "tmt.tencentcloudapi.com";
        let action = "TextTranslate";
        let version = "2018-03-21";
        let payload = json!({"SourceText": text, "Source": src, "Target": tgt, "ProjectId": 0}).to_string();
        let timestamp = Utc::now().timestamp();
        let date = Utc::now().format("%Y-%m-%d").to_string();
        let canonical_headers = format!("content-type:application/json\nhost:{host}\nx-tc-action:{}\n", action.to_lowercase());
        let signed_headers = "content-type;host;x-tc-action";
        let hashed_payload = sha256_hex(&payload);
        let canonical_request = format!("POST\n/\n\n{canonical_headers}\n{signed_headers}\n{hashed_payload}");
        let credential_scope = format!("{date}/{service}/tc3_request");
        let hashed_canonical = sha256_hex(&canonical_request);
        let string_to_sign = format!("TC3-HMAC-SHA256\n{timestamp}\n{credential_scope}\n{hashed_canonical}");

        fn sign(key: &[u8], msg: &str) -> Vec<u8> {
            let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("hmac key");
            mac.update(msg.as_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        let secret_date = sign(format!("TC3{secret_key}").as_bytes(), &date);
        let secret_service = sign(&secret_date, service);
        let secret_signing = sign(&secret_service, "tc3_request");
        let signature = hex::encode(sign(&secret_signing, &string_to_sign));
        let authorization = format!("TC3-HMAC-SHA256 Credential={secret_id}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}");
        let resp = self
            .client
            .post(format!("https://{host}/"))
            .header("Authorization", authorization)
            .header("Content-Type", "application/json")
            .header("Host", host)
            .header("X-TC-Action", action)
            .header("X-TC-Timestamp", timestamp.to_string())
            .header("X-TC-Version", version)
            .body(payload)
            .send()
            .await
            .map_err(EngineError::classify_err)?;
        let data = response_json(resp).await?;
        let resp_obj = data.get("Response").cloned().unwrap_or(json!({}));
        if let Some(err) = resp_obj.get("Error") {
            let msg = err.get("Message").and_then(|m| m.as_str()).unwrap_or("腾讯错误");
            return Err(EngineError::from_message(msg));
        }
        resp_obj
            .get("TargetText")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| EngineError::api("腾讯翻译返回格式异常"))
    }

    async fn alibaba(&self, text: &str, src: &str, tgt: &str) -> EngineResult<String> {
        let nonce = format!("{:x}-{}", Utc::now().timestamp_nanos_opt().unwrap_or(0), std::process::id());
        let mut params: Vec<(String, String)> = vec![
            ("Action".into(), "TranslateGeneral".into()),
            ("Version".into(), "2018-10-12".into()),
            ("Format".into(), "JSON".into()),
            ("AccessKeyId".into(), self.cfg.api_id.clone()),
            ("SignatureMethod".into(), "HMAC-SHA1".into()),
            ("SignatureVersion".into(), "1.0".into()),
            ("SignatureNonce".into(), nonce),
            ("Timestamp".into(), Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()),
            ("FormatType".into(), "text".into()),
            ("SourceLanguage".into(), src.to_string()),
            ("TargetLanguage".into(), tgt.to_string()),
            ("SourceText".into(), text.to_string()),
            ("Scene".into(), "general".into()),
        ];
        params.sort_by(|a, b| a.0.cmp(&b.0));
        let canonicalized = params
            .iter()
            .map(|(k, v)| format!("{}={}", rfc3986_encode(k), rfc3986_encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let string_to_sign = format!("GET&%2F&{}", rfc3986_encode(&canonicalized));
        let mut mac = Hmac::<Sha1>::new_from_slice(format!("{}&", self.cfg.api_key.trim()).as_bytes()).expect("hmac key");
        mac.update(string_to_sign.as_bytes());
        let signature = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        let query = format!("{canonicalized}&Signature={}", rfc3986_encode(&signature));
        let resp = self
            .client
            .get(format!("https://mt.aliyuncs.com/?{query}"))
            .send()
            .await
            .map_err(EngineError::classify_err)?;
        let data = response_json(resp).await?;
        let code = data.get("Code").and_then(|v| v.as_str()).unwrap_or("200");
        if code != "200" {
            let msg = data.get("Message").and_then(|v| v.as_str()).unwrap_or("阿里错误");
            return Err(EngineError::from_message(msg));
        }
        data.pointer("/Data/Translated")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| EngineError::api("阿里翻译返回格式异常"))
    }

    async fn ibm(&self, text: &str, src: &str, tgt: &str) -> EngineResult<String> {
        let endpoint = self.cfg.base_url.trim().trim_end_matches('/');
        let url = format!("{endpoint}/v3/translate?version=2018-05-01");
        let creds = base64::engine::general_purpose::STANDARD.encode(format!("apikey:{}", self.cfg.api_key.trim()));
        let resp = self
            .client
            .post(&url)
            .header("Authorization", format!("Basic {creds}"))
            .json(&json!({"text": [text], "source": src, "target": tgt}))
            .send()
            .await
            .map_err(EngineError::classify_err)?;
        let data = response_json(resp).await?;
        if let Some(err) = data.get("error") {
            return Err(EngineError::api(format!("IBM 错误: {err}")));
        }
        data.pointer("/translations/0/translation")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| EngineError::api("IBM Watson 返回格式异常"))
    }
}

impl Translator for TraditionalTranslator {
    fn name(&self) -> &'static str {
        self.cfg.kind.display_name()
    }

    fn supports_batch(&self) -> bool {
        self.cfg.kind.supports_batch()
    }

    fn translate<'a>(&'a self, req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        Box::pin(async move {
            match self.cfg.kind {
                EngineKind::Google => self.google(req.text, req.source, req.target).await,
                EngineKind::Bing => self.bing(req.text, req.source, req.target).await,
                EngineKind::MyMemory => self.mymemory(req.text, req.source, req.target).await,
                EngineKind::Baidu => Ok(self.baidu(&[req.text.to_string()], req.source, req.target).await?.remove(0)),
                EngineKind::Youdao => Ok(self.youdao(&[req.text.to_string()], req.source, req.target).await?.remove(0)),
                EngineKind::DeepL => Ok(self.deepl(&[req.text.to_string()], req.source, req.target).await?.remove(0)),
                EngineKind::Azure => Ok(self.azure(&[req.text.to_string()], req.source, req.target).await?.remove(0)),
                EngineKind::Tencent => self.tencent(req.text, req.source, req.target).await,
                EngineKind::Alibaba => self.alibaba(req.text, req.source, req.target).await,
                EngineKind::IbmWatson => self.ibm(req.text, req.source, req.target).await,
            EngineKind::Plugin => Err(crate::error::EngineError::config("插件引擎不经过传统翻译通道")),
                _ => Err(EngineError::config("不支持的引擎类型")),
            }
        })
    }

    fn translate_batch<'a>(&'a self, req: BatchRequest<'a>) -> BoxFuture<'a, EngineResult<BatchOutput>> {
        Box::pin(async move {
            let texts: Vec<String> = req.texts.to_vec();
            let result = match self.cfg.kind {
                EngineKind::Baidu => self.baidu(&texts, req.source, req.target).await?,
                EngineKind::Youdao => self.youdao(&texts, req.source, req.target).await?,
                EngineKind::DeepL => self.deepl(&texts, req.source, req.target).await?,
                EngineKind::Azure => self.azure(&texts, req.source, req.target).await?,
                _ => {
                    let mut out = Vec::with_capacity(texts.len());
                    for t in &texts {
                        let r = self
                            .translate(SingleRequest {
                                text: t,
                                source: req.source,
                                target: req.target,
                                context: &[],
                                glossary: req.glossary,
                            })
                            .await?;
                        out.push(r);
                    }
                    out
                }
            };
            Ok(BatchOutput::Items(result))
        })
    }
}

pub fn build(cfg: &EngineConfig) -> std::sync::Arc<dyn Translator> {
    std::sync::Arc::new(TraditionalTranslator::new(cfg))
}
