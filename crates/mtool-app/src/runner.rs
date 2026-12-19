//! 翻译任务调度：并发、重试、断点续译、暂停/取消、双引擎 A/B 并行、LLM 精修、Embedding 智能免翻。

use crate::config::{relevant_glossary, AppConfig};
use futures::stream::{self, StreamExt};
use mtool_core::batch::{parse_batch_result, prepare_batches};
use mtool_core::cache::TranslationCache;
use mtool_core::document::MtoolDocument;
use mtool_core::embed_skip::EmbeddingFilter;
use mtool_core::engine::{create_translator, BatchOutput, BatchRequest, CacheStats, EngineKind, SingleRequest, Translator};
use mtool_core::error::{EngineError, ErrorKind};
use mtool_core::pricing::{estimate_token_cost, model_price};
use mtool_core::quality::assess_quality;
use mtool_core::semantic::{scan_semantic_issues, SemanticIssue, SemanticScorer};
use mtool_core::webhook::{send_webhook, WebhookEvent};
use mtool_core::refine::{
    refine_accepts, refine_batch_messages, refine_single_messages, refine_system_prompt,
};
use mtool_core::text::{is_code_or_noise, protect_text, restore_text, should_skip_translation};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Notify};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub enum JobEvent {
    Log(LogLevel, String),
    Started { total: usize, pending: usize, skipped: usize },
    /// 当前阶段：embed / translate / refine
    Phase { name: &'static str, detail: String },
    Progress(ProgressSnapshot),
    RefineProgress { done: usize, total: usize, refined: usize, failed: usize },
    /// 语义校准扫描结果（仅当开启语义校准时发送）
    SemanticScan { checked: usize, precheck_pass: usize, issues: Vec<SemanticIssue> },
    Finished(FinishSummary),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct ProgressSnapshot {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
    pub skipped: usize,
    pub translated_chars: usize,
    pub cache_hits: usize,
    pub elapsed_ms: u128,
    pub rate_per_sec: f64,
    pub eta_secs: Option<u64>,
    // 双引擎统计
    pub dual: bool,
    pub a_done: usize,
    pub b_done: usize,
    pub a_failed: usize,
    pub b_failed: usize,
    /// Prompt Cache 实时统计
    pub prompt_cache: CacheStats,
}

#[derive(Debug, Clone)]
pub struct FinishSummary {
    pub output_path: String,
    pub success: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cache_hits: usize,
    pub embed_skipped: usize,
    pub refined: usize,
    pub semantic_issues: usize,
    pub elapsed_ms: u128,
    pub cost_estimate: f64,
    pub prompt_cache: CacheStats,
}

#[derive(Clone)]
pub struct JobControl {
    pub paused: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl JobControl {
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }
    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
        self.notify.notify_waiters();
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.notify.notify_waiters();
        self.paused.store(false, Ordering::Relaxed);
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    /// 等待任务被取消（可安全地放入 tokio::select!，取消后立即返回）。
    /// 使用 Notify + 50ms 超时轮询兜底，避免 cancel 恰好发生在检查标志与注册等待之间的丢失唤醒竞态。
    pub async fn cancelled(&self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            tokio::select! {
                _ = self.notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    }
}

pub struct JobOptions {
    pub config: AppConfig,
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub progress_path: PathBuf,
    pub cache_path: PathBuf,
}

/// 引擎工厂：默认使用 `create_translator`，测试时可注入 mock。
pub type TranslatorFactory = Arc<dyn Fn(&mtool_core::EngineConfig) -> Arc<dyn Translator> + Send + Sync>;

struct Shared {
    map: parking_lot::Mutex<HashMap<String, String>>,
    cache: parking_lot::Mutex<TranslationCache>,
    context: parking_lot::Mutex<VecDeque<(String, String)>>,
    done: AtomicUsize,
    failed: AtomicUsize,
    chars: AtomicUsize,
    cache_hits: AtomicUsize,
    cache_stats: parking_lot::Mutex<CacheStats>,
    a_done: AtomicUsize,
    b_done: AtomicUsize,
    a_failed: AtomicUsize,
    b_failed: AtomicUsize,
    last_emit_ms: AtomicU64,
    start: Instant,
    tx: mpsc::UnboundedSender<JobEvent>,
    control: JobControl,
    total: usize,
    skipped: usize,
    dual: bool,
}

impl Shared {
    fn log(&self, level: LogLevel, msg: impl Into<String>) {
        let _ = self.tx.send(JobEvent::Log(level, msg.into()));
    }

    fn emit_progress(&self) {
        let now_ms = self.start.elapsed().as_millis() as u64;
        let last = self.last_emit_ms.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed);
        let finished = done >= self.total;
        if !finished && now_ms.saturating_sub(last) < 60 {
            return;
        }
        self.last_emit_ms.store(now_ms, Ordering::Relaxed);
        let elapsed_ms = self.start.elapsed().as_millis();
        let secs = (elapsed_ms as f64 / 1000.0).max(0.001);
        let rate = done as f64 / secs;
        let eta = if done > 0 && self.total > done {
            Some(((self.total - done) as f64 / rate) as u64)
        } else {
            None
        };
        let _ = self.tx.send(JobEvent::Progress(ProgressSnapshot {
            done,
            total: self.total,
            failed: self.failed.load(Ordering::Relaxed),
            skipped: self.skipped,
            translated_chars: self.chars.load(Ordering::Relaxed),
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            elapsed_ms,
            rate_per_sec: rate,
            eta_secs: eta,
            dual: self.dual,
            a_done: self.a_done.load(Ordering::Relaxed),
            b_done: self.b_done.load(Ordering::Relaxed),
            a_failed: self.a_failed.load(Ordering::Relaxed),
            b_failed: self.b_failed.load(Ordering::Relaxed),
            prompt_cache: self.cache_stats.lock().clone(),
        }));
    }

    fn record_result(&self, source: &str, result: &str, tag: Option<&'static str>) {
        let is_new = {
            let mut map = self.map.lock();
            let is_new = !map.contains_key(source);
            map.insert(source.to_string(), result.to_string());
            is_new
        };
        if is_new {
            self.done.fetch_add(1, Ordering::Relaxed);
            self.chars.fetch_add(source.chars().count(), Ordering::Relaxed);
            match tag {
                Some("A") => {
                    self.a_done.fetch_add(1, Ordering::Relaxed);
                }
                Some("B") => {
                    self.b_done.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
        }
        self.emit_progress();
    }

    fn record_failed(&self, source: &str, tag: Option<&'static str>) {
        let mut map = self.map.lock();
        if !map.contains_key(source) {
            self.done.fetch_add(1, Ordering::Relaxed);
            self.failed.fetch_add(1, Ordering::Relaxed);
            match tag {
                Some("A") => {
                    self.a_failed.fetch_add(1, Ordering::Relaxed);
                }
                Some("B") => {
                    self.b_failed.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
        }
        map.entry(source.to_string()).or_insert_with(|| source.to_string());
        drop(map);
        self.emit_progress();
    }

    fn push_context(&self, source: &str, translated: &str) {
        let mut ctx = self.context.lock();
        ctx.push_back((source.to_string(), translated.to_string()));
        while ctx.len() > 10 {
            ctx.pop_front();
        }
    }

    fn context_snapshot(&self) -> Vec<(String, String)> {
        self.context.lock().iter().cloned().collect()
    }
}

async fn wait_if_paused(control: &JobControl) -> bool {
    loop {
        if control.is_cancelled() {
            return false;
        }
        if control.is_paused() {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(150)) => {}
                _ = control.notify.notified() => {}
            }
            continue;
        }
        return true;
    }
}

fn backoff_secs(attempt: u32, kind: ErrorKind, is_local: bool) -> f64 {
    if is_local {
        return 0.1;
    }
    let base = (2u32.saturating_pow(attempt.min(6)) as f64) * 0.75;
    match kind {
        ErrorKind::RateLimit => base * 2.0 + 1.0,
        ErrorKind::Timeout => base.max(3.0),
        _ => base,
    }
}

async fn translate_once(
    translator: &Arc<dyn Translator>,
    text: &str,
    source: &str,
    target: &str,
    context: &[(String, String)],
    glossary: Option<&str>,
    max_retry: u32,
    is_local: bool,
    control: &JobControl,
) -> Result<String, EngineError> {
    let mut last_err: Option<EngineError> = None;
    for attempt in 0..=max_retry {
        if !wait_if_paused(control).await {
            return Err(EngineError::new(ErrorKind::Cancelled, "已取消"));
        }
        let result = {
            let fut = translator.translate(SingleRequest {
                text,
                source,
                target,
                context,
                glossary,
            });
            tokio::pin!(fut);
            tokio::select! {
                r = &mut fut => r,
                _ = control.cancelled() => return Err(EngineError::new(ErrorKind::Cancelled, "已取消")),
            }
        };
        match result {
            Ok(r) if !r.trim().is_empty() => return Ok(r),
            Ok(_) => last_err = Some(EngineError::api("模型返回空结果")),
            Err(e) => {
                if e.kind == ErrorKind::Auth {
                    return Err(e);
                }
                last_err = Some(e);
            }
        }
        if attempt >= max_retry {
            break;
        }
        let kind = last_err.as_ref().map(|e| e.kind).unwrap_or(ErrorKind::Other);
        let wait = backoff_secs(attempt, kind, is_local).min(30.0);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs_f64(wait)) => {}
            _ = control.cancelled() => return Err(EngineError::new(ErrorKind::Cancelled, "已取消")),
        }
    }
    Err(last_err.unwrap_or_else(|| EngineError::api("未知错误")))
}

fn split_chunks(text: &str, chunk_size: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= chunk_size || chunk_size == 0 {
        return vec![text.to_string()];
    }
    chars.chunks(chunk_size).map(|c| c.iter().collect()).collect()
}

/// 翻译单条文本（含占位符保护、分段、重试、还原）。
#[allow(clippy::too_many_arguments)]
async fn translate_text_full(
    shared: &Arc<Shared>,
    translator: &Arc<dyn Translator>,
    options: &JobOptions,
    text: &str,
    source: &str,
    target: &str,
    glossary_terms: &[(String, String)],
    is_local: bool,
) -> Result<String, EngineError> {
    let cfg = &options.config;
    let glossary_ctx = relevant_glossary(glossary_terms, text, 10, 1200);
    let context = shared.context_snapshot();
    let mut output = String::new();
    for chunk in split_chunks(text, cfg.chunk_size) {
        let protection = protect_text(&chunk, cfg.protect_placeholders, &cfg.protect_patterns);
        let translated = translate_once(
            translator,
            &protection.text,
            source,
            target,
            &context,
            glossary_ctx.as_deref(),
            cfg.max_retry,
            is_local,
            &shared.control,
        )
        .await?;
        let restored = restore_text(&translated, &protection.mapping);
        output.push_str(&restored);
    }
    let output = if output.trim().is_empty() { text.to_string() } else { output };
    if output != text {
        shared.push_context(text, &output);
    }
    Ok(output)
}

fn tag_prefix(tag: Option<&'static str>) -> String {
    match tag {
        Some(t) => format!("[引擎{t}] "),
        None => String::new(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_batch(
    shared: Arc<Shared>,
    translator: Arc<dyn Translator>,
    options: Arc<JobOptions>,
    batch: Vec<String>,
    source: String,
    target: String,
    glossary_terms: Vec<(String, String)>,
    is_local: bool,
    tag: Option<&'static str>,
) {
    if shared.control.is_cancelled() {
        return;
    }
    let cfg = &options.config;
    let joined = batch.join("\n");
    let glossary_ctx = relevant_glossary(&glossary_terms, &joined, 16, 1600);

    let protections: Vec<_> = batch
        .iter()
        .map(|t| protect_text(t, cfg.protect_placeholders, &cfg.protect_patterns))
        .collect();
    let protected: Vec<String> = protections.iter().map(|p| p.text.clone()).collect();

    let mut last_err: Option<EngineError> = None;
    let mut parsed: Option<Vec<String>> = None;
    for attempt in 0..=cfg.max_retry.min(3) {
        if !wait_if_paused(&shared.control).await {
            return;
        }
        let result = {
            let fut = translator.translate_batch(BatchRequest {
                texts: &protected,
                source: &source,
                target: &target,
                glossary: glossary_ctx.as_deref(),
            });
            tokio::pin!(fut);
            tokio::select! {
                r = &mut fut => r,
                _ = shared.control.cancelled() => {
                    shared.log(LogLevel::Warn, "任务已停止，当前批次请求已终止。".to_string());
                    return;
                }
            }
        };
        match result {
            Ok(BatchOutput::Items(items)) if items.len() == batch.len() => {
                parsed = Some(items);
                break;
            }
            Ok(BatchOutput::Raw(raw)) => match parse_batch_result(&raw, batch.len()) {
                Some(items) if items.len() == batch.len() => {
                    parsed = Some(items);
                    break;
                }
                _ => {
                    last_err = Some(EngineError::api("批量输出格式无法解析"));
                    break;
                }
            },
            Ok(_) => {
                last_err = Some(EngineError::api("批量返回数量不匹配"));
                break;
            }
            Err(e) => {
                if e.kind == ErrorKind::Auth {
                    last_err = Some(e);
                    break;
                }
                last_err = Some(e);
                if attempt < cfg.max_retry.min(3) {
                    let kind = last_err.as_ref().map(|e| e.kind).unwrap_or(ErrorKind::Other);
                    let wait = backoff_secs(attempt, kind, is_local).min(20.0);
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs_f64(wait)) => {}
                        _ = shared.control.cancelled() => return,
                    }
                }
            }
        }
    }

    if let Some(items) = parsed {
        for ((source_text, protection), item) in batch.iter().zip(protections.iter()).zip(items.iter()) {
            let restored = restore_text(item, &protection.mapping);
            let final_result = if restored.trim().is_empty() { source_text.clone() } else { restored };
            if cfg.enable_cache && final_result != *source_text {
                shared.cache.lock().insert(&source, &target, source_text, &final_result);
            }
            if final_result == *source_text {
                shared.record_failed(source_text, tag);
            } else {
                shared.push_context(source_text, &final_result);
                shared.record_result(source_text, &final_result, tag);
            }
        }
        return;
    }

    if let Some(err) = &last_err {
        shared.log(LogLevel::Warn, format!("{}批量翻译失败，降级为逐条：{}", tag_prefix(tag), err.message));
    }
    for source_text in &batch {
        if shared.control.is_cancelled() {
            return;
        }
        if shared.map.lock().contains_key(source_text) {
            continue;
        }
        match translate_text_full(&shared, &translator, &options, source_text, &source, &target, &glossary_terms, is_local).await {
            Ok(r) if r != *source_text => {
                if cfg.enable_cache {
                    shared.cache.lock().insert(&source, &target, source_text, &r);
                }
                shared.record_result(source_text, &r, tag);
            }
            Ok(_) => shared.record_failed(source_text, tag),
            Err(e) if e.kind == ErrorKind::Cancelled => return,
            Err(e) => {
                shared.log(LogLevel::Error, format!("{}翻译失败: {} | 文本: {}", tag_prefix(tag), e.message, preview(source_text)));
                shared.record_failed(source_text, tag);
            }
        }
    }
}

fn preview(text: &str) -> String {
    let p: String = text.chars().take(60).collect();
    p.replace('\n', "\\n")
}

/// 用指定引擎处理一批文本（单条或批量模式）。
#[allow(clippy::too_many_arguments)]
async fn run_engine_pipeline(
    shared: Arc<Shared>,
    translator: Arc<dyn Translator>,
    options: Arc<JobOptions>,
    texts: Vec<String>,
    source: String,
    target: String,
    glossary_terms: Vec<(String, String)>,
    is_local: bool,
    tag: Option<&'static str>,
    workers: usize,
    batch_size: usize,
) {
    if texts.is_empty() {
        return;
    }
    let workers = workers.max(1);
    if batch_size > 1 && translator.supports_batch() {
        let batches = prepare_batches(&texts, batch_size, options.config.batch_char_limit);
        shared.log(
            LogLevel::Info,
            format!(
                "{}批量模式：{} 条文本分为 {} 批，每批最多 {} 条",
                tag_prefix(tag),
                texts.len(),
                batches.len(),
                batch_size
            ),
        );
        stream::iter(batches)
            .for_each_concurrent(workers, |batch| {
                let shared = shared.clone();
                let translator = translator.clone();
                let options = options.clone();
                let source = source.clone();
                let target = target.clone();
                let terms = glossary_terms.clone();
                async move {
                    run_batch(shared, translator, options, batch, source, target, terms, is_local, tag).await;
                }
            })
            .await;
    } else {
        stream::iter(texts)
            .for_each_concurrent(workers, |text| {
                let shared = shared.clone();
                let translator = translator.clone();
                let options = options.clone();
                let source = source.clone();
                let target = target.clone();
                let terms = glossary_terms.clone();
                async move {
                    if !wait_if_paused(&shared.control).await || shared.control.is_cancelled() {
                        return;
                    }
                    if shared.map.lock().contains_key(&text) {
                        return;
                    }
                    match translate_text_full(&shared, &translator, &options, &text, &source, &target, &terms, is_local).await {
                        Ok(r) if r != text => {
                            if options.config.enable_cache {
                                shared.cache.lock().insert(&source, &target, &text, &r);
                            }
                            shared.record_result(&text, &r, tag);
                        }
                        Ok(_) => shared.record_failed(&text, tag),
                        Err(e) if e.kind == ErrorKind::Cancelled => {}
                        Err(e) => {
                            shared.log(
                                LogLevel::Error,
                                format!(
                                    "{}翻译失败 [{}]: {} | 文本: {}",
                                    tag_prefix(tag),
                                    e.kind.kind_name(),
                                    e.message.chars().take(120).collect::<String>(),
                                    preview(&text)
                                ),
                            );
                            shared.record_failed(&text, tag);
                        }
                    }
                }
            })
            .await;
    }
}

fn batch_refine_items(items: &[(String, String)], max_chars: usize) -> Vec<Vec<(String, String)>> {
    let max_chars = max_chars.max(200);
    let mut batches: Vec<Vec<(String, String)>> = Vec::new();
    let mut current: Vec<(String, String)> = Vec::new();
    let mut chars = 0usize;
    for (key, initial) in items {
        let est = key.chars().count() + initial.chars().count() + 50;
        if !current.is_empty() && chars + est > max_chars {
            batches.push(std::mem::take(&mut current));
            chars = 0;
        }
        chars += est;
        current.push((key.clone(), initial.clone()));
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// 精修阶段：对低分译文调用 LLM 重新润色/纠错。返回成功精修并采纳的条数。
async fn run_refine_phase(
    shared: Arc<Shared>,
    options: Arc<JobOptions>,
    factory: TranslatorFactory,
    source: &str,
    target: &str,
    forced_keys: &HashSet<String>,
) -> usize {
    let cfg = &options.config;
    let _ = shared.tx.send(JobEvent::Phase { name: "refine", detail: "正在筛选低分译文...".into() });
    shared.log(LogLevel::Info, "=== 第二阶段：LLM 精修 ===");

    let Some(refine_cfg) = cfg.effective_refine_engine() else {
        shared.log(
            LogLevel::Warn,
            "精修阶段：未配置可用的 LLM（需填写精修 Base URL/模型/API Key，或将主引擎设为 OpenAI 兼容/Ollama），跳过精修。",
        );
        return 0;
    };
    shared.log(
        LogLevel::Info,
        format!("【精修·LLM】使用 {} @ {}", refine_cfg.model, refine_cfg.base_url),
    );

    // 1. 质量评分筛选
    let mut to_refine: Vec<(String, String, i32)> = Vec::new();
    {
        let map = shared.map.lock();
        for (key, translated) in map.iter() {
            if translated.trim().is_empty() || translated == key || should_skip_translation(key, false) {
                continue;
            }
            if is_code_or_noise(key) {
                continue;
            }
            let report = assess_quality(key, translated, target);
            let ratio = if !key.is_empty() {
                translated.chars().count() as f64 / key.chars().count() as f64
            } else {
                1.0
            };
            let forced = forced_keys.contains(key) || ratio < 0.15 || ratio > 8.0 || (report.score < 70 && ratio < 0.2);
            if report.score < cfg.refine_threshold as i32 || forced {
                to_refine.push((key.clone(), translated.clone(), report.score));
            }
        }
    }
    if shared.control.is_cancelled() {
        return 0;
    }
    if to_refine.is_empty() {
        shared.log(LogLevel::Info, format!("精修阶段：所有条目质量达标（阈值 {} 分），无需精修", cfg.refine_threshold));
        return 0;
    }
    to_refine.sort_by_key(|(_, _, score)| *score);
    let total = to_refine.len();
    shared.log(
        LogLevel::Info,
        format!(
            "精修阶段：{} 条待精修（质量分数低于 {} 或长度比异常），并发 {}",
            total, cfg.refine_threshold, cfg.refine_workers
        ),
    );
    let _ = shared.tx.send(JobEvent::Phase { name: "refine", detail: format!("待精修 {total} 条") });

    let translator = factory(&refine_cfg);
    let system_prompt = refine_system_prompt(&cfg.refine_prompt, source, target);
    let refined_ctx: Arc<parking_lot::Mutex<VecDeque<(String, String)>>> = Arc::new(parking_lot::Mutex::new(VecDeque::new()));
    let refined = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let workers = cfg.refine_workers.max(1) as usize;
    let batch_chars = cfg.refine_batch_chars;

    let items: Vec<(String, String)> = to_refine.iter().map(|(k, t, _)| (k.clone(), t.clone())).collect();
    let batches: Vec<Vec<(String, String)>> = batch_refine_items(&items, batch_chars);
    shared.log(LogLevel::Info, format!("精修分批：{} 条分为 {} 批（每批≤{} 字符）", total, batches.len(), batch_chars));

    stream::iter(batches)
        .for_each_concurrent(workers, |batch| {
            let shared = shared.clone();
            let translator = translator.clone();
            let system_prompt = system_prompt.clone();
            let refined_ctx = refined_ctx.clone();
            let refined = refined.clone();
            let failed = failed.clone();
            let done = done.clone();
            async move {
                if shared.control.is_cancelled() {
                    return;
                }
                if !wait_if_paused(&shared.control).await {
                    return;
                }
                let batch_len = batch.len();
                let mut accepted: Vec<(String, String)> = Vec::new();
                let mut last_err: Option<String> = None;

                for attempt in 0..4u32 {
                    if shared.control.is_cancelled() {
                        return;
                    }
                    let context: Vec<(String, String)> = refined_ctx.lock().iter().cloned().collect();
                    let messages = if batch_len == 1 {
                        refine_single_messages(&system_prompt, &context, &batch[0].0, &batch[0].1)
                    } else {
                        refine_batch_messages(&system_prompt, &context, &batch)
                    };
                    match translator.complete(messages).await {
                        Ok(raw) => {
                            let candidates: Option<Vec<String>> = if batch_len == 1 {
                                Some(vec![raw.clone()])
                            } else {
                                parse_batch_result(&raw, batch_len)
                            };
                            match candidates {
                                Some(list) if list.len() == batch_len => {
                                    accepted.clear();
                                    for ((key, initial), cand) in batch.iter().zip(list.iter()) {
                                        if let Some(clean) = refine_accepts(key, initial, cand) {
                                            accepted.push((key.clone(), clean));
                                        }
                                    }
                                    break;
                                }
                                _ => {
                                    last_err = Some("精修输出格式无法解析".into());
                                    if attempt < 3 {
                                        tokio::time::sleep(Duration::from_secs((1u64 << attempt).min(8))).await;
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            if e.kind == ErrorKind::Cancelled {
                                return;
                            }
                            last_err = Some(e.message);
                            if e.kind == ErrorKind::Auth {
                                break;
                            }
                            if attempt < 3 {
                                let mut wait = 1u64 << attempt;
                                if e.kind == ErrorKind::RateLimit {
                                    wait *= 2;
                                }
                                tokio::time::sleep(Duration::from_secs(wait.min(16))).await;
                            }
                        }
                    }
                }

                if accepted.is_empty() {
                    failed.fetch_add(batch_len, Ordering::Relaxed);
                    if let Some(err) = last_err {
                        shared.log(
                            LogLevel::Warn,
                            format!("精修一批失败（{} 条）：{}", batch_len, err.chars().take(120).collect::<String>()),
                        );
                    }
                } else {
                    {
                        let mut map = shared.map.lock();
                        let mut ctx = refined_ctx.lock();
                        for (key, clean) in &accepted {
                            map.insert(key.clone(), clean.clone());
                            ctx.push_back((key.clone(), clean.clone()));
                            while ctx.len() > 10 {
                                ctx.pop_front();
                            }
                        }
                    }
                    refined.fetch_add(accepted.len(), Ordering::Relaxed);
                    failed.fetch_add(batch_len.saturating_sub(accepted.len()), Ordering::Relaxed);
                }
                let d = done.fetch_add(batch_len, Ordering::Relaxed) + batch_len;
                let _ = shared.tx.send(JobEvent::RefineProgress {
                    done: d.min(total),
                    total,
                    refined: refined.load(Ordering::Relaxed),
                    failed: failed.load(Ordering::Relaxed),
                });
            }
        })
        .await;

    let count = refined.load(Ordering::Relaxed);
    shared.log(
        LogLevel::Success,
        format!("精修阶段完成：评估 {} 条，成功精修并采纳 {} 条", total, count),
    );
    count
}

/// 翻译前预热：Ollama 预加载模型；OpenAI 兼容引擎预热 Prompt Cache（DeepSeek/TokenHub 才会真正发送探针）。
async fn warmup_one(
    translator: &Arc<dyn Translator>,
    kind: EngineKind,
    label: &str,
    source: &str,
    target: &str,
    shared: &Shared,
) {
    if kind == EngineKind::Ollama {
        match translator.warmup().await {
            Ok(()) => shared.log(LogLevel::Info, format!("{label} Ollama 模型已预热（keep_alive 5m）")),
            Err(e) => shared.log(LogLevel::Warn, format!("{label} Ollama 模型预热失败（忽略，继续翻译）: {e}")),
        }
        return;
    }
    let (ok, msg) = translator.warmup_cache(source, target).await;
    let msg = msg.trim();
    if msg.is_empty() {
        return;
    }
    if ok {
        shared.log(LogLevel::Info, format!("{label} Prompt Cache 预热: {msg}"));
    } else if kind == EngineKind::OpenAi {
        shared.log(LogLevel::Warn, format!("{label} Prompt Cache 预热未完成（忽略）: {msg}"));
    }
}

pub fn spawn_job(
    runtime: &tokio::runtime::Handle,
    options: JobOptions,
) -> (JobControl, mpsc::UnboundedReceiver<JobEvent>) {
    spawn_job_with(runtime, options, None)
}

/// 与 `spawn_job` 相同，但允许注入自定义 `TranslatorFactory`（用于测试或扩展引擎）。
pub fn spawn_job_with(
    runtime: &tokio::runtime::Handle,
    options: JobOptions,
    factory: Option<TranslatorFactory>,
) -> (JobControl, mpsc::UnboundedReceiver<JobEvent>) {
    let control = JobControl {
        paused: Arc::new(AtomicBool::new(false)),
        cancelled: Arc::new(AtomicBool::new(false)),
        notify: Arc::new(Notify::new()),
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let control_clone = control.clone();
    let factory: TranslatorFactory = factory.unwrap_or_else(|| {
        Arc::new(|cfg: &mtool_core::EngineConfig| create_translator(cfg))
    });

    runtime.spawn(async move {
        let log_tx = tx.clone();
        let log = move |level: LogLevel, msg: String| {
            let _ = log_tx.send(JobEvent::Log(level, msg));
        };
        let doc = match MtoolDocument::load(&options.input_path) {
            Ok(d) => d,
            Err(e) => {
                let _ = tx.send(JobEvent::Failed(format!("读取输入文件失败：{}", e.message)));
                return;
            }
        };

        // 已有进度（断点续译）
        let mut map: HashMap<String, String> = if options.config.resume && options.progress_path.exists() {
            std::fs::read_to_string(&options.progress_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        map.retain(|k, v| v != k || should_skip_translation(k, doc.unity_mode) || is_code_or_noise(k));

        let skipped = doc
            .entries
            .iter()
            .filter(|(k, _)| should_skip_translation(k, doc.unity_mode))
            .count();

        // 去重后的待翻译条目
        let mut seen: HashSet<String> = HashSet::new();
        let mut queued: Vec<String> = doc
            .entries
            .iter()
            .filter(|(k, _)| {
                !should_skip_translation(k, doc.unity_mode)
                    && !map.contains_key(k)
                    && !k.trim().is_empty()
                    && seen.insert(k.clone())
            })
            .map(|(k, _)| k.clone())
            .collect();

        let _ = tx.send(JobEvent::Started {
            total: doc.total(),
            pending: queued.len(),
            skipped,
        });
        log(
            LogLevel::Info,
            format!("已加载 {} 条，跳过非游戏文本 {} 条，待翻译 {} 条", doc.total(), skipped, queued.len()),
        );
        if doc.unity_mode {
            log(LogLevel::Info, "识别到 Unity 提取文件特征码 → 启用 Unity 专属乱码跳过模式".to_string());
        }

        // ---------- Embedding 智能免翻过滤 ----------
        let mut embed_skipped = 0usize;
        let embed_filter = if options.config.embed_skip_enabled
            && !options.config.embed_model.trim().is_empty()
            && !options.config.embed_ollama_url.trim().is_empty()
        {
            Some(EmbeddingFilter::new(
                &options.config.embed_ollama_url,
                &options.config.embed_model,
                options.config.embed_threshold,
            ))
        } else {
            None
        };
        if let Some(filter) = &embed_filter {
            let _ = tx.send(JobEvent::Phase { name: "embed", detail: "Embedding 免翻扫描中...".into() });
            let mut kept = Vec::with_capacity(queued.len());
            for text in queued.into_iter() {
                if control_clone.is_cancelled() {
                    kept.push(text);
                    continue;
                }
                if filter.should_skip(&text).await {
                    map.insert(text.clone(), text.clone());
                    embed_skipped += 1;
                } else {
                    kept.push(text);
                }
            }
            queued = kept;
            log(
                LogLevel::Info,
                format!(
                    "🧠 embedding智能免翻: 跳过 {} 条（资源名/代码/内部名，与剧情样本相似度低于阈值 {}）",
                    embed_skipped, options.config.embed_threshold
                ),
            );
        }

        if queued.is_empty() {
            let _ = doc.save(&options.output_path, &map);
            let _ = tx.send(JobEvent::Finished(FinishSummary {
                output_path: options.output_path.display().to_string(),
                success: 0,
                failed: 0,
                skipped,
                cache_hits: 0,
                embed_skipped,
                refined: 0,
                semantic_issues: 0,
                elapsed_ms: 0,
                cost_estimate: 0.0,
                prompt_cache: CacheStats::default(),
            }));
            return;
        }

        let source = options.config.source_lang.clone();
        let target = options.config.target_lang.clone();
        let glossary_terms = options.config.glossary_terms();
        let cache = if options.config.enable_cache {
            TranslationCache::load(options.cache_path.clone())
        } else {
            TranslationCache::default()
        };

        let dual_requested = options.config.dual_enabled;
        let engine_b_valid = options.config.engine_b.validate().is_none();
        if dual_requested && !engine_b_valid {
            log(LogLevel::Warn, "双引擎已开启但引擎 B 配置不完整，已回退为单引擎模式".to_string());
        }
        let dual = dual_requested && engine_b_valid;

        let shared = Arc::new(Shared {
            map: parking_lot::Mutex::new(map),
            cache: parking_lot::Mutex::new(cache),
            context: parking_lot::Mutex::new(VecDeque::new()),
            done: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
            chars: AtomicUsize::new(0),
            cache_hits: AtomicUsize::new(0),
            cache_stats: parking_lot::Mutex::new(CacheStats::default()),
            a_done: AtomicUsize::new(0),
            b_done: AtomicUsize::new(0),
            a_failed: AtomicUsize::new(0),
            b_failed: AtomicUsize::new(0),
            last_emit_ms: AtomicU64::new(0),
            start: Instant::now(),
            tx: tx.clone(),
            control: control_clone.clone(),
            total: queued.len(),
            skipped,
            dual,
        });

        let options = Arc::new(options);

        // 先查缓存，未命中的进入翻译队列
        let mut to_translate: Vec<String> = Vec::new();
        {
            let mut map = shared.map.lock();
            let cache = shared.cache.lock();
            for text in queued {
                if let Some(cached) = cache.get(&source, &target, &text) {
                    map.insert(text.clone(), cached.to_string());
                    shared.cache_hits.fetch_add(1, Ordering::Relaxed);
                    shared.done.fetch_add(1, Ordering::Relaxed);
                    shared.chars.fetch_add(text.chars().count(), Ordering::Relaxed);
                } else {
                    to_translate.push(text);
                }
            }
        }
        let cache_hits = shared.cache_hits.load(Ordering::Relaxed);
        if cache_hits > 0 {
            shared.log(LogLevel::Info, format!("缓存命中 {} 条", cache_hits));
        }
        shared.emit_progress();

        // ---------- 翻译阶段（单引擎或双引擎 A/B 奇偶分片） ----------
        // 同一任务内 A/B 引擎共享 Prompt Cache 身份（prompt_cache_key / X-Session-ID）
        let task_key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            options.input_path.to_string_lossy().hash(&mut h);
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
                .hash(&mut h);
            format!("mtool-{:x}-{:x}", std::process::id(), h.finish())
        };
        let translator_a = factory(&options.config.engine);
        let translator_b = if dual { Some(factory(&options.config.engine_b)) } else { None };
        translator_a.set_cache_identity(&task_key);
        if let Some(tb) = &translator_b {
            tb.set_cache_identity(&task_key);
        }
        let stats_src_a = translator_a.clone();
        let stats_src_b = translator_b.clone();

        // Prompt Cache / 模型预热（不影响主流程，失败仅警告）
        if !to_translate.is_empty() {
            let _ = shared.tx.send(JobEvent::Phase { name: "warmup", detail: "缓存预热中...".into() });
            if let Some(tb) = &translator_b {
                tokio::join!(
                    warmup_one(&translator_a, options.config.engine.kind, "引擎A", &source, &target, &shared),
                    warmup_one(tb, options.config.engine_b.kind, "引擎B", &source, &target, &shared),
                );
            } else {
                warmup_one(&translator_a, options.config.engine.kind, "引擎A", &source, &target, &shared).await;
            }
        }
        let _ = shared.tx.send(JobEvent::Phase { name: "translate", detail: format!("待翻译 {} 条", to_translate.len()) });

        if dual {
            let translator_b = translator_b.expect("dual implies translator_b");
            let is_local_a = options.config.engine.kind == EngineKind::Ollama;
            let is_local_b = options.config.engine_b.kind == EngineKind::Ollama;
            let (tasks_a, tasks_b): (Vec<String>, Vec<String>) =
                to_translate.into_iter().enumerate().fold((Vec::new(), Vec::new()), |(mut a, mut b), (i, t)| {
                    if i % 2 == 0 {
                        a.push(t)
                    } else {
                        b.push(t)
                    }
                    (a, b)
                });
            shared.log(
                LogLevel::Info,
                format!(
                    "双引擎并行：A={}（{} 并发，{} 条） / B={}（{} 并发，{} 条）",
                    options.config.engine.kind.display_name(),
                    options.config.max_workers,
                    tasks_a.len(),
                    options.config.engine_b.kind.display_name(),
                    options.config.engine_b_workers,
                    tasks_b.len()
                ),
            );
            let shared_a = shared.clone();
            let shared_b = shared.clone();
            let options_a = options.clone();
            let options_b = options.clone();
            let source_a = source.clone();
            let target_a = target.clone();
            let source_b = source.clone();
            let target_b = target.clone();
            let terms_a = glossary_terms.clone();
            let terms_b = glossary_terms.clone();
            let bs_a = options.config.batch_size;
            let bs_b = options.config.engine_b_batch_size;
            let workers_a = options.config.max_workers.max(1) as usize;
            let workers_b = options.config.engine_b_workers.max(1) as usize;
            tokio::join!(
                run_engine_pipeline(shared_a, translator_a.clone(), options_a, tasks_a, source_a, target_a, terms_a, is_local_a, Some("A"), workers_a, bs_a),
                run_engine_pipeline(shared_b, translator_b.clone(), options_b, tasks_b, source_b, target_b, terms_b, is_local_b, Some("B"), workers_b, bs_b),
            );
        } else {
            let workers_a = options.config.max_workers.max(1) as usize;
            let bs_a = options.config.batch_size;
            let is_local_a = options.config.engine.kind == EngineKind::Ollama;
            run_engine_pipeline(
                shared.clone(),
                translator_a.clone(),
                options.clone(),
                to_translate,
                source.clone(),
                target.clone(),
                glossary_terms.clone(),
                is_local_a,
                None,
                workers_a,
                bs_a,
            )
            .await;
        }

        // ---------- Prompt Cache 统计汇总 ----------
        let mut merged_stats = stats_src_a.cache_stats();
        if let Some(tb) = &stats_src_b {
            merged_stats.merge(&tb.cache_stats());
        }
        if merged_stats.requests > 0 || merged_stats.prompt > 0 {
            shared.log(
                LogLevel::Info,
                format!(
                    "Prompt Cache 统计：请求 {} 次，命中 {} / 未命中 {}，命中率 {:.1}%，输入 {} tokens（缓存读取 {}，写入 {}），输出 {} tokens",
                    merged_stats.requests,
                    merged_stats.hit,
                    merged_stats.miss,
                    merged_stats.hit_rate() * 100.0,
                    merged_stats.prompt,
                    merged_stats.cache_read,
                    merged_stats.cache_write,
                    merged_stats.completion
                ),
            );
        }
        *shared.cache_stats.lock() = merged_stats.clone();

        // ---------- 语义校准扫描（翻译后、精修前） ----------
        let mut forced_keys: HashSet<String> = HashSet::new();
        let mut semantic_issue_count = 0usize;
        if options.config.semantic_enabled && !shared.control.is_cancelled() {
            let scorer = SemanticScorer::new(
                options.config.semantic_ollama_url.trim(),
                options.config.semantic_model.trim(),
            );
            if scorer.is_configured() {
                let _ = shared.tx.send(JobEvent::Phase { name: "semantic", detail: "语义校准扫描中...".into() });
                shared.log(LogLevel::Info, "=== 语义校准扫描（汉字预检 + Embedding 相似度） ===".to_string());
                let items: Vec<(String, String)> = {
                    let map = shared.map.lock();
                    map.iter()
                        .filter(|(k, v)| !k.trim().is_empty() && v.trim() != k.trim())
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                };
                let tx_progress = shared.tx.clone();
                let cb = move |checked: usize, total: usize, issues: usize| {
                    let _ = tx_progress.send(JobEvent::Phase {
                        name: "semantic".into(),
                        detail: format!("语义校准 {checked}/{total}，疑似问题 {issues} 条"),
                    });
                };
                let result = scan_semantic_issues(&items, &scorer, options.config.semantic_threshold, Some(&cb)).await;
                semantic_issue_count = result.issues.len();
                for issue in result.issues.iter().take(15) {
                    shared.log(
                        LogLevel::Info,
                        format!(
                            "  相似度 {:.2}：{} → {}",
                            issue.similarity,
                            issue.source.chars().take(40).collect::<String>(),
                            issue.target.chars().take(40).collect::<String>()
                        ),
                    );
                }
                if result.issues.len() > 15 {
                    shared.log(LogLevel::Info, format!("  ……其余 {} 条见「语义校准」结果列表", result.issues.len() - 15));
                }
                shared.log(
                    if result.issues.is_empty() { LogLevel::Success } else { LogLevel::Warn },
                    format!(
                        "语义校准完成：检查 {} 条（汉字预检通过 {} 条），发现疑似误译/未译 {} 条（相似度区间 0.40~{:.2}）",
                        result.checked, result.precheck_pass, result.issues.len(), options.config.semantic_threshold
                    ),
                );
                for issue in &result.issues {
                    if items.iter().any(|(s, t)| s == &issue.source && t == &issue.target) {
                        forced_keys.insert(issue.source.clone());
                    }
                }
                let _ = shared.tx.send(JobEvent::SemanticScan {
                    checked: result.checked,
                    precheck_pass: result.precheck_pass,
                    issues: result.issues,
                });
            } else {
                shared.log(LogLevel::Warn, "语义校准已开启但 embedding 地址/模型为空，已跳过".to_string());
            }
        }

        // ---------- 精修阶段 ----------
        let mut refined = 0usize;
        if options.config.refine_enabled && !shared.control.is_cancelled() {
            if !forced_keys.is_empty() {
                shared.log(
                    LogLevel::Info,
                    format!("语义校准发现 {} 条疑似问题，将强制送入 LLM 精修", forced_keys.len()),
                );
            }
            refined = run_refine_phase(shared.clone(), options.clone(), factory.clone(), &source, &target, &forced_keys).await;
        } else if options.config.refine_enabled {
            shared.log(LogLevel::Warn, "任务已取消，跳过 LLM 精修阶段".to_string());
        }

        // ---------- 保存进度、缓存与输出 ----------
        let snapshot = shared.map.lock().clone();
        if let Some(parent) = options.progress_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&snapshot) {
            let _ = std::fs::write(&options.progress_path, json);
        }
        shared.cache.lock().save();

        let cancelled = shared.control.is_cancelled();
        if cancelled {
            shared.log(LogLevel::Warn, "任务已停止，已完成的翻译已保存为进度，可稍后继续。".to_string());
        }

        let failed = shared.failed.load(Ordering::Relaxed);
        let success = shared.done.load(Ordering::Relaxed).saturating_sub(failed);
        let elapsed_ms = shared.start.elapsed().as_millis();
        let cost = estimate_token_cost(
            shared.chars.load(Ordering::Relaxed),
            shared.done.load(Ordering::Relaxed),
            model_price(&options.config.engine.model),
        );

        if !cancelled {
            match doc.save(&options.output_path, &snapshot) {
                Ok(written) => {
                    let _ = shared.tx.send(JobEvent::Log(
                        LogLevel::Success,
                        format!("输出已保存: {}（{} 条）", options.output_path.display(), written),
                    ));
                }
                Err(e) => {
                    let _ = shared.tx.send(JobEvent::Log(
                        LogLevel::Error,
                        format!("保存输出失败: {}", e.message),
                    ));
                }
            }
        }

        let elapsed_ms = elapsed_ms.max(1);
        let _ = shared.tx.send(JobEvent::Progress(ProgressSnapshot {
            done: shared.done.load(Ordering::Relaxed),
            total: shared.total,
            failed,
            skipped,
            translated_chars: shared.chars.load(Ordering::Relaxed),
            cache_hits,
            elapsed_ms,
            rate_per_sec: shared.done.load(Ordering::Relaxed) as f64 / (elapsed_ms as f64 / 1000.0),
            eta_secs: None,
            dual: shared.dual,
            a_done: shared.a_done.load(Ordering::Relaxed),
            b_done: shared.b_done.load(Ordering::Relaxed),
            a_failed: shared.a_failed.load(Ordering::Relaxed),
            b_failed: shared.b_failed.load(Ordering::Relaxed),
            prompt_cache: merged_stats.clone(),
        }));

        // ---------- WebHook 通知 ----------
        if !options.config.webhook_url.trim().is_empty() {
            let status = if cancelled {
                "任务已停止（进度已保存）".to_string()
            } else if failed > 0 {
                format!("翻译完成（成功 {}，失败 {}）", success, failed)
            } else {
                "翻译完成（全部成功）".to_string()
            };
            let elapsed_s = elapsed_ms as f64 / 1000.0;
            let ev = WebhookEvent {
                status,
                total_entries: shared.total + skipped,
                translated: success + cache_hits,
                failed,
                elapsed_seconds: elapsed_s,
                avg_speed: if elapsed_s > 0.0 { shared.done.load(Ordering::Relaxed) as f64 / elapsed_s } else { 0.0 },
                engine: format!("{} / {}", options.config.engine.kind.display_name(), options.config.engine.model),
                output_file: if cancelled { String::new() } else { options.output_path.display().to_string() },
            };
            let kind = options.config.webhook_type.clone();
            let url = options.config.webhook_url.clone();
            match send_webhook(&kind, &url, &ev, false).await {
                Ok(_) => shared.log(LogLevel::Success, "WebHook 通知已发送".to_string()),
                Err(e) => shared.log(LogLevel::Warn, format!("WebHook 通知发送失败: {e}")),
            }
        }

        let _ = shared.tx.send(JobEvent::Finished(FinishSummary {
            output_path: if cancelled { String::new() } else { options.output_path.display().to_string() },
            success,
            failed,
            skipped,
            cache_hits,
            embed_skipped,
            refined,
            semantic_issues: semantic_issue_count,
            elapsed_ms,
            cost_estimate: cost,
            prompt_cache: merged_stats,
        }));
    });

    (control, rx)
}