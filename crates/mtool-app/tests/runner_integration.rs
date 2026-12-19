//! 运行器集成测试：使用 mock 引擎验证单引擎翻译、批量、缓存、双引擎 A/B、LLM 精修与取消。

use futures::future::BoxFuture;
use mtool_app::config::AppConfig;
use mtool_app::runner::{spawn_job_with, JobEvent, JobOptions, TranslatorFactory};
use mtool_core::engine::{BatchOutput, BatchRequest, EngineConfig, EngineKind, SingleRequest, Translator};
use mtool_core::error::{EngineError, EngineResult};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct MockTranslator {
    tag: String,
    calls: Arc<Mutex<HashMap<String, usize>>>,
    batch: bool,
    poor: bool,
    refine_reply: Option<String>,
}

impl Translator for MockTranslator {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn supports_batch(&self) -> bool {
        self.batch
    }

    fn translate<'a>(&'a self, req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        *self.calls.lock().unwrap().entry(self.tag.clone()).or_insert(0) += 1;
        let text = req.text.to_string();
        let poor = self.poor;
        let tag = self.tag.clone();
        Box::pin(async move {
            if poor {
                Ok("好".to_string())
            } else {
                Ok(format!("[{tag}]译:{text}"))
            }
        })
    }

    fn translate_batch<'a>(&'a self, req: BatchRequest<'a>) -> BoxFuture<'a, EngineResult<BatchOutput>> {
        let items: Vec<String> = req.texts.iter().map(|t| format!("批量译:{t}")).collect();
        Box::pin(async move { Ok(BatchOutput::Items(items)) })
    }

    fn complete<'a>(&'a self, messages: Vec<serde_json::Value>) -> BoxFuture<'a, EngineResult<String>> {
        *self.calls.lock().unwrap().entry(self.tag.clone()).or_insert(0) += 1;
        let reply = self.refine_reply.clone().unwrap_or_default();
        let is_batch = messages
            .last()
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
            .map(|c| c.contains("请按编号输出"))
            .unwrap_or(false);
        Box::pin(async move {
            if reply.is_empty() {
                Err(EngineError::config("no refine reply"))
            } else if is_batch {
                Ok(format!("1. {reply}\n2. {reply}\n3. {reply}\n4. {reply}"))
            } else {
                Ok(reply)
            }
        })
    }
}

type CallMap = Arc<Mutex<HashMap<String, usize>>>;

struct HangingTranslator {
    started: Arc<tokio::sync::Notify>,
}

impl Translator for HangingTranslator {
    fn name(&self) -> &'static str {
        "hanging"
    }

    fn translate<'a>(&'a self, _req: SingleRequest<'a>) -> BoxFuture<'a, EngineResult<String>> {
        let started = self.started.clone();
        Box::pin(async move {
            started.notify_one();
            futures::future::pending::<EngineResult<String>>().await
        })
    }
}

fn factory(
    calls: CallMap,
    batch: bool,
    poor: bool,
    refine_reply: Option<String>,
) -> TranslatorFactory {
    Arc::new(move |cfg: &EngineConfig| {
        let is_refine = refine_reply.is_some() && cfg.model.contains("Hunyuan");
        let tag = if is_refine {
            "REFINE".to_string()
        } else {
            format!("{:?}", cfg.kind)
        };
        Arc::new(MockTranslator {
            tag,
            calls: calls.clone(),
            batch: batch && !is_refine,
            poor: poor && !is_refine,
            refine_reply: if is_refine { refine_reply.clone() } else { None },
        })
    })
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "mtool-it-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_input(dir: &TempDir, entries: &[&str]) -> PathBuf {
    let mut map = serde_json::Map::new();
    for e in entries {
        map.insert(e.to_string(), serde_json::Value::String(String::new()));
    }
    let path = dir.0.join("ManualTransFile.json");
    std::fs::write(&path, serde_json::to_string(&map).unwrap()).unwrap();
    path
}

fn base_options(dir: &TempDir, input: PathBuf) -> JobOptions {
    let mut cfg = AppConfig::default();
    cfg.engine = EngineConfig::new(EngineKind::OpenAi);
    cfg.engine.api_key = "test-key".into();
    cfg.engine.model = "mock-main".into();
    cfg.max_workers = 2;
    cfg.max_retry = 1;
    cfg.source_lang = "en".into();
    cfg.target_lang = "zh-CN".into();
    JobOptions {
        config: cfg,
        input_path: input,
        output_path: dir.0.join("out.json"),
        progress_path: dir.0.join("progress.json"),
        cache_path: dir.0.join("cache.json"),
    }
}

fn run_to_end(options: JobOptions, factory: TranslatorFactory) -> (Vec<JobEvent>, mtool_app::FinishSummary) {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let handle = rt.handle().clone();
    let (control, mut rx) = spawn_job_with(&handle, options, Some(factory));
    rt.block_on(async {
        let mut events = Vec::new();
        let mut summary = None;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remain, rx.recv()).await {
                Ok(Some(ev)) => {
                    match &ev {
                        JobEvent::Finished(s) => summary = Some(s.clone()),
                        JobEvent::Failed(e) => panic!("任务失败: {e}"),
                        _ => {}
                    }
                    let done = summary.is_some();
                    events.push(ev);
                    if done {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    control.cancel();
                    panic!("任务超时未结束");
                }
            }
        }
        (events, summary.expect("未收到 Finished 事件"))
    })
}

#[test]
fn single_engine_translates_and_uses_cache() {
    let dir = TempDir::new("single");
    let input = write_input(
        &dir,
        &[
            "Please open the door and come into the room.",
            "The ancient sword glows with a mysterious power.",
            "Hello world, welcome to the new adventure today!",
        ],
    );
    let calls: CallMap = Arc::new(Mutex::new(HashMap::new()));
    let (events, summary) = run_to_end(base_options(&dir, input.clone()), factory(calls.clone(), false, false, None));
    assert_eq!(summary.success, 3, "events={events:?}");
    assert_eq!(summary.failed, 0);
    let out: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&dir.0.join("out.json")).unwrap()).unwrap();
    assert_eq!(
        out["Please open the door and come into the room."].as_str().unwrap(),
        "[OpenAi]译:Please open the door and come into the room."
    );
    let first_calls = calls.lock().unwrap().get("OpenAi").copied().unwrap();
    assert!(first_calls >= 3);

    // 第二次运行：关闭断点续译（不读进度文件）以验证缓存命中，不再调用引擎
    let mut opts2 = base_options(&dir, input);
    opts2.config.resume = false;
    let (_, summary2) = run_to_end(opts2, factory(calls.clone(), false, false, None));
    assert_eq!(summary2.cache_hits, 3, "第二次应全部命中缓存");
    assert_eq!(summary2.success, 3);
    assert_eq!(calls.lock().unwrap().get("OpenAi").copied().unwrap_or(0), first_calls);
}

#[test]
fn batch_mode_uses_translate_batch() {
    let dir = TempDir::new("batch");
    let input = write_input(&dir, &["Item one description.", "Item two description.", "Item three description.", "Item four description."]);
    let mut opts = base_options(&dir, input);
    opts.config.batch_size = 3;
    let calls: CallMap = Arc::new(Mutex::new(HashMap::new()));
    let (_, summary) = run_to_end(opts, factory(calls.clone(), true, false, None));
    assert_eq!(summary.success, 4);
    let out: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&dir.0.join("out.json")).unwrap()).unwrap();
    assert_eq!(out["Item one description."].as_str().unwrap(), "批量译:Item one description.");
    // 单条 translate 没有被调用（批处理成功）
    assert_eq!(calls.lock().unwrap().get("OpenAi").copied().unwrap_or(0), 0);
}

#[test]
fn dual_engine_splits_even_and_odd() {
    let dir = TempDir::new("dual");
    let input = write_input(
        &dir,
        &[
            "The first ancient gate slowly opens before us.",
            "The second ancient gate remains tightly locked.",
            "The third ancient gate leads into the darkness.",
            "The fourth ancient gate hides a secret treasure.",
        ],
    );
    let mut opts = base_options(&dir, input);
    opts.config.dual_enabled = true;
    opts.config.engine_b = EngineConfig::new(EngineKind::Google);
    opts.config.engine_b_workers = 1;
    let calls: CallMap = Arc::new(Mutex::new(HashMap::new()));
    let (events, summary) = run_to_end(opts, factory(calls.clone(), false, false, None));
    assert_eq!(summary.success, 4, "events={events:?}");
    let map = calls.lock().unwrap();
    assert_eq!(map.get("OpenAi").copied().unwrap_or(0), 2, "A 引擎应处理偶数位 2 条");
    assert_eq!(map.get("Google").copied().unwrap_or(0), 2, "B 引擎应处理奇数位 2 条");
    let has_dual_progress = events.iter().any(|e| matches!(e, JobEvent::Progress(p) if p.dual && p.a_done == 2 && p.b_done == 2));
    assert!(has_dual_progress, "应上报 A/B 双方完成数");
}

#[test]
fn refine_phase_rewrites_low_quality_entries() {
    let dir = TempDir::new("refine");
    let input = write_input(&dir, &["Please open the door and come in.", "The ancient sword glows with mysterious power."]);
    let mut opts = base_options(&dir, input);
    opts.config.refine_enabled = true;
    opts.config.refine_llm_api_key = "refine-key".into();
    opts.config.refine_threshold = 80;
    opts.config.refine_workers = 1;
    opts.config.batch_size = 1;
    let calls: CallMap = Arc::new(Mutex::new(HashMap::new()));
    let (events, summary) = run_to_end(
        opts,
        factory(calls.clone(), false, true, Some("请推开门走进来吧。".into())),
    );
    assert_eq!(summary.success, 2, "events={events:?}");
    assert!(summary.refined >= 1, "应有条目被精修，events={events:?}");
    let out: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&dir.0.join("out.json")).unwrap()).unwrap();
    assert_eq!(out["Please open the door and come in."].as_str().unwrap(), "请推开门走进来吧。");
    assert!(events.iter().any(|e| matches!(e, JobEvent::RefineProgress { .. })));
    assert!(calls.lock().unwrap().contains_key("REFINE"));
}

#[test]
fn cancelled_before_start_finishes_without_output() {
    let dir = TempDir::new("cancel");
    let input = write_input(&dir, &["Some pending text here."]);
    let opts = base_options(&dir, input);
    let calls: CallMap = Arc::new(Mutex::new(HashMap::new()));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (control, mut rx) = spawn_job_with(&rt.handle().clone(), opts, Some(factory(calls, false, false, None)));
    control.cancel();
    let summary = rt.block_on(async {
        loop {
            match rx.recv().await {
                Some(JobEvent::Finished(s)) => break s,
                Some(JobEvent::Failed(e)) => panic!("failed: {e}"),
                Some(_) => continue,
                None => panic!("channel closed without Finished"),
            }
        }
    });
    assert_eq!(summary.output_path, "");
    assert!(!dir.0.join("out.json").exists());
}

#[test]
fn cancel_interrupts_inflight_request_and_skips_output() {
    let dir = TempDir::new("inflight-cancel");
    let input = write_input(&dir, &["Some pending text here."]);
    let mut opts = base_options(&dir, input);
    opts.config.max_retry = 3;
    opts.config.max_workers = 1;
    let started = Arc::new(tokio::sync::Notify::new());
    let started_for_factory = started.clone();
    let factory: TranslatorFactory = Arc::new(move |_cfg: &EngineConfig| {
        Arc::new(HangingTranslator {
            started: started_for_factory.clone(),
        }) as Arc<dyn Translator>
    });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (control, mut rx) = spawn_job_with(&rt.handle().clone(), opts, Some(factory));
    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remain, rx.recv()).await {
                Ok(Some(JobEvent::Started { .. })) => break,
                Ok(Some(JobEvent::Failed(e))) => panic!("任务失败: {e}"),
                Ok(Some(_)) => continue,
                Ok(None) => panic!("渠道提前关闭"),
                Err(_) => panic!("等待任务启动超时"),
            }
        }
        tokio::time::timeout(std::time::Duration::from_secs(3), started.notified())
            .await
            .expect("mock 翻译请求未开始");
        let t0 = std::time::Instant::now();
        control.cancel();
        let summary = loop {
            match tokio::time::timeout(std::time::Duration::from_millis(1500), rx.recv()).await {
                Ok(Some(JobEvent::Finished(s))) => break s,
                Ok(Some(JobEvent::Failed(e))) => panic!("任务失败: {e}"),
                Ok(Some(_)) => continue,
                Ok(None) => panic!("渠道提前关闭，未收到 Finished"),
                Err(_) => panic!("取消后运行器未在 1.5 秒内结束"),
            }
        };
        assert!(t0.elapsed() < std::time::Duration::from_millis(1500));
        assert_eq!(summary.output_path, "");
        assert_eq!(summary.success, 0);
        assert_eq!(summary.failed, 0);
    });
    assert!(!dir.0.join("out.json").exists());
}