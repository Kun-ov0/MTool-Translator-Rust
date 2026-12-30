//! 应用状态、事件处理与交互逻辑。

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::IndexPath;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use mtool_app::runner::LogLevel;
use mtool_app::{spawn_job, AppConfig, FinishSummary, JobControl, JobEvent, JobOptions, ProgressSnapshot};
use mtool_core::document::{DocumentSummary, Issue, MtoolDocument};
use mtool_core::engine::{create_translator, EngineConfig, EngineKind, SingleRequest, Translator};
use mtool_core::lang::LANGUAGES;
use mtool_core::plugin::{discover_plugins, plugin_dir, PluginInfo};
use mtool_core::pricing::{estimate_token_cost, model_price};
use mtool_core::semantic::{scan_semantic_issues, SemanticIssue, SemanticScorer};
use mtool_core::update::{check_latest_release, open_url, APP_VERSION, DEFAULT_UPDATE_REPO};
use gpui_kit::assets::IconName;
use std::path::PathBuf;
use std::time::Duration;

actions!(mtool, [StartTranslation]);

/// 主窗口内的面板（pane）：所有操作都在同一个窗口里通过 pane / 状态切换完成，不做页面跳转。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Workbench,
    Toolbox,
    Engine,
    Glossary,
    Quality,
    Settings,
}

impl Pane {
    pub const ALL: [Pane; 6] = [
        Pane::Workbench,
        Pane::Toolbox,
        Pane::Engine,
        Pane::Glossary,
        Pane::Quality,
        Pane::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Pane::Workbench => "工作台",
            Pane::Toolbox => "工具箱",
            Pane::Engine => "引擎配置",
            Pane::Glossary => "术语表",
            Pane::Quality => "质量检测",
            Pane::Settings => "设置",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Pane::Workbench => "导入 MTool JSON，配置翻译流水线并实时监控进度",
            Pane::Toolbox => "原生 Rust 插件：文本提取、内嵌汉化、XUnity 注入与万能本地化",
            Pane::Engine => "管理翻译引擎、凭据与连接参数",
            Pane::Glossary => "维护术语对照，翻译时自动注入相关条目",
            Pane::Quality => "扫描译文质量问题，并进行语义校准",
            Pane::Settings => "外观、语义校准、通知、插件与更新",
        }
    }

    /// 导航图标：统一使用 Lucide 图标。
    pub fn icon(self) -> IconName {
        match self {
            Pane::Workbench => IconName::LayoutDashboard,
            Pane::Toolbox => IconName::Wrench,
            Pane::Engine => IconName::Cpu,
            Pane::Glossary => IconName::BookOpen,
            Pane::Quality => IconName::ShieldCheck,
            Pane::Settings => IconName::Settings,
        }
    }
}

pub struct TranslatorApp {
    /// 当前 pane（同窗口状态切换，非页面路由）。
    pub pane: Pane,
    pub config: AppConfig,
    pub rt: tokio::runtime::Handle,

    // ---- 焦点与滚动所有者 ----
    /// 根焦点所有者：根元素 `track_focus` 于此，并声明 `Mtool` 键盘上下文；启动后聚焦于此。
    pub focus_handle: FocusHandle,
    /// 滚动所有者：主面板内容区（`pane-body`）。
    pub pane_scroll: ScrollHandle,
    /// 滚动所有者：质量检测「规则问题列表」。
    pub quality_scroll: ScrollHandle,
    /// 滚动所有者：质量检测「语义疑似列表」。
    pub semantic_scroll: ScrollHandle,
    /// 滚动所有者：工具箱「输出日志」。
    pub tool_log_scroll: ScrollHandle,

    // ---- 工作台 ----
    pub input_path: Entity<InputState>,
    pub pending_path: Option<String>,
    pub pending_engine: Option<EngineKind>,
    pub file_summary: Option<String>,
    pub doc_summary: Option<DocumentSummary>,
    pub source_select: Entity<SelectState<SearchableVec<String>>>,
    pub target_select: Entity<SelectState<SearchableVec<String>>>,
    pub workers_input: Entity<InputState>,
    pub retry_input: Entity<InputState>,
    pub chunk_input: Entity<InputState>,
    pub batch_input: Entity<InputState>,
    pub protect_cb: bool,
    pub cache_cb: bool,
    pub resume_cb: bool,
    pub batch_enabled: bool,
    // 双引擎 / 精修 / Embedding 开关
    pub dual_cb: bool,
    pub refine_cb: bool,
    pub embed_cb: bool,
    pub pending_engine_b: Option<EngineKind>,
    pub pending_plugin: Option<String>,

    // ---- 引擎 B（双引擎并行） ----
    pub engine_b_select: Entity<SelectState<SearchableVec<String>>>,
    pub b_api_key_input: Entity<InputState>,
    pub b_api_id_input: Entity<InputState>,
    pub b_model_input: Entity<InputState>,
    pub b_base_url_input: Entity<InputState>,
    pub b_workers_input: Entity<InputState>,
    pub b_batch_input: Entity<InputState>,

    // ---- LLM 精修 ----
    pub refine_base_input: Entity<InputState>,
    pub refine_key_input: Entity<InputState>,
    pub refine_model_input: Entity<InputState>,
    pub refine_threshold_input: Entity<InputState>,
    pub refine_workers_input: Entity<InputState>,
    pub refine_batch_chars_input: Entity<InputState>,
    pub refine_prompt_input: Entity<TextareaState>,

    // ---- Embedding 智能免翻 ----
    pub embed_url_input: Entity<InputState>,
    pub embed_model_input: Entity<InputState>,
    pub embed_threshold_input: Entity<InputState>,

    // ---- 语义校准 ----
    pub semantic_cb: bool,
    pub semantic_url_input: Entity<InputState>,
    pub semantic_model_input: Entity<InputState>,
    pub semantic_threshold_input: Entity<InputState>,
    pub semantic_issues: Vec<SemanticIssue>,
    pub semantic_msg: Option<String>,
    pub semantic_running: bool,

    // ---- WebHook / 更新 / 插件 / 导入 ----
    pub webhook_url_input: Entity<InputState>,
    pub webhook_type_input: Entity<InputState>,
    pub update_msg: Option<String>,
    pub update_url: Option<String>,
    pub plugin_infos: Vec<PluginInfo>,
    pub plugin_msg: Option<String>,
    pub pending_import: Option<AppConfig>,

    // ---- 工具箱（Rust 原生插件能力） ----
    pub tool_dir_input: Entity<InputState>,
    pub tool_trans_input: Entity<InputState>,
    pub pending_tool_dir: Option<String>,
    pub pending_tool_trans: Option<String>,
    pub tool_running: bool,
    pub tool_msg: Option<String>,
    pub tool_logs: Vec<String>,

    // ---- 质量检测 ----
    pub quality_issues: Vec<Issue>,
    pub quality_msg: Option<String>,

    // ---- 引擎配置 ----
    pub engine_select: Entity<SelectState<SearchableVec<String>>>,
    pub api_key_input: Entity<InputState>,
    pub api_id_input: Entity<InputState>,
    pub model_input: Entity<InputState>,
    pub base_url_input: Entity<InputState>,
    pub email_input: Entity<InputState>,
    pub timeout_input: Entity<InputState>,
    pub proxies_input: Entity<InputState>,
    pub test_rx: Option<tokio::sync::mpsc::UnboundedReceiver<Result<String, String>>>,
    /// 引擎配置页内的「测试连接 / 缓存预热」结果反馈（不只写工作台日志）。
    pub engine_msg: Option<String>,

    // ---- 术语表 ----
    pub glossary_input: Entity<TextareaState>,

    // ---- 全局设置 ----
    pub dark_mode: bool,
    pub output_suffix_input: Entity<InputState>,
    pub settings_msg: Option<String>,

    // ---- 任务状态 ----
    pub job: Option<JobControl>,
    pub job_running: bool,
    /// 最近一次任务是否以失败告终（用于顶栏与进度卡片的明确状态表达）。
    pub last_job_failed: bool,
    pub progress: ProgressSnapshot,
    pub summary: Option<FinishSummary>,
    pub logs: Vec<(LogLevel, String)>,
    pub log_scroll: ScrollHandle,
    pub status_text: String,
    pub _subs: Vec<Subscription>,
}

impl TranslatorApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = AppConfig::load();
        let rt = tokio::runtime::Handle::current();

        // 初始化主题
        Theme::change(
            if config.dark_mode { ThemeMode::Dark } else { ThemeMode::Light },
            Some(window),
            cx,
        );

        let engine_cfg = config.engine.clone();

        let input_path = cx.new(|cx| {
            InputState::new(window, cx).placeholder("选择 ManualTransFile.json 或译文 JSON 文件")
        });
        let workers_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("并发数")
                .default_value(config.max_workers.to_string())
        });
        let retry_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("重试次数")
                .default_value(config.max_retry.to_string())
        });
        let chunk_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("单条分段长度")
                .default_value(config.chunk_size.to_string())
        });
        let batch_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("批量条数")
                .default_value(config.batch_size.to_string())
        });

        let lang_names: Vec<String> = LANGUAGES.iter().map(|(n, _)| n.to_string()).collect();
        let sources: Vec<String> = LANGUAGES
            .iter()
            .filter(|(_, c)| *c != "zh-TW")
            .map(|(n, _)| n.to_string())
            .collect();
        let targets: Vec<String> = LANGUAGES
            .iter()
            .filter(|(_, c)| *c != "auto")
            .map(|(n, _)| n.to_string())
            .collect();
        let _ = lang_names;
        let src_idx = sources
            .iter()
            .position(|n| mtool_core::lang::code_from_label(n) == config.source_lang)
            .unwrap_or(0);
        let tgt_idx = targets
            .iter()
            .position(|n| mtool_core::lang::code_from_label(n) == config.target_lang)
            .unwrap_or(0);

        let source_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(sources.clone()),
                Some(IndexPath::new(src_idx)),
                window,
                cx,
            )
        });
        let target_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(targets.clone()),
                Some(IndexPath::new(tgt_idx)),
                window,
                cx,
            )
        });

        let plugin_list = discover_plugins(&plugin_dir());
        let mut engine_names: Vec<String> = EngineKind::ALL.iter().map(|k| k.display_name().to_string()).collect();
        for p in &plugin_list {
            if p.kind == mtool_core::plugin::PluginKind::Engine && !p.legacy_python {
                engine_names.push(format!("插件: {}", p.name));
            }
        }
        let engine_idx = if engine_cfg.kind == EngineKind::Plugin {
            plugin_list
                .iter()
                .find(|p| p.manifest.as_ref().map(|m| m.id == engine_cfg.plugin_id).unwrap_or(false))
                .and_then(|p| engine_names.iter().position(|n| *n == format!("插件: {}", p.name)))
                .unwrap_or(0)
        } else {
            EngineKind::ALL.iter().position(|k| *k == engine_cfg.kind).unwrap_or(0)
        };
        let engine_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(engine_names),
                Some(IndexPath::new(engine_idx)),
                window,
                cx,
            )
        });

        let api_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("API Key（仅保存在本机用户配置目录）")
                .default_value(engine_cfg.api_key.clone())
        });
        let api_id_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("AppID / SecretId / 账号标识")
                .default_value(engine_cfg.api_id.clone())
        });
        let model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("模型名称，如 tencent/Hunyuan-MT-7B")
                .default_value(engine_cfg.model.clone())
        });
        let base_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Base URL，如 https://api.siliconflow.cn/v1")
                .default_value(engine_cfg.base_url.clone())
        });
        let email_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("MyMemory 可选的邮箱(de=)")
                .default_value(engine_cfg.email.clone())
        });
        let timeout_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("超时秒数")
                .default_value(engine_cfg.timeout_secs.to_string())
        });
        let proxies_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("代理地址，多个用逗号分隔（留空直连）")
                .default_value(engine_cfg.proxies.join(", "))
        });

        // ---- 引擎 B ----
        let engine_b_names: Vec<String> = EngineKind::ALL.iter().map(|k| k.display_name().to_string()).collect();
        let engine_b_idx = EngineKind::ALL
            .iter()
            .position(|k| *k == config.engine_b.kind)
            .unwrap_or(0);
        let engine_b_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(engine_b_names),
                Some(IndexPath::new(engine_b_idx)),
                window,
                cx,
            )
        });
        let b_cfg = config.engine_b.clone();
        let b_api_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("引擎 B 的 API Key")
                .default_value(b_cfg.api_key.clone())
        });
        let b_api_id_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("AppID / SecretId / 账号标识")
                .default_value(b_cfg.api_id.clone())
        });
        let b_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("引擎 B 模型")
                .default_value(b_cfg.model.clone())
        });
        let b_base_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("引擎 B Base URL")
                .default_value(b_cfg.base_url.clone())
        });
        let b_workers_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("引擎 B 并发")
                .default_value(config.engine_b_workers.to_string())
        });
        let b_batch_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("引擎 B 批量条数")
                .default_value(config.engine_b_batch_size.to_string())
        });

        // ---- 精修 ----
        let refine_base_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("精修 LLM Base URL")
                .default_value(config.refine_llm_base_url.clone())
        });
        let refine_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("精修 LLM API Key")
                .default_value(config.refine_llm_api_key.clone())
        });
        let refine_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("精修模型，如 tencent/Hunyuan-MT-7B")
                .default_value(config.refine_llm_model.clone())
        });
        let refine_threshold_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("质量分数阈值 (0-100)")
                .default_value(config.refine_threshold.to_string())
        });
        let refine_workers_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("精修并发")
                .default_value(config.refine_workers.to_string())
        });
        let refine_batch_chars_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("精修每批最大字符数")
                .default_value(config.refine_batch_chars.to_string())
        });
        let refine_prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("精修提示词")
                .default_value(config.refine_prompt.clone())
        });

        // ---- Embedding ----
        let embed_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Ollama 地址，如 http://localhost:11434")
                .default_value(config.embed_ollama_url.clone())
        });
        let embed_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Embedding 模型名称")
                .default_value(config.embed_model.clone())
        });
        let embed_threshold_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("相似度阈值 (0-1)")
                .default_value(format!("{:.2}", config.embed_threshold))
        });

        let semantic_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("语义校准 Ollama 地址，如 http://localhost:11434")
                .default_value(config.semantic_ollama_url.clone())
        });
        let semantic_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("语义校准 Embedding 模型")
                .default_value(config.semantic_model.clone())
        });
        let semantic_threshold_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("语义相似度阈值 (0-1)")
                .default_value(format!("{:.2}", config.semantic_threshold))
        });
        let webhook_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("WebHook URL（留空不通知）")
                .default_value(config.webhook_url.clone())
        });
        let webhook_type_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("generic / dingtalk / wecom")
                .default_value(config.webhook_type.clone())
        });

        let glossary_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("每行一条术语：原文=译文")
                .default_value(config.glossary.clone())
        });
        let output_suffix_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输出文件后缀")
                .default_value(config.output_suffix.clone())
        });
        let tool_dir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("游戏根目录，如 D:\\Games\\MyGame")
        });
        let tool_trans_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("译文 JSON（内嵌/写回时使用，可选自动发现 ManualTransFile.json）")
        });

        let focus_handle = cx.focus_handle();
        let mut app = Self {
            pane: Pane::Workbench,
            focus_handle,
            pane_scroll: ScrollHandle::new(),
            quality_scroll: ScrollHandle::new(),
            semantic_scroll: ScrollHandle::new(),
            tool_log_scroll: ScrollHandle::new(),
            protect_cb: config.protect_placeholders,
            cache_cb: config.enable_cache,
            resume_cb: config.resume,
            batch_enabled: config.batch_size > 1,
            dual_cb: config.dual_enabled,
            refine_cb: config.refine_enabled,
            embed_cb: config.embed_skip_enabled,
            pending_engine_b: None,
            pending_plugin: None,
            engine_b_select,
            b_api_key_input,
            b_api_id_input,
            b_model_input,
            b_base_url_input,
            b_workers_input,
            b_batch_input,
            refine_base_input,
            refine_key_input,
            refine_model_input,
            refine_threshold_input,
            refine_workers_input,
            refine_batch_chars_input,
            refine_prompt_input,
            embed_url_input,
            embed_model_input,
            embed_threshold_input,
            semantic_cb: config.semantic_enabled,
            semantic_url_input,
            semantic_model_input,
            semantic_threshold_input,
            semantic_issues: Vec::new(),
            semantic_msg: None,
            semantic_running: false,
            webhook_url_input,
            webhook_type_input,
            update_msg: None,
            update_url: None,
            plugin_infos: plugin_list,
            plugin_msg: None,
            pending_import: None,
            tool_dir_input,
            tool_trans_input,
            pending_tool_dir: None,
            pending_tool_trans: None,
            tool_running: false,
            tool_msg: None,
            tool_logs: Vec::new(),
            quality_issues: Vec::new(),
            quality_msg: None,
            dark_mode: config.dark_mode,
            timeout_input,
            config,
            rt,
            input_path,
            pending_path: None,
            pending_engine: None,
            file_summary: None,
            doc_summary: None,
            source_select,
            target_select,
            workers_input,
            retry_input,
            chunk_input,
            batch_input,
            engine_select,
            api_key_input,
            api_id_input,
            model_input,
            base_url_input,
            email_input,
            proxies_input,
            test_rx: None,
            engine_msg: None,
            glossary_input,
            output_suffix_input,
            settings_msg: None,
            job: None,
            job_running: false,
            last_job_failed: false,
            progress: ProgressSnapshot::default(),
            summary: None,
            logs: Vec::new(),
            log_scroll: ScrollHandle::new(),
            status_text: "就绪".to_string(),
            _subs: Vec::new(),
        };

        // 订阅下拉框选择事件
        let sub = cx.subscribe(&app.source_select, |this, _, event: &SelectEvent<SearchableVec<String>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = event {
                this.config.source_lang = mtool_core::lang::code_from_label(label);
                cx.notify();
            }
        });
        app._subs.push(sub);
        let sub = cx.subscribe(&app.target_select, |this, _, event: &SelectEvent<SearchableVec<String>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = event {
                this.config.target_lang = mtool_core::lang::code_from_label(label);
                cx.notify();
            }
        });
        app._subs.push(sub);
        let sub = cx.subscribe(&app.engine_select, |this, _, event: &SelectEvent<SearchableVec<String>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = event {
                if let Some(plugin_name) = label.strip_prefix("插件: ") {
                    if let Some(p) = this.plugin_infos.iter().find(|p| p.name == plugin_name && p.kind == mtool_core::plugin::PluginKind::Engine) {
                        this.pending_plugin = p.manifest.as_ref().map(|m| m.id.clone());
                    }
                } else if let Some(kind) = EngineKind::from_display_name(label) {
                    if kind != this.config.engine.kind {
                        this.pending_engine = Some(kind);
                    }
                }
            }
            cx.notify();
        });
        app._subs.push(sub);
        let sub = cx.subscribe(&app.engine_b_select, |this, _, event: &SelectEvent<SearchableVec<String>>, cx| {
            if let SelectEvent::Confirm(Some(label)) = event {
                if let Some(kind) = EngineKind::from_display_name(label) {
                    if kind != this.config.engine_b.kind {
                        this.pending_engine_b = Some(kind);
                    }
                }
            }
            cx.notify();
        });
        app._subs.push(sub);

        // 窗口大小 / 最大化状态变化时刷新界面，保证标题栏「最大化 / 还原」图标同步
        let sub = cx.observe_window_bounds(window, |_, _, cx| cx.notify());
        app._subs.push(sub);

        // 初始焦点交给根元素，保证快捷键（Ctrl+Enter 开始翻译等）立即可用
        cx.defer_in(window, |this, window, cx| {
            window.focus(&this.focus_handle, cx);
        });

        app
    }

    pub fn switch_engine_b(&mut self, kind: EngineKind, window: &mut Window, cx: &mut Context<Self>) {
        let cfg = EngineConfig::new(kind);
        self.config.engine_b = cfg.clone();
        self.config.engine_b_workers = kind.recommended_workers() as u32;
        self.b_api_key_input.update(cx, |s, cx| s.set_value(cfg.api_key.clone(), window, cx));
        self.b_api_id_input.update(cx, |s, cx| s.set_value(cfg.api_id.clone(), window, cx));
        self.b_model_input.update(cx, |s, cx| s.set_value(cfg.model.clone(), window, cx));
        self.b_base_url_input.update(cx, |s, cx| s.set_value(cfg.base_url.clone(), window, cx));
        self.b_workers_input.update(cx, |s, cx| s.set_value(kind.recommended_workers().to_string(), window, cx));
        self.engine_msg = None;
        self.status_text = format!("引擎 B 已切换为 {}", kind.display_name());
        cx.notify();
    }

    pub fn switch_engine_plugin(&mut self, plugin_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut cfg = EngineConfig::new(EngineKind::Plugin);
        cfg.plugin_id = plugin_id.to_string();
        cfg.model = plugin_id.to_string();
        self.config.engine = cfg.clone();
        self.config.max_workers = EngineKind::Plugin.recommended_workers() as u32;
        self.api_key_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.api_id_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.model_input.update(cx, |s, cx| s.set_value(cfg.model.clone(), window, cx));
        self.base_url_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.email_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.timeout_input.update(cx, |s, cx| s.set_value(cfg.timeout_secs.to_string(), window, cx));
        self.proxies_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.workers_input.update(cx, |s, cx| s.set_value(EngineKind::Plugin.recommended_workers().to_string(), window, cx));
        self.engine_msg = None;
        self.status_text = format!("已切换到自定义插件引擎：{plugin_id}");
        cx.notify();
    }

    pub fn switch_engine(&mut self, kind: EngineKind, window: &mut Window, cx: &mut Context<Self>) {
        let cfg = EngineConfig::new(kind);
        self.config.engine = cfg.clone();
        self.config.max_workers = kind.recommended_workers() as u32;
        self.api_key_input.update(cx, |s, cx| s.set_value(cfg.api_key.clone(), window, cx));
        self.api_id_input.update(cx, |s, cx| s.set_value(cfg.api_id.clone(), window, cx));
        self.model_input.update(cx, |s, cx| s.set_value(cfg.model.clone(), window, cx));
        self.base_url_input.update(cx, |s, cx| s.set_value(cfg.base_url.clone(), window, cx));
        self.email_input.update(cx, |s, cx| s.set_value(cfg.email.clone(), window, cx));
        self.timeout_input.update(cx, |s, cx| s.set_value(cfg.timeout_secs.to_string(), window, cx));
        self.proxies_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.workers_input.update(cx, |s, cx| s.set_value(kind.recommended_workers().to_string(), window, cx));
        self.engine_msg = None;
        self.status_text = format!("已切换到 {}（推荐并发 {}）", kind.display_name(), kind.recommended_workers());
        cx.notify();
    }

    fn text_of(&self, state: &Entity<InputState>, cx: &App) -> String {
        state.read(cx).value().to_string()
    }

    /// 从界面控件收集配置。
    pub fn collect_config(&self, cx: &App) -> AppConfig {
        let mut cfg = self.config.clone();
        cfg.engine.kind = self
            .engine_select
            .read(cx)
            .selected_value()
            .and_then(|v| EngineKind::from_display_name(v))
            .unwrap_or(cfg.engine.kind);
        cfg.engine.api_key = self.text_of(&self.api_key_input, cx);
        cfg.engine.api_id = self.text_of(&self.api_id_input, cx);
        cfg.engine.model = self.text_of(&self.model_input, cx);
        cfg.engine.base_url = self.text_of(&self.base_url_input, cx);
        cfg.engine.email = self.text_of(&self.email_input, cx);
        cfg.engine.timeout_secs = self.text_of(&self.timeout_input, cx).trim().parse().unwrap_or(cfg.engine.timeout_secs).clamp(5, 600);
        cfg.engine.proxies = self
            .text_of(&self.proxies_input, cx)
            .split(|c| c == ',' || c == '，' || c == '\n')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        if let Some(label) = self.source_select.read(cx).selected_value() {
            cfg.source_lang = mtool_core::lang::code_from_label(label);
        }
        if let Some(label) = self.target_select.read(cx).selected_value() {
            cfg.target_lang = mtool_core::lang::code_from_label(label);
        }
        cfg.max_workers = self.text_of(&self.workers_input, cx).trim().parse().unwrap_or(cfg.max_workers).clamp(1, 64);
        cfg.max_retry = self.text_of(&self.retry_input, cx).trim().parse().unwrap_or(cfg.max_retry).min(10);
        cfg.chunk_size = self.text_of(&self.chunk_input, cx).trim().parse().unwrap_or(cfg.chunk_size).clamp(50, 20000);
        cfg.batch_size = if self.batch_enabled {
            self.text_of(&self.batch_input, cx).trim().parse().unwrap_or(cfg.batch_size).clamp(2, 100)
        } else {
            1
        };
        cfg.protect_placeholders = self.protect_cb;
        cfg.enable_cache = self.cache_cb;
        cfg.resume = self.resume_cb;

        // 引擎 B
        cfg.dual_enabled = self.dual_cb;
        cfg.engine_b.kind = self
            .engine_b_select
            .read(cx)
            .selected_value()
            .and_then(|v| EngineKind::from_display_name(v))
            .unwrap_or(cfg.engine_b.kind);
        cfg.engine_b.api_key = self.text_of(&self.b_api_key_input, cx);
        cfg.engine_b.api_id = self.text_of(&self.b_api_id_input, cx);
        cfg.engine_b.model = self.text_of(&self.b_model_input, cx);
        cfg.engine_b.base_url = self.text_of(&self.b_base_url_input, cx);
        cfg.engine_b_workers = self.text_of(&self.b_workers_input, cx).trim().parse().unwrap_or(cfg.engine_b_workers).clamp(1, 64);
        cfg.engine_b_batch_size = self.text_of(&self.b_batch_input, cx).trim().parse().unwrap_or(cfg.engine_b_batch_size).clamp(1, 100);

        // 精修
        cfg.refine_enabled = self.refine_cb;
        cfg.refine_llm_base_url = self.text_of(&self.refine_base_input, cx);
        cfg.refine_llm_api_key = self.text_of(&self.refine_key_input, cx);
        cfg.refine_llm_model = self.text_of(&self.refine_model_input, cx);
        cfg.refine_threshold = self.text_of(&self.refine_threshold_input, cx).trim().parse().unwrap_or(cfg.refine_threshold).clamp(0, 100);
        cfg.refine_workers = self.text_of(&self.refine_workers_input, cx).trim().parse().unwrap_or(cfg.refine_workers).clamp(1, 32);
        cfg.refine_batch_chars = self.text_of(&self.refine_batch_chars_input, cx).trim().parse().unwrap_or(cfg.refine_batch_chars).clamp(200, 20000);
        cfg.refine_prompt = self.refine_prompt_input.read(cx).value().to_string();

        // Embedding
        cfg.embed_skip_enabled = self.embed_cb;
        cfg.embed_ollama_url = self.text_of(&self.embed_url_input, cx);
        cfg.embed_model = self.text_of(&self.embed_model_input, cx);
        cfg.embed_threshold = self.text_of(&self.embed_threshold_input, cx).trim().parse::<f32>().unwrap_or(cfg.embed_threshold).clamp(0.0, 1.0);
        // 语义校准
        cfg.semantic_enabled = self.semantic_cb;
        cfg.semantic_ollama_url = self.text_of(&self.semantic_url_input, cx);
        cfg.semantic_model = self.text_of(&self.semantic_model_input, cx);
        cfg.semantic_threshold = self.text_of(&self.semantic_threshold_input, cx).trim().parse::<f32>().unwrap_or(cfg.semantic_threshold).clamp(0.0, 1.0);
        // WebHook
        cfg.webhook_url = self.text_of(&self.webhook_url_input, cx);
        cfg.webhook_type = self.text_of(&self.webhook_type_input, cx).trim().to_lowercase();
        if cfg.webhook_type.is_empty() {
            cfg.webhook_type = "generic".into();
        }
        cfg.dark_mode = self.dark_mode;
        cfg.glossary = self.glossary_input.read(cx).value().to_string();
        cfg.output_suffix = self.text_of(&self.output_suffix_input, cx);
        if cfg.output_suffix.trim().is_empty() {
            cfg.output_suffix = ".translated.json".into();
        }
        cfg
    }

    pub fn save_config(&mut self, cx: &App) {
        let cfg = self.collect_config(cx);
        self.config = cfg.clone();
        match cfg.save() {
            Ok(_) => {
                self.status_text = format!("配置已保存到 {}", AppConfig::config_path().display());
                self.settings_msg = Some(self.status_text.clone());
            }
            Err(e) => {
                self.status_text = format!("保存配置失败: {e}");
                self.settings_msg = Some(self.status_text.clone());
            }
        }
    }

    pub fn choose_file(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 MTool 译文 JSON".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |app, cx| {
                        let text = path.display().to_string();
                        // 需要 Window 才能 set_value，这里通过更新字段后由 render 时同步一次
                        app.pending_path = Some(text);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn refresh_file_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.text_of(&self.input_path, cx);
        if path.trim().is_empty() {
            self.file_summary = None;
            self.doc_summary = None;
            cx.notify();
            return;
        }
        match MtoolDocument::load(path.trim()) {
            Ok(doc) => {
                let summary = doc.summary();
                let skip_engine = if doc.unity_mode { "Unity" } else { "标准" };
                let pending = self.collect_config(cx);
                let est_cost = estimate_token_cost(
                    summary.chars,
                    ((summary.pending.max(1) as f64) / pending.batch_size.max(1) as f64).ceil() as usize,
                    model_price(&pending.engine.model),
                );
                self.file_summary = Some(format!(
                    "共 {} 条 · 已译 {} · 待译 {} · 跳过 {} · {} 字符 · 跳过模式: {} · 预估费用 ¥{:.4}",
                    summary.total, summary.translated, summary.pending, summary.skipped, summary.chars, skip_engine, est_cost
                ));
                self.doc_summary = Some(summary);
                let _ = window;
            }
            Err(e) => {
                self.file_summary = Some(format!("读取失败: {}", e.message));
                self.doc_summary = None;
            }
        }
        cx.notify();
    }

    pub fn start_translation(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.job_running {
            return;
        }
        let cfg = self.collect_config(cx);
        let input = self.text_of(&self.input_path, cx);
        if input.trim().is_empty() {
            self.push_log(LogLevel::Error, "请先选择输入文件".to_string());
            cx.notify();
            return;
        }
        if let Some(err) = cfg.engine.validate() {
            self.push_log(LogLevel::Error, err);
            self.status_text = "引擎配置不完整".into();
            cx.notify();
            return;
        }
        let input_path = PathBuf::from(input.trim());
        if !input_path.exists() {
            self.push_log(LogLevel::Error, format!("输入文件不存在: {}", input_path.display()));
            cx.notify();
            return;
        }
        let suffix = cfg.output_suffix.clone();
        let output_path = {
            let mut p = input_path.clone();
            let file_name = input_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "output.json".into());
            let stem = file_name.trim_end_matches(".json");
            p.set_file_name(format!("{stem}{suffix}"));
            p
        };
        let progress_path = {
            let mut p = input_path.clone();
            if let Some(stem) = input_path.file_stem().and_then(|s| s.to_str()) {
                p.set_file_name(format!("{stem}.progress.json"));
            } else {
                p.set_file_name("trans_progress.json");
            }
            p
        };
        let cache_path = AppConfig::cache_path();

        // 保存当前配置
        self.config = cfg.clone();
        let _ = cfg.save();

        let options = JobOptions {
            config: cfg,
            input_path,
            output_path,
            progress_path,
            cache_path,
        };
        let (control, mut rx) = spawn_job(&self.rt, options);
        self.job = Some(control);
        self.job_running = true;
        self.last_job_failed = false;
        self.summary = None;
        self.progress = ProgressSnapshot::default();
        self.status_text = "翻译中...".into();
        self.push_log(LogLevel::Info, "任务已启动".to_string());

        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.recv().await {
                let result = this.update(cx, |app, cx| {
                    app.handle_job_event(event, cx);
                    cx.notify();
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub fn handle_job_event(&mut self, event: JobEvent, _cx: &mut Context<Self>) {
        match event {
            JobEvent::Log(level, msg) => self.push_log(level, msg),
            JobEvent::Started { total, pending, skipped } => {
                self.progress = ProgressSnapshot {
                    total: pending,
                    skipped,
                    ..Default::default()
                };
                self.status_text = format!("共 {total} 条，待翻译 {pending} 条，跳过 {skipped} 条");
            }
            JobEvent::Phase { name, detail } => {
                let label = match name {
                    "embed" => "Embedding 免翻扫描",
                    "refine" => "LLM 精修",
                    "semantic" => "语义校准",
                    "warmup" => "缓存预热",
                    _ => "翻译",
                };
                self.status_text = format!("{label}：{detail}");
            }
            JobEvent::RefineProgress { done, total, refined, failed } => {
                self.status_text = format!("精修 {done}/{total}：采纳 {refined}，未采纳/失败 {failed}");
            }
            JobEvent::Progress(snapshot) => {
                self.progress = snapshot;
            }
            JobEvent::SemanticScan { checked, precheck_pass, issues } => {
                self.semantic_msg = Some(format!(
                    "自动语义校准：检查 {} 条（汉字预检通过 {} 条），发现疑似误译 {} 条",
                    checked, precheck_pass, issues.len()
                ));
                self.semantic_issues = issues;
                self.status_text = self.semantic_msg.clone().unwrap_or_default();
            }
            JobEvent::Finished(summary) => {
                self.job_running = false;
                self.last_job_failed = false;
                self.job = None;
                let cancelled = summary.output_path.is_empty();
                if !cancelled && summary.failed == 0 {
                    self.progress.done = self.progress.total;
                }
                self.status_text = if cancelled {
                    format!("已停止：成功 {}，失败 {}，跳过 {}，用时 {:.1}s", summary.success, summary.failed, summary.skipped, summary.elapsed_ms as f64 / 1000.0)
                } else {
                    format!(
                        "完成：成功 {}，失败 {}，跳过 {}，缓存命中 {}，免翻 {}，精修 {}，语义疑似 {}，用时 {:.1}s",
                        summary.success, summary.failed, summary.skipped, summary.cache_hits,
                        summary.embed_skipped, summary.refined, summary.semantic_issues, summary.elapsed_ms as f64 / 1000.0
                    )
                };
                let msg = self.status_text.clone();
                self.push_log(if summary.failed > 0 { LogLevel::Warn } else { LogLevel::Success }, msg);
                self.summary = Some(summary);
            }
            JobEvent::Failed(msg) => {
                self.job_running = false;
                self.last_job_failed = true;
                self.job = None;
                self.status_text = msg.clone();
                self.push_log(LogLevel::Error, msg);
            }
        }
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            if job.is_paused() {
                job.resume();
                self.status_text = "已继续".into();
                self.push_log(LogLevel::Info, "已继续翻译".into());
            } else {
                job.pause();
                self.status_text = "已暂停".into();
                self.push_log(LogLevel::Warn, "已暂停，点击「继续」恢复".into());
            }
            cx.notify();
        }
    }

    pub fn stop_translation(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            job.cancel();
            self.status_text = "正在停止...".into();
            self.push_log(LogLevel::Warn, "收到停止请求，正在保存进度...".into());
            cx.notify();
        }
    }

    /// 质量检测：读取输入文件，运行「翻译不全/残留/占位符丢失」等问题扫描。
    pub fn run_quality_check(&mut self, cx: &mut Context<Self>) {
        let path = self.text_of(&self.input_path, cx);
        if path.trim().is_empty() {
            self.quality_msg = Some("请先在工作台选择输入文件".into());
            self.quality_issues.clear();
            cx.notify();
            return;
        }
        match MtoolDocument::load(path.trim()) {
            Ok(doc) => {
                let issues = doc.detect_issues(&self.config.target_lang);
                let sum = doc.summary();
                self.quality_msg = Some(format!(
                    "共 {} 条：已译 {}，待译 {}，跳过 {}；发现问题 {} 条",
                    sum.total, sum.translated, sum.pending, sum.skipped, issues.len()
                ));
                self.quality_issues = issues;
            }
            Err(e) => {
                self.quality_msg = Some(format!("读取失败: {}", e.message));
                self.quality_issues.clear();
            }
        }
        cx.notify();
    }

    /// 语义校准扫描：对当前输入文件中已翻译的条目计算汉字预检 + Embedding 相似度，列出疑似误译/未译。
    pub fn run_semantic_scan(&mut self, cx: &mut Context<Self>) {
        if self.semantic_running {
            return;
        }
        let path = self.text_of(&self.input_path, cx);
        if path.trim().is_empty() {
            self.semantic_msg = Some("请先在工作台选择输入文件".into());
            self.semantic_issues.clear();
            cx.notify();
            return;
        }
        let doc = match MtoolDocument::load(path.trim()) {
            Ok(d) => d,
            Err(e) => {
                self.semantic_msg = Some(format!("读取失败: {}", e.message));
                self.semantic_issues.clear();
                cx.notify();
                return;
            }
        };
        let items: Vec<(String, String)> = doc
            .entries
            .into_iter()
            .filter(|(s, t)| !t.trim().is_empty() && t.trim() != s.trim())
            .collect();
        if items.is_empty() {
            self.semantic_msg = Some("当前文件中没有已翻译条目，无法进行语义校准".into());
            self.semantic_issues.clear();
            cx.notify();
            return;
        }
        let cfg = self.collect_config(cx);
        let url = cfg.semantic_ollama_url.trim().to_string();
        let model = cfg.semantic_model.trim().to_string();
        if url.is_empty() || model.is_empty() {
            self.semantic_msg = Some("请先在设置页填写语义校准的 Ollama 地址与 Embedding 模型".into());
            cx.notify();
            return;
        }
        let threshold = cfg.semantic_threshold.clamp(0.0, 1.0);
        self.semantic_running = true;
        self.semantic_msg = Some(format!("语义校准扫描中…（{} 条已译条目，阈值 {:.2}）", items.len(), threshold));
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let scorer = SemanticScorer::new(&url, &model);
            let result = scan_semantic_issues(&items, &scorer, threshold, None).await;
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.semantic_running = false;
                    app.semantic_msg = Some(format!(
                        "语义校准完成：检查 {} 条（汉字预检通过 {} 条），发现疑似误译/未译 {} 条（相似度区间 0.40~{:.2}）",
                        result.checked, result.precheck_pass, result.issues.len(), threshold
                    ));
                    app.semantic_issues = result.issues;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 手动缓存预热：Ollama 预加载模型；OpenAI 兼容引擎（DeepSeek/TokenHub）预热 Prompt Cache。
    pub fn warmup_prompt_cache(&mut self, cx: &mut Context<Self>) {
        let cfg = self.collect_config(cx);
        if let Some(err) = cfg.engine.validate() {
            self.push_log(LogLevel::Error, err.clone());
            self.engine_msg = Some(format!("缓存预热失败：{err}"));
            cx.notify();
            return;
        }
        let engine_cfg = cfg.engine.clone();
        let source = cfg.source_lang.clone();
        let target = cfg.target_lang.clone();
        let kind = engine_cfg.kind;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();
        self.engine_msg = Some(format!("正在缓存预热（{}）...", kind.display_name()));
        self.push_log(LogLevel::Info, format!("开始缓存预热（{}）...", kind.display_name()));
        self.rt.spawn(async move {
            let translator = create_translator(&engine_cfg);
            let result = if kind == EngineKind::Ollama {
                match translator.warmup().await {
                    Ok(()) => Ok("Ollama 模型已预热（keep_alive 5m）".to_string()),
                    Err(e) => Err(format!("Ollama 预热失败：{e}")),
                }
            } else {
                let (ok, msg) = translator.warmup_cache(&source, &target).await;
                if msg.trim().is_empty() && !ok {
                    Ok("当前引擎无需 Prompt Cache 预热（仅 DeepSeek / TokenHub 支持）".to_string())
                } else if ok {
                    Ok(msg)
                } else if msg.contains("不支持") || msg.contains("无需") || msg.contains("跳过") {
                    Ok(format!("已跳过：{msg}"))
                } else {
                    Err(msg)
                }
            };
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            if let Some(result) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    match result {
                        Ok(msg) if msg.starts_with("已跳过：") => {
                            let full = format!("缓存预热已跳过：{}", msg.trim_start_matches("已跳过："));
                            app.engine_msg = Some(full);
                            app.push_log(LogLevel::Info, format!("缓存预热：{msg}"));
                        }
                        Ok(msg) => {
                            let full = format!("缓存预热成功：{msg}");
                            app.engine_msg = Some(full);
                            app.push_log(LogLevel::Success, format!("缓存预热：{msg}"));
                        }
                        Err(msg) => {
                            let full = format!("缓存预热失败：{msg}");
                            app.engine_msg = Some(full);
                            app.push_log(LogLevel::Warn, format!("缓存预热：{msg}"));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 检查 GitHub Releases 更新。
    pub fn check_update(&mut self, cx: &mut Context<Self>) {
        self.update_msg = Some(format!("正在检查更新（当前 v{APP_VERSION}）..."));
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let res = check_latest_release(DEFAULT_UPDATE_REPO, APP_VERSION).await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    match res {
                        Ok(info) => {
                            if info.newer {
                                app.update_msg = Some(format!(
                                    "发现新版本 v{}（当前 v{}，发布 {}）：\n{}",
                                    info.latest, info.current, info.published_at, info.notes
                                ));
                                app.update_url = if info.html_url.is_empty() { None } else { Some(info.html_url.clone()) };
                            } else {
                                app.update_msg = Some(format!("当前已是最新版本 v{}（GitHub 最新 v{}）", info.current, info.latest));
                                app.update_url = if info.html_url.is_empty() { None } else { Some(info.html_url.clone()) };
                            }
                            app.push_log(LogLevel::Info, app.update_msg.clone().unwrap_or_default());
                        }
                        Err(e) => {
                            app.update_msg = Some(format!("检查更新失败：{e}"));
                            app.push_log(LogLevel::Warn, app.update_msg.clone().unwrap_or_default());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn open_update_page(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.update_url.clone() {
            if let Err(e) = open_url(&url) {
                self.update_msg = Some(e);
                cx.notify();
            }
        }
    }

    pub fn refresh_plugins(&mut self, cx: &mut Context<Self>) {
        let dir = plugin_dir();
        self.plugin_infos = discover_plugins(&dir);
        let native = self.plugin_infos.iter().filter(|p| !p.legacy_python).count();
        let legacy = self.plugin_infos.len() - native;
        self.plugin_msg = Some(format!(
            "插件目录：{} — 已发现原生命令插件 {} 个，旧版 Python 插件 {} 个",
            dir.display(), native, legacy
        ));
        cx.notify();
    }

    /// 导出脱敏配置（API Key 替换为 ***）。
    pub fn export_config(&mut self, cx: &mut Context<Self>) {
        let cfg = self.collect_config(cx);
        self.config = cfg.clone();
        let json = match cfg.export_sanitized() {
            Ok(j) => j,
            Err(e) => {
                self.settings_msg = Some(e);
                cx.notify();
                return;
            }
        };
        let dir = AppConfig::config_dir();
        let _ = std::fs::create_dir_all(&dir);
        let rx = cx.prompt_for_new_path(&dir, Some("mtool-config.export.json"));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let result = std::fs::write(&path, json).map_err(|e| e.to_string());
                let _ = this.update(cx, |app, cx| {
                    app.settings_msg = Some(match result {
                        Ok(_) => format!("配置已导出（已脱敏）：{}", path.display()),
                        Err(e) => format!("导出配置失败：{e}"),
                    });
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 选择要导入的配置 JSON 文件（解析后由 render 应用到界面）。
    pub fn choose_import_config(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择要导入的配置文件（JSON）".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    let _ = this.update(cx, |app, cx| {
                        match app.config.clone().import_json(&text) {
                            Ok(cfg) => {
                                let _ = cfg.save();
                                app.pending_import = Some(cfg);
                                app.settings_msg = Some(format!("已读取配置：{}，正在应用...", path.display()));
                            }
                            Err(e) => app.settings_msg = Some(format!("导入失败：{e}")),
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// 把导入的配置应用到所有界面控件。
    pub fn apply_config_to_ui(&mut self, window: &mut Window, cfg: AppConfig, cx: &mut Context<Self>) {
        self.config = cfg.clone();
        self.protect_cb = cfg.protect_placeholders;
        self.cache_cb = cfg.enable_cache;
        self.resume_cb = cfg.resume;
        self.batch_enabled = cfg.batch_size > 1;
        self.dual_cb = cfg.dual_enabled;
        self.refine_cb = cfg.refine_enabled;
        self.embed_cb = cfg.embed_skip_enabled;
        self.semantic_cb = cfg.semantic_enabled;
        self.dark_mode = cfg.dark_mode;
        Theme::change(if cfg.dark_mode { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
        macro_rules! set_input {
            ($state:expr, $value:expr) => {
                $state.update(cx, |st, cx| st.set_value($value, window, cx));
            };
        }
        let cur_path = self.input_path.read(cx).value().to_string();
        set_input!(&self.input_path, cur_path);
        set_input!(&self.workers_input, cfg.max_workers.to_string());
        set_input!(&self.retry_input, cfg.max_retry.to_string());
        set_input!(&self.chunk_input, cfg.chunk_size.to_string());
        set_input!(&self.batch_input, cfg.batch_size.to_string());
        set_input!(&self.api_key_input, cfg.engine.api_key.clone());
        set_input!(&self.api_id_input, cfg.engine.api_id.clone());
        set_input!(&self.model_input, cfg.engine.model.clone());
        set_input!(&self.base_url_input, cfg.engine.base_url.clone());
        set_input!(&self.email_input, cfg.engine.email.clone());
        set_input!(&self.timeout_input, cfg.engine.timeout_secs.to_string());
        set_input!(&self.proxies_input, cfg.engine.proxies.join(", "));
        set_input!(&self.b_api_key_input, cfg.engine_b.api_key.clone());
        set_input!(&self.b_api_id_input, cfg.engine_b.api_id.clone());
        set_input!(&self.b_model_input, cfg.engine_b.model.clone());
        set_input!(&self.b_base_url_input, cfg.engine_b.base_url.clone());
        set_input!(&self.b_workers_input, cfg.engine_b_workers.to_string());
        set_input!(&self.b_batch_input, cfg.engine_b_batch_size.to_string());
        set_input!(&self.refine_base_input, cfg.refine_llm_base_url.clone());
        set_input!(&self.refine_key_input, cfg.refine_llm_api_key.clone());
        set_input!(&self.refine_model_input, cfg.refine_llm_model.clone());
        set_input!(&self.refine_threshold_input, cfg.refine_threshold.to_string());
        set_input!(&self.refine_workers_input, cfg.refine_workers.to_string());
        set_input!(&self.refine_batch_chars_input, cfg.refine_batch_chars.to_string());
        self.refine_prompt_input.update(cx, |s, cx| s.set_value(cfg.refine_prompt.clone(), window, cx));
        set_input!(&self.embed_url_input, cfg.embed_ollama_url.clone());
        set_input!(&self.embed_model_input, cfg.embed_model.clone());
        set_input!(&self.embed_threshold_input, format!("{:.2}", cfg.embed_threshold));
        set_input!(&self.semantic_url_input, cfg.semantic_ollama_url.clone());
        set_input!(&self.semantic_model_input, cfg.semantic_model.clone());
        set_input!(&self.semantic_threshold_input, format!("{:.2}", cfg.semantic_threshold));
        set_input!(&self.webhook_url_input, cfg.webhook_url.clone());
        set_input!(&self.webhook_type_input, cfg.webhook_type.clone());
        set_input!(&self.output_suffix_input, cfg.output_suffix.clone());
        self.glossary_input.update(cx, |s, cx| s.set_value(cfg.glossary.clone(), window, cx));
        let src_label = mtool_core::lang::label_from_code(&cfg.source_lang);
        let tgt_label = mtool_core::lang::label_from_code(&cfg.target_lang);
        self.source_select.update(cx, |s, cx| s.set_selected_value(&src_label, window, cx));
        self.target_select.update(cx, |s, cx| s.set_selected_value(&tgt_label, window, cx));
        let eng_label = cfg.engine.kind.display_name().to_string();
        self.engine_select.update(cx, |s, cx| s.set_selected_value(&eng_label, window, cx));
        let eng_b_label = cfg.engine_b.kind.display_name().to_string();
        self.engine_b_select.update(cx, |s, cx| s.set_selected_value(&eng_b_label, window, cx));
        self.settings_msg = Some(format!("配置已导入并保存（v{APP_VERSION}）"));
        self.pending_import = None;
        cx.notify();
    }

    // ==================== 工具箱（Rust 原生插件） ====================

    pub fn choose_tool_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择游戏根目录".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |app, cx| {
                        app.pending_tool_dir = Some(path.display().to_string());
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn choose_tool_translation(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择译文 JSON 文件".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |app, cx| {
                        app.pending_tool_trans = Some(path.display().to_string());
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn tool_root(&self, cx: &App) -> Result<PathBuf, String> {
        let raw = self.tool_dir_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return Err("请先填写或选择游戏目录".into());
        }
        let p = PathBuf::from(&raw);
        if !p.is_dir() {
            return Err(format!("游戏目录不存在：{}", p.display()));
        }
        Ok(p)
    }

    fn tool_translation(&self, cx: &App) -> Result<Option<PathBuf>, String> {
        let raw = self.tool_trans_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        let p = PathBuf::from(&raw);
        if !p.is_file() {
            return Err(format!("译文 JSON 不存在：{}", p.display()));
        }
        Ok(Some(p))
    }

    fn run_tool_task<F>(&mut self, title: &str, work: F, cx: &mut Context<Self>)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        if self.tool_running {
            return;
        }
        let title = title.to_string();
        self.tool_running = true;
        self.tool_msg = Some(format!("正在{title}..."));
        self.tool_logs = vec![format!("[开始] {title}")];
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.rt.spawn(async move {
            let result = tokio::task::spawn_blocking(work)
                .await
                .unwrap_or_else(|e| Err(format!("后台任务异常：{e}")));
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("后台任务已中断".to_string()));
            let title_for_ui = title.clone();
            let _ = this.update(cx, |app, cx| {
                app.tool_running = false;
                match result {
                    Ok(msg) => {
                        app.tool_msg = Some(format!("{title_for_ui}完成"));
                        for line in msg.lines() {
                            app.tool_logs.push(line.to_string());
                        }
                        app.push_log(LogLevel::Success, format!("工具箱 · {title_for_ui}完成"));
                    }
                    Err(e) => {
                        app.tool_msg = Some(format!("{title_for_ui}失败：{e}"));
                        app.tool_logs.push(format!("[错误] {e}"));
                        app.push_log(LogLevel::Warn, format!("工具箱 · {title_for_ui}失败：{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn tool_detect(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("识别游戏引擎", move || {
            let mut lines = Vec::new();
            match mtool_plugins::extract::detect_engine(&root) {
                Some((name, kind)) => lines.push(format!("提取器识别：{name}（{kind}）")),
                None => lines.push("提取器识别：未识别到 Unity / RPG Maker MV/MZ".to_string()),
            }
            let cands = mtool_plugins::localize::autodetect(&root);
            if cands.is_empty() {
                lines.push("万能本地化自动检测：无候选引擎".to_string());
            } else {
                for c in cands.iter().take(5) {
                    lines.push(format!("万能本地化候选：{}（{:.0}%）— {}", c.engine, c.score * 100.0, c.reasons.join("；")));
                }
            }
            Ok(lines.join("\n"))
        }, cx);
    }

    pub fn tool_extract_text(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("提取游戏文本", move || {
            let out = root.join("_mtool_output").join("extracted.json");
            let (ex, path) = mtool_plugins::extract::extract_to_file(&root, &out, &Default::default(), None)?;
            let mut lines = vec![
                format!("引擎：{}", ex.engine),
                format!("提取行数：{}", ex.lines.len()),
                format!("扫描文件：{}", ex.stat.files_scanned),
                format!("输出文件：{}", path.display()),
            ];
            if !ex.stat.errors.is_empty() {
                lines.push(format!("警告：{} 条（{}）", ex.stat.errors.len(), ex.stat.errors.iter().take(3).cloned().collect::<Vec<_>>().join("；")));
            }
            Ok(lines.join("\n"))
        }, cx);
    }

    pub fn tool_universal_extract(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("万能本地化提取", move || {
            let opts = mtool_plugins::localize::LocalizeOptions::default();
            let outcome = mtool_plugins::localize::extract(&root, "auto", &opts)?;
            let out_dir = root.join("_mtool_output");
            std::fs::create_dir_all(&out_dir).map_err(|e| format!("创建输出目录失败：{e}"))?;
            let out = out_dir.join("universal_template.json");
            let content = serde_json::to_string_pretty(&serde_json::Value::Object(outcome.entries.clone()))
                .map_err(|e| e.to_string())?;
            std::fs::write(&out, content).map_err(|e| format!("写入模板失败：{e}"))?;
            Ok(format!(
                "引擎：{}\n条目数：{}\n扫描文件：{}\n输出模板：{}\n提示：翻译该 JSON 后点击「万能写回」",
                outcome.engine,
                outcome.entries.len(),
                outcome.files,
                out.display()
            ))
        }, cx);
    }

    pub fn tool_embed_rpgmaker(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        let trans = match self.tool_translation(cx) {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.tool_msg = Some("请选择翻译后的 MTool JSON 文件".into());
                cx.notify();
                return;
            }
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("RPG Maker 内嵌汉化", move || {
            let dict = mtool_plugins::embed::load_trans_dict(&trans, true)?;
            let matches = mtool_plugins::embed::scan_rpgmaker(&root, &dict)?;
            if matches.is_empty() {
                return Ok("没有找到可写回匹配的 RPG Maker JSON 文本".to_string());
            }
            let (files, total) = mtool_plugins::embed::embed_rpgmaker_all(&root, &dict, &matches)?;
            Ok(format!(
                "备份目录：{}\n写回文件：{}\n替换条目：{}",
                root.join(mtool_plugins::embed::BACKUP_DIR).display(),
                files,
                total
            ))
        }, cx);
    }

    pub fn tool_restore_rpgmaker(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("恢复 RPG Maker 备份", move || {
            let n = mtool_plugins::embed::restore_rpgmaker(&root)?;
            Ok(if n == 0 {
                "未找到 _data_backup 备份，无需恢复".to_string()
            } else {
                format!("已恢复原始文件：{n} 个")
            })
        }, cx);
    }

    pub fn tool_xunity_deploy(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        let trans = match self.tool_translation(cx) {
            Ok(t) => t,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("部署 XUnity 并注入汉化", move || {
            let tpl = mtool_plugins::embed::find_xunity_template(None)
                .ok_or_else(|| "未找到 xunity_template 模板目录".to_string())?;
            let mut logs: Vec<String> = vec![format!("模板目录：{}", tpl.display())];
            let ok = mtool_plugins::embed::deploy_inject_launch(
                &root,
                trans.as_deref(),
                &tpl,
                false,
                &mut |s| logs.push(s.to_string()),
            );
            if ok {
                Ok(logs.join("\n"))
            } else {
                Err(logs.join(" | "))
            }
        }, cx);
    }

    pub fn tool_launch_game(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("启动游戏", move || {
            let mut logs = Vec::new();
            if mtool_plugins::embed::launch_game(&root, &mut |s| logs.push(s.to_string())) {
                Ok(logs.join("\n"))
            } else {
                Err(logs.join(" | "))
            }
        }, cx);
    }

    pub fn tool_universal_inject(&mut self, cx: &mut Context<Self>) {
        let root = match self.tool_root(cx) {
            Ok(r) => r,
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        let trans = match self.tool_translation(cx) {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.tool_msg = Some("请选择译文 JSON 文件".into());
                cx.notify();
                return;
            }
            Err(e) => {
                self.tool_msg = Some(e);
                cx.notify();
                return;
            }
        };
        self.run_tool_task("万能本地化写回", move || {
            let out_dir = root.join("_mtool_output").join("localized");
            let opts = mtool_plugins::localize::LocalizeOptions::default();
            let outcome = mtool_plugins::localize::inject(&root, "auto", &trans, Some(&out_dir), &opts)?;
            let mut lines = vec![
                format!("引擎：{}", outcome.engine),
                format!("输出目录：{}", outcome.out_dir),
                format!("处理文件：{}", outcome.files),
                format!("替换条目：{}", outcome.replaced),
            ];
            if let Some(n) = outcome.dll_replaced {
                lines.push(format!("DLL #US 原位覆写：{n}"));
            }
            if let Some(n) = outcome.blob_replaced {
                lines.push(format!("资源前缀原位覆写：{n}"));
            }
            if let Some(n) = outcome.text_replaced {
                lines.push(format!("文本文件回写：{n}"));
            }
            if !outcome.errors.is_empty() {
                lines.push(format!("警告：{} 条（{}）", outcome.errors.len(), outcome.errors.iter().take(3).cloned().collect::<Vec<_>>().join("；")));
            }
            Ok(lines.join("\n"))
        }, cx);
    }

    pub fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.logs.clear();
        cx.notify();
    }

    /// 写入系统剪贴板，并在状态行给出反馈。
    pub fn copy_to_clipboard(&mut self, text: String, label: &str, cx: &mut Context<Self>) {
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.status_text = format!("已复制{label}到剪贴板");
        cx.notify();
    }

    /// 复制上次任务摘要（对应「复制译文」类关键操作，按钮常驻可见）。
    pub fn copy_summary(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.summary.clone() else {
            return;
        };
        let output = if s.output_path.is_empty() {
            "（已停止，未写出）".to_string()
        } else {
            s.output_path.clone()
        };
        let text = format!(
            "成功 {} · 失败 {} · 跳过 {} · 缓存 {} · 免翻 {} · 精修 {}\n语义疑似 {} · Prompt Cache {:.1}% · 预估 ¥{:.4}\n输出：{}",
            s.success,
            s.failed,
            s.skipped,
            s.cache_hits,
            s.embed_skipped,
            s.refined,
            s.semantic_issues,
            s.prompt_cache.hit_rate() * 100.0,
            s.cost_estimate,
            output
        );
        self.copy_to_clipboard(text, "任务摘要", cx);
    }

    /// 复制全部运行日志。
    pub fn copy_logs(&mut self, cx: &mut Context<Self>) {
        let text = self
            .logs
            .iter()
            .map(|(_, line)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        self.copy_to_clipboard(text, "运行日志", cx);
    }

    pub fn push_log(&mut self, level: LogLevel, msg: String) {
        let ts = chrono::Local::now().format("%H:%M:%S");
        self.logs.push((level, format!("[{ts}] {msg}")));
        if self.logs.len() > 2000 {
            let overflow = self.logs.len() - 2000;
            self.logs.drain(0..overflow);
        }
        self.log_scroll.scroll_to_bottom();
    }

    pub fn set_dark_mode(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = dark;
        self.config.dark_mode = dark;
        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
        let _ = self.config.save();
        self.status_text = if dark { "已切换为深色模式".into() } else { "已切换为浅色模式".into() };
        cx.notify();
    }

    pub fn test_connection(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let mut cfg = self.collect_config(cx);
        if let Some(err) = cfg.engine.validate() {
            self.push_log(LogLevel::Error, err.clone());
            self.engine_msg = Some(format!("连接失败：{err}"));
            cx.notify();
            return;
        }
        if cfg.engine.timeout_secs < 15 {
            cfg.engine.timeout_secs = 15;
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.test_rx = Some(rx);
        self.engine_msg = Some(format!("正在测试 {} 连接...", cfg.engine.kind.display_name()));
        self.push_log(LogLevel::Info, format!("正在测试 {} 连接...", cfg.engine.kind.display_name()));
        let target = cfg.target_lang.clone();
        self.rt.spawn(async move {
            let translator: std::sync::Arc<dyn Translator> = create_translator(&cfg.engine);
            let req = SingleRequest {
                text: "Hello, world!",
                source: "en",
                target: &target,
                context: &[],
                glossary: None,
            };
            let result = match tokio::time::timeout(Duration::from_secs(20), translator.translate(req)).await {
                Ok(Ok(text)) => Ok(text),
                Ok(Err(e)) => Err(e.message),
                Err(_) => Err("测试超时（20 秒）".to_string()),
            };
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let Some(mut rx) = this.update(cx, |app, _| app.test_rx.take()).ok().flatten() else {
                return;
            };
            if let Some(result) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    match result {
                        Ok(text) => {
                            let msg = format!("连接成功，测试译文：{text}");
                            app.engine_msg = Some(msg.clone());
                            app.push_log(LogLevel::Success, msg);
                        }
                        Err(err) => {
                            let msg = format!("连接失败：{err}");
                            app.engine_msg = Some(msg.clone());
                            app.push_log(LogLevel::Error, msg);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}


