//! 页面渲染：工作台、引擎配置、术语表、质量检测、设置。
//!
//! 视觉规范：中性浅/深表面 + 单一靛蓝强调色；卡片 12px 圆角、内嵌面板浅底；
//! 工作台采用「左配置 + 右任务/日志」双栏布局，减少编号标题带来的噪音。

use crate::app::{page_icon_text, page_title, Page, TranslatorApp};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::*;
use mtool_app::runner::LogLevel;

#[derive(Clone, Copy)]
struct Colors {
    bg: Hsla,
    sidebar: Hsla,
    panel: Hsla,
    panel_alt: Hsla,
    border: Hsla,
    text: Hsla,
    muted: Hsla,
    faint: Hsla,
    accent: Hsla,
    accent_soft: Hsla,
    success: Hsla,
    warn: Hsla,
    error: Hsla,
}

fn palette(dark: bool) -> Colors {
    if dark {
        Colors {
            bg: rgb(0x0b0e14).into(),
            sidebar: rgb(0x0f131b).into(),
            panel: rgb(0x121722).into(),
            panel_alt: rgb(0x171d2a).into(),
            border: rgb(0x232b3a).into(),
            text: rgb(0xe5e7eb).into(),
            muted: rgb(0x94a3b8).into(),
            faint: rgb(0x64748b).into(),
            accent: rgb(0x818cf8).into(),
            accent_soft: rgb(0x1e2340).into(),
            success: rgb(0x34d399).into(),
            warn: rgb(0xfbbf24).into(),
            error: rgb(0xf87171).into(),
        }
    } else {
        Colors {
            bg: rgb(0xf5f6f8).into(),
            sidebar: rgb(0xffffff).into(),
            panel: rgb(0xffffff).into(),
            panel_alt: rgb(0xf7f8fa).into(),
            border: rgb(0xe5e7eb).into(),
            text: rgb(0x111827).into(),
            muted: rgb(0x6b7280).into(),
            faint: rgb(0x9ca3af).into(),
            accent: rgb(0x4f46e5).into(),
            accent_soft: rgb(0xeef2ff).into(),
            success: rgb(0x059669).into(),
            warn: rgb(0xb45309).into(),
            error: rgb(0xdc2626).into(),
        }
    }
}

fn page_subtitle(page: Page) -> &'static str {
    match page {
        Page::Workbench => "导入 MTool JSON，配置翻译流程并查看实时进度",
        Page::Engine => "管理翻译引擎、凭据与连接参数",
        Page::Glossary => "维护术语对照，翻译时自动注入相关条目",
        Page::Quality => "扫描译文质量问题，并进行语义校准",
        Page::Settings => "外观、语义校准、通知、插件与更新",
    }
}

fn card(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .rounded(px(12.))
        .border_1()
        .border_color(c.border)
        .bg(c.panel)
}

fn card_title(text: impl Into<SharedString>, c: Colors) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c.text)
        .child(text.into())
}

fn card_header(title: &'static str, subtitle: Option<&'static str>, c: Colors) -> Div {
    let mut col = div().flex().flex_col().gap_1().child(card_title(title, c));
    if let Some(s) = subtitle {
        col = col.child(div().text_size(px(12.)).text_color(c.muted).child(s));
    }
    col
}

fn hint(text: impl Into<SharedString>, c: Colors) -> impl IntoElement {
    div().text_size(px(12.)).text_color(c.muted).child(text.into())
}

fn divider(c: Colors) -> Div {
    div().h(px(1.)).w_full().bg(c.border)
}

fn inset(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(8.))
        .bg(c.panel_alt)
        .border_1()
        .border_color(c.border)
}

fn field(label: impl Into<SharedString>, input: impl IntoElement, c: Colors) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_1()
        .min_w_0()
        .child(div().text_size(px(12.)).text_color(c.muted).child(label.into()))
        .child(input)
}

fn col_field(label: impl Into<SharedString>, input: impl IntoElement, width: f32, c: Colors) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(width))
        .flex_shrink_0()
        .child(div().text_size(px(12.)).text_color(c.muted).child(label.into()))
        .child(input)
}

fn stat_tile(label: &'static str, value: String, value_color: Hsla, c: Colors) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(132.))
        .p_3()
        .rounded(px(8.))
        .bg(c.panel_alt)
        .border_1()
        .border_color(c.border)
        .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(value_color).child(value))
        .child(div().text_size(px(11.)).text_color(c.faint).child(label))
}

fn badge(text: impl Into<SharedString>, fg: Hsla, bg: Hsla, c: Colors) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded(px(999.))
        .bg(bg)
        .border_1()
        .border_color(c.border)
        .text_size(px(11.))
        .text_color(fg)
        .child(text.into())
}

fn badge_el(child: impl IntoElement, fg: Hsla, bg: Hsla, c: Colors) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded(px(999.))
        .bg(bg)
        .border_1()
        .border_color(c.border)
        .text_size(px(11.))
        .text_color(fg)
        .child(child)
}

fn dot(color: Hsla) -> Div {
    div().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(color).flex_shrink_0()
}

fn kv_row(label: &'static str, value: String, c: Colors) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .gap_3()
        .items_start()
        .child(div().w(px(76.)).flex_shrink_0().text_size(px(12.)).text_color(c.faint).child(label))
        .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(c.text).child(value))
}

impl Render for TranslatorApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 处理延后动作（需要 Window 的操作不能放在订阅回调里）
        if let Some(path) = self.pending_path.take() {
            self.input_path.update(cx, |s, cx| s.set_value(path, window, cx));
            self.refresh_file_summary(window, cx);
        }
        if let Some(kind) = self.pending_engine.take() {
            self.switch_engine(kind, window, cx);
        }
        if let Some(kind) = self.pending_engine_b.take() {
            self.switch_engine_b(kind, window, cx);
        }
        if let Some(plugin_id) = self.pending_plugin.take() {
            self.switch_engine_plugin(&plugin_id, window, cx);
        }
        if let Some(cfg) = self.pending_import.take() {
            self.apply_config_to_ui(window, cfg, cx);
        }

        let c = palette(self.dark_mode);
        let page = self.page;

        let body: AnyElement = match page {
            Page::Workbench => self.render_workbench(c, cx).into_any_element(),
            Page::Engine => self.render_engine(c, cx).into_any_element(),
            Page::Glossary => self.render_glossary(c, cx).into_any_element(),
            Page::Quality => self.render_quality(c, cx).into_any_element(),
            Page::Settings => self.render_settings(window, c, cx).into_any_element(),
        };

        let (state_label, state_color) = if self.job_running {
            ("运行中", c.accent)
        } else if self.summary.is_some() {
            ("已完成", c.success)
        } else {
            ("就绪", c.muted)
        };

        div()
            .flex()
            .flex_row()
            .size_full()
            .bg(c.bg)
            .text_color(c.text)
            .font_family("Microsoft YaHei UI")
            // ---------- 侧边栏 ----------
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(212.))
                    .h_full()
                    .flex_shrink_0()
                    .bg(c.sidebar)
                    .border_r_1()
                    .border_color(c.border)
                    // 品牌区
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.))
                                    .h(px(34.))
                                    .rounded(px(9.))
                                    .bg(c.accent)
                                    .text_color(rgb(0xffffff))
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("M"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(c.text).child("MTool Translator"))
                                    .child(div().text_size(px(11.)).text_color(c.faint).child("Rust · GPUI · v2.1")),
                            ),
                    )
                    // 导航
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_3()
                            .child(div().px_2().pb_1().text_size(px(10.)).text_color(c.faint).child("工作区"))
                            .children(
                                [Page::Workbench, Page::Engine, Page::Glossary, Page::Quality, Page::Settings]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, p)| {
                                        let active = p == page;
                                        let target = p;
                                        div()
                                            .id(("nav", idx))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .px_3()
                                            .py_2()
                                            .rounded(px(8.))
                                            .cursor_pointer()
                                            .text_size(px(13.))
                                            .bg(if active { c.accent_soft } else { c.sidebar })
                                            .text_color(if active { c.accent } else { c.text.opacity(0.82) })
                                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                            .child(page_icon_text(p))
                                            .child(page_title(p))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.page = target;
                                                cx.notify();
                                            }))
                                    }),
                            ),
                    )
                    .child(div().flex_1())
                    // 底部状态卡
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .px_4()
                            .border_t_1()
                            .border_color(c.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(dot(c.accent))
                                    .child(div().text_size(px(12.)).text_color(c.text).child(format!(
                                        "引擎 · {}",
                                        self.config.engine.kind.display_name()
                                    ))),
                            )
                            .child(div().text_size(px(11.)).text_color(c.faint).child("配置保存在 %APPDATA%\\MTool-Translator")),
                    ),
            )
            // ---------- 主内容区 ----------
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    // 顶栏
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .px_6()
                            .py_4()
                            .border_b_1()
                            .border_color(c.border)
                            .bg(c.panel)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .min_w_0()
                                    .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child(page_title(page)))
                                    .child(div().text_size(px(12.)).text_color(c.muted).child(page_subtitle(page))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(
                                        Button::new("theme-toggle")
                                            .outline()
                                            .small()
                                            .label(if self.dark_mode { "☀ 浅色" } else { "☾ 深色" })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let next = !this.dark_mode;
                                                this.set_dark_mode(next, window, cx);
                                            })),
                                    )
                                    .child(badge(
                                        format!("引擎 · {}", self.config.engine.kind.display_name()),
                                        c.muted,
                                        c.panel_alt,
                                        c,
                                    ))
                                    .child(badge_el(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .child(dot(state_color))
                                            .child(state_label),
                                        if self.job_running { c.accent } else { c.text.opacity(0.8) },
                                        if self.job_running { c.accent_soft } else { c.panel_alt },
                                        c,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("page-body")
                            .flex()
                            .flex_col()
                            .gap_4()
                            .p_6()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(body),
                    ),
            )
    }
}

impl TranslatorApp {
    fn render_workbench(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap_4()
            // ================= 左栏：配置 =================
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .flex_1()
                    .min_w_0()
                    // 输入文件
                    .child(
                        card(c)
                            .child(card_header("输入文件", Some("MTool 导出的 ManualTransFile.json 或已有译文 JSON"), c))
                            .child(Input::new(&self.input_path).w_full())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Button::new("pick-file")
                                            .primary()
                                            .label("选择文件")
                                            .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
                                    )
                                    .child(
                                        Button::new("scan-file")
                                            .outline()
                                            .label("读取统计")
                                            .on_click(cx.listener(|this, _, window, cx| this.refresh_file_summary(window, cx))),
                                    ),
                            )
                            .child(match self.file_summary.clone() {
                                Some(summary) => inset(c)
                                    .child(div().text_size(px(12.)).text_color(c.text).child(summary))
                                    .into_any_element(),
                                None => hint("选择文件后点击「读取统计」，可查看条目数、已译/待译与预估费用。", c).into_any_element(),
                            }),
                    )
                    // 翻译配置
                    .child(
                        card(c)
                            .child(card_header("翻译配置", Some("语言方向、引擎与并发参数"), c))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_3()
                                    .items_end()
                                    .child(field("源语言", Select::new(&self.source_select).w_full(), c))
                                    .child(field("目标语言", Select::new(&self.target_select).w_full(), c)),
                            )
                            .child(
                                inset(c).child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(dot(c.accent))
                                                        .child(
                                                            div()
                                                                .text_size(px(13.))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(c.text)
                                                                .child(self.config.engine.kind.display_name()),
                                                        ),
                                                )
                                                .child(hint(
                                                    format!(
                                                        "模型 {} · 端点 {}",
                                                        if self.config.engine.model.is_empty() { "—" } else { self.config.engine.model.as_str() },
                                                        if self.config.engine.base_url.is_empty() { "—" } else { self.config.engine.base_url.as_str() },
                                                    ),
                                                    c,
                                                )),
                                        )
                                        .child(
                                            Button::new("goto-engine")
                                                .outline()
                                                .small()
                                                .label("配置引擎")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.page = Page::Engine;
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                            )
                            .child(divider(c))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_3()
                                    .child(col_field("并发数", Input::new(&self.workers_input).w_full(), 124., c))
                                    .child(col_field("最大重试", Input::new(&self.retry_input).w_full(), 124., c))
                                    .child(col_field("单条分段字符数", Input::new(&self.chunk_input).w_full(), 140., c))
                                    .child(col_field("LLM 批量条数", Input::new(&self.batch_input).w_full().disabled(!self.batch_enabled), 124., c)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        Switch::new("batch-enabled")
                                            .checked(self.batch_enabled)
                                            .label("批量翻译模式")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.batch_enabled = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(hint("一次请求翻译多条，适合 LLM 引擎；其余引擎自动逐条。", c)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_5()
                                    .items_center()
                                    .pt_1()
                                    .child(
                                        Checkbox::new("protect-ph")
                                            .checked(self.protect_cb)
                                            .label("保护占位符（{name}、%s、$var 等）")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.protect_cb = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Checkbox::new("cache-on")
                                            .checked(self.cache_cb)
                                            .label("使用翻译缓存")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.cache_cb = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Checkbox::new("resume-on")
                                            .checked(self.resume_cb)
                                            .label("断点续译")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.resume_cb = *checked;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    // 高级流程
                    .child(
                        card(c)
                            .child(card_header("高级流程", Some("按需开启多引擎、精修与智能免翻"), c))
                            // 双引擎
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        Switch::new("dual-enabled")
                                            .checked(self.dual_cb)
                                            .label("双引擎 A/B 并行")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.dual_cb = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(hint("偶数条走引擎 A、奇数条走引擎 B，共享同一 Prompt Cache 身份并发翻译。", c))
                                    .children(self.dual_cb.then(|| {
                                        inset(c)
                                            .child(
                                                div().flex().flex_row().flex_wrap().gap_3().items_end()
                                                    .child(field("引擎 B 类型", Select::new(&self.engine_b_select).w_full(), c))
                                                    .child(col_field("并发", Input::new(&self.b_workers_input).w_full(), 100., c))
                                                    .child(col_field("批量条数", Input::new(&self.b_batch_input).w_full(), 100., c)),
                                            )
                                            .child(
                                                div().flex().flex_row().gap_3()
                                                    .child(field("API Key", Input::new(&self.b_api_key_input).w_full(), c))
                                                    .child(field("模型", Input::new(&self.b_model_input).w_full(), c)),
                                            )
                                            .child(
                                                div().flex().flex_row().gap_3()
                                                    .child(field("Base URL", Input::new(&self.b_base_url_input).w_full(), c))
                                                    .child(field("账号标识（按需）", Input::new(&self.b_api_id_input).w_full(), c)),
                                            )
                                    })),
                            )
                            .child(divider(c))
                            // 精修
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        Switch::new("refine-enabled")
                                            .checked(self.refine_cb)
                                            .label("LLM 精修低分译文")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.refine_cb = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(hint("翻译完成后按质量分筛选低分译文，用 LLM 重新润色并校验后采纳。", c))
                                    .children(self.refine_cb.then(|| {
                                        inset(c)
                                            .child(
                                                div().flex().flex_row().flex_wrap().gap_3()
                                                    .child(col_field("分数阈值", Input::new(&self.refine_threshold_input).w_full(), 110., c))
                                                    .child(col_field("并发", Input::new(&self.refine_workers_input).w_full(), 100., c))
                                                    .child(col_field("每批最大字符", Input::new(&self.refine_batch_chars_input).w_full(), 130., c)),
                                            )
                                            .child(
                                                div().flex().flex_row().gap_3()
                                                    .child(field("LLM Base URL", Input::new(&self.refine_base_input).w_full(), c))
                                                    .child(field("API Key", Input::new(&self.refine_key_input).w_full(), c)),
                                            )
                                            .child(field("精修模型", Input::new(&self.refine_model_input).w_full(), c))
                                            .child(field("精修提示词", Textarea::new(&self.refine_prompt_input).w_full().h(px(96.)), c))
                                    })),
                            )
                            .child(divider(c))
                            // Embedding 免翻
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        Switch::new("embed-enabled")
                                            .checked(self.embed_cb)
                                            .label("Embedding 智能免翻")
                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                this.embed_cb = *checked;
                                                cx.notify();
                                            })),
                                    )
                                    .child(hint("用 Ollama 向量模型识别资源名、内部标识符等无需翻译的条目并跳过。", c))
                                    .children(self.embed_cb.then(|| {
                                        inset(c).child(
                                            div().flex().flex_row().flex_wrap().gap_3()
                                                .child(field("Ollama 地址", Input::new(&self.embed_url_input).w_full(), c))
                                                .child(field("Embedding 模型", Input::new(&self.embed_model_input).w_full(), c))
                                                .child(col_field("相似度阈值", Input::new(&self.embed_threshold_input).w_full(), 110., c)),
                                        )
                                    })),
                            )
                            .child(hint("提示：语义校准（Embedding 源译相似度扫描）与 WebHook 通知在「设置」页配置。", c)),
                    ),
            )
            // ================= 右栏：任务与日志 =================
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(320.))
                    .flex_shrink_0()
                    // 任务
                    .child({
                        let total = self.progress.total.max(1);
                        let percent = ((self.progress.done as f32 / total as f32) * 100.0).clamp(0.0, 100.0);
                        let done = self.progress.done;
                        let failed = self.progress.failed;
                        let skipped = self.progress.skipped;
                        card(c)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(card_title("任务进度", c))
                                    .child(badge(
                                        format!("{}/{}", done, self.progress.total),
                                        c.muted,
                                        c.panel_alt,
                                        c,
                                    )),
                            )
                            .child(div().text_size(px(12.)).text_color(c.muted).child(self.status_text.clone()))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(32.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(c.text)
                                            .child(format!("{percent:.0}%")),
                                    )
                                    .child(div().pb_1().text_size(px(11.)).text_color(c.faint).child("任务进度")),
                            )
                            .child(Progress::new("job-progress").value(percent).w_full())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(stat_tile("失败", failed.to_string(), if failed > 0 { c.error } else { c.text }, c))
                                    .child(stat_tile("跳过", skipped.to_string(), c.text, c))
                                    .child(stat_tile("缓存命中", self.progress.cache_hits.to_string(), c.text, c))
                                    .child(stat_tile("速率（条/秒）", format!("{:.2}", self.progress.rate_per_sec), c.text, c)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(hint(format!(
                                        "已译字符 {} · 用时 {:.1}s · 预计剩余 {}",
                                        self.progress.translated_chars,
                                        self.progress.elapsed_ms as f64 / 1000.0,
                                        match self.progress.eta_secs {
                                            Some(eta) => format!("{}分{}秒", eta / 60, eta % 60),
                                            None => "—".to_string(),
                                        }
                                    ), c))
                                    .children(self.progress.dual.then(|| {
                                        hint(format!(
                                            "引擎 A {}/失败{} · 引擎 B {}/失败{}",
                                            self.progress.a_done, self.progress.a_failed,
                                            self.progress.b_done, self.progress.b_failed
                                        ), c)
                                    }))
                                    .children((self.progress.prompt_cache.requests > 0).then(|| {
                                        hint(format!(
                                            "Prompt Cache 命中率 {:.1}% · 输入 {} / 缓存读 {} / 输出 {} tokens",
                                            self.progress.prompt_cache.hit_rate() * 100.0,
                                            self.progress.prompt_cache.prompt,
                                            self.progress.prompt_cache.cache_read,
                                            self.progress.prompt_cache.completion,
                                        ), c)
                                    })),
                            )
                            .child(divider(c))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .child(
                                        Button::new("start")
                                            .primary()
                                            .label(if self.job_running { "翻译中..." } else { "开始翻译" })
                                            .disabled(self.job_running)
                                            .on_click(cx.listener(|this, _, window, cx| this.start_translation(window, cx))),
                                    )
                                    .child(
                                        Button::new("pause")
                                            .outline()
                                            .label(if self.job.as_ref().map(|j| j.is_paused()).unwrap_or(false) { "继续" } else { "暂停" })
                                            .disabled(!self.job_running)
                                            .on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx))),
                                    )
                                    .child(
                                        Button::new("stop")
                                            .danger()
                                            .label("停止")
                                            .disabled(!self.job_running)
                                            .on_click(cx.listener(|this, _, _, cx| this.stop_translation(cx))),
                                    ),
                            )
                            .child(
                                Button::new("save")
                                    .ghost()
                                    .small()
                                    .label("保存设置")
                                    .on_click(cx.listener(|this, _, _, cx| this.save_config(cx))),
                            )
                            .children(self.summary.clone().map(|s| {
                                inset(c)
                                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child("上次任务"))
                                    .child(hint(format!(
                                        "成功 {} · 失败 {} · 跳过 {} · 缓存 {} · 免翻 {} · 精修 {}",
                                        s.success, s.failed, s.skipped, s.cache_hits, s.embed_skipped, s.refined
                                    ), c))
                                    .child(hint(format!(
                                        "语义疑似 {} · Prompt Cache {:.1}% · 预估 ¥{:.4}",
                                        s.semantic_issues,
                                        s.prompt_cache.hit_rate() * 100.0,
                                        s.cost_estimate
                                    ), c))
                                    .child(hint(
                                        if s.output_path.is_empty() {
                                            "输出：（已停止，未写出）".to_string()
                                        } else {
                                            format!("输出：{}", s.output_path)
                                        },
                                        c,
                                    ))
                            }))
                    })
                    // 日志
                    .child(
                        card(c)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .items_center()
                                    .child(card_title("运行日志", c))
                                    .child(
                                        Button::new("clear-log")
                                            .ghost()
                                            .small()
                                            .label("清空")
                                            .on_click(cx.listener(|this, _, _, cx| this.clear_logs(cx))),
                                    ),
                            )
                            .child(
                                div()
                                    .id("log-scroll")
                                    .w_full()
                                    .h(px(230.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.log_scroll)
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(c.panel_alt)
                                    .border_1()
                                    .border_color(c.border)
                                    .font_family("Consolas")
                                    .text_size(px(11.))
                                    .children(if self.logs.is_empty() {
                                        Some(hint("暂无日志", c).into_any_element())
                                    } else {
                                        None
                                    })
                                    .children(
                                        self.logs
                                            .iter()
                                            .skip(self.logs.len().saturating_sub(400))
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .into_iter()
                                            .map(|(level, line)| {
                                                let color = match level {
                                                    LogLevel::Info => c.text.opacity(0.9),
                                                    LogLevel::Success => c.success,
                                                    LogLevel::Warn => c.warn,
                                                    LogLevel::Error => c.error,
                                                };
                                                div().text_color(color).child(line)
                                            }),
                                    ),
                            ),
                    ),
            )
    }

    fn render_engine(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        let kind = self.config.engine.kind;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(c)
                    .child(card_header("翻译引擎", Some("切换引擎会载入推荐配置；可在此测试连接或预热缓存"), c))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .items_end()
                            .child(field("引擎类型", Select::new(&self.engine_select).w_full(), c))
                            .child(
                                Button::new("test-conn")
                                    .primary()
                                    .label("测试连接")
                                    .on_click(cx.listener(|this, _, window, cx| this.test_connection(window, cx))),
                            )
                            .child(
                                Button::new("warmup-cache")
                                    .outline()
                                    .label("缓存预热")
                                    .on_click(cx.listener(|this, _, _, cx| this.warmup_prompt_cache(cx))),
                            ),
                    )
                    .child(hint(
                        format!(
                            "引擎要求：API Key={} · API ID={} · 模型={} · Base URL={}{} · 批量支持={} · 推荐并发={}",
                            yes_no(kind.need_api_key()),
                            yes_no(kind.need_api_id()),
                            yes_no(kind.need_model()),
                            yes_no(kind.need_base_url() || kind.need_base_url_optional()),
                            if kind.need_email() { " · 邮箱=是" } else { "" },
                            yes_no(kind.supports_batch()),
                            kind.recommended_workers(),
                        ),
                        c,
                    ))
                    .children((kind == mtool_core::engine::EngineKind::Plugin).then(|| {
                        hint(
                            format!(
                                "自定义插件引擎 ID：{}（在「设置 → 插件管理」查看插件目录与清单格式）",
                                self.config.engine.plugin_id
                            ),
                            c,
                        )
                    }))
                    .child(hint(
                        "「缓存预热」：Ollama 预加载模型；DeepSeek / TokenHub（OpenAI 兼容）会先对齐 64-token 前缀再预热 Prompt Cache。",
                        c,
                    )),
            )
            .child(
                card(c)
                    .child(card_header("凭据与端点", None, c))
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("API Key", Input::new(&self.api_key_input).w_full(), c))
                            .child(field("API ID / AppID / SecretId / Region（按引擎需要）", Input::new(&self.api_id_input).w_full(), c)),
                    )
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("模型名称（OpenAI 兼容 / Gemini / Ollama）", Input::new(&self.model_input).w_full(), c))
                            .child(field("Base URL", Input::new(&self.base_url_input).w_full(), c)),
                    )
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("邮箱（仅 MyMemory 可选）", Input::new(&self.email_input).w_full(), c))
                            .child(col_field("超时秒数", Input::new(&self.timeout_input).w_full(), 150., c)),
                    )
                    .child(field(
                        "CF Worker 代理池（逗号分隔，仅谷歌/必应使用，留空直连）",
                        Input::new(&self.proxies_input).w_full(),
                        c,
                    ))
                    .child(hint(
                        "提示：Windows 下 API Key 等敏感字段经 DPAPI 加密（enc: 前缀）后保存在本机用户目录的 config.json 中，仅当前用户可解密。",
                        c,
                    )),
            )
            .child(
                card(c)
                    .child(card_header("引擎 B（双引擎 A/B 并行时使用）", None, c))
                    .child(
                        div().flex().flex_row().gap_3().items_end()
                            .child(field("引擎 B 类型", Select::new(&self.engine_b_select).w_full(), c))
                            .child(col_field("并发", Input::new(&self.b_workers_input).w_full(), 110., c))
                            .child(col_field("批量条数", Input::new(&self.b_batch_input).w_full(), 110., c)),
                    )
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("API Key", Input::new(&self.b_api_key_input).w_full(), c))
                            .child(field("API ID / AppID / SecretId（按引擎需要）", Input::new(&self.b_api_id_input).w_full(), c)),
                    )
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("模型名称", Input::new(&self.b_model_input).w_full(), c))
                            .child(field("Base URL", Input::new(&self.b_base_url_input).w_full(), c)),
                    ),
            )
            .child(
                div().flex().flex_row().gap_2()
                    .child(Button::new("engine-save").primary().label("保存设置").on_click(cx.listener(|this, _, _, cx| this.save_config(cx))))
                    .child(Button::new("engine-back").outline().label("返回工作台").on_click(cx.listener(|this, _, _, cx| {
                        this.page = Page::Workbench;
                        cx.notify();
                    }))),
            )
    }

    fn render_glossary(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        let count = self.collect_config(cx).glossary_terms().len();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(c)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(card_header("术语表", Some("每行一条：原文=译文（也支持 Tab 分隔）；# 开头为注释"), c))
                            .child(badge(format!("已解析 {count} 条"), c.accent, c.accent_soft, c)),
                    )
                    .child(Textarea::new(&self.glossary_input).w_full().h(px(360.)))
                    .child(
                        div().flex().flex_row().gap_2().items_center()
                            .child(Button::new("glossary-save").primary().label("保存术语表").on_click(cx.listener(|this, _, _, cx| {
                                this.save_config(cx);
                                cx.notify();
                            })))
                            .child(hint("翻译时仅注入与当前文本相关的术语，同一任务内保持一致。", c)),
                    ),
            )
    }

    fn render_quality(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        let issues = self.quality_issues.clone();
        let semantic_issues = self.semantic_issues.clone();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(c)
                    .child(card_header(
                        "译文质量检测",
                        Some("对当前输入文件（工作台所选）执行规则扫描：换行丢失、译文过短、拒绝/错误模式、占位符丢失、英文/日语残留等。"),
                        c,
                    ))
                    .child(
                        div().flex().flex_row().gap_2().items_center()
                            .child(
                                Button::new("run-quality")
                                    .primary()
                                    .label("检测当前文件")
                                    .on_click(cx.listener(|this, _, _, cx| this.run_quality_check(cx))),
                            )
                            .children(self.quality_msg.clone().map(|msg| hint(msg, c))),
                    ),
            )
            .child(
                card(c)
                    .child(card_header(
                        "语义校准扫描",
                        Some("对已翻译条目做汉字预检 + Embedding 相似度（0.75×余弦 + 0.25×汉字匹配度），仅列出 0.40 ≤ 相似度 < 阈值的疑似误译/未译条目；阈值与模型在「设置」页配置。"),
                        c,
                    ))
                    .child(
                        div().flex().flex_row().gap_2().items_center()
                            .child(
                                Button::new("run-semantic")
                                    .outline()
                                    .label(if self.semantic_running { "扫描中..." } else { "语义校准扫描" })
                                    .disabled(self.semantic_running)
                                    .on_click(cx.listener(|this, _, _, cx| this.run_semantic_scan(cx))),
                            )
                            .children(self.semantic_msg.clone().map(|msg| hint(msg, c))),
                    )
                    .children((!semantic_issues.is_empty()).then(|| {
                        div()
                            .id("semantic-list")
                            .flex()
                            .flex_col()
                            .gap_2()
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .children(semantic_issues.iter().enumerate().map(|(idx, issue)| {
                                div()
                                    .id(("sem-issue", idx))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(c.border)
                                    .bg(c.panel_alt)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(badge(format!("#{}", idx + 1), c.muted, c.panel, c))
                                            .child(div().text_size(px(12.)).text_color(c.warn).child(format!("相似度 {:.3}", issue.similarity))),
                                    )
                                    .child(div().text_size(px(12.)).text_color(c.muted).child(format!("原文：{}", issue.source)))
                                    .child(div().text_size(px(12.)).text_color(c.text).child(format!("译文：{}", issue.target)))
                            }))
                    })),
            )
            .child(
                card(c)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(card_header("问题列表", None, c))
                            .child(badge(format!("{} 条", issues.len()), if issues.is_empty() { c.muted } else { c.warn }, c.panel_alt, c)),
                    )
                    .child(
                        div()
                            .id("quality-list")
                            .flex()
                            .flex_col()
                            .gap_2()
                            .h(px(340.))
                            .overflow_y_scroll()
                            .children(if issues.is_empty() {
                                Some(hint("暂无问题（点击「检测当前文件」）", c).into_any_element())
                            } else {
                                None
                            })
                            .children(issues.iter().enumerate().map(|(idx, issue)| {
                                div()
                                    .id(("issue", idx))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(c.border)
                                    .bg(c.panel_alt)
                                    .child(div().text_size(px(12.)).text_color(c.warn).child(format!("#{} {}", idx + 1, issue.reason)))
                                    .child(div().text_size(px(12.)).text_color(c.muted).child(format!("原文：{}", issue.source)))
                                    .child(div().text_size(px(12.)).text_color(c.text).child(format!("译文：{}", issue.target)))
                            })),
                    ),
            )
    }

    fn render_settings(&mut self, _window: &mut Window, c: Colors, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(c)
                    .child(card_header("外观与输出", None, c))
                    .child(
                        Switch::new("dark-mode")
                            .checked(self.dark_mode)
                            .label("深色模式")
                            .on_click(cx.listener(|this, checked: &bool, window, cx| this.set_dark_mode(*checked, window, cx))),
                    )
                    .child(field("输出文件后缀（默认 .translated.json）", Input::new(&self.output_suffix_input).w_full(), c))
                    .child(
                        div().flex().flex_row().gap_2().items_center()
                            .child(Button::new("settings-save").primary().label("保存设置").on_click(cx.listener(|this, _, _, cx| this.save_config(cx))))
                            .children(self.settings_msg.clone().map(|msg| hint(msg, c))),
                    ),
            )
            .child(
                card(c)
                    .child(card_header("语义校准", Some("开启后翻译完成阶段自动执行语义校准，疑似问题条目会强制送入 LLM 精修"), c))
                    .child(
                        Switch::new("semantic-enabled")
                            .checked(self.semantic_cb)
                            .label("翻译后自动语义校准扫描")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.semantic_cb = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("Ollama 地址", Input::new(&self.semantic_url_input).w_full(), c))
                            .child(field("Embedding 模型", Input::new(&self.semantic_model_input).w_full(), c))
                            .child(col_field("相似度阈值（默认 0.75）", Input::new(&self.semantic_threshold_input).w_full(), 170., c)),
                    ),
            )
            .child(
                card(c)
                    .child(card_header("WebHook 通知", Some("任务结束后推送翻译结果；留空 URL 则不发送"), c))
                    .child(
                        div().flex().flex_row().gap_3()
                            .child(field("WebHook URL", Input::new(&self.webhook_url_input).w_full(), c))
                            .child(field("类型（generic / dingtalk / wecom）", Input::new(&self.webhook_type_input).w_full(), c)),
                    ),
            )
            .child(
                card(c)
                    .child(card_header("配置导入导出与更新", Some("导出时 API Key 会替换为 ***；导入时 *** 自动保留当前密钥"), c))
                    .child(
                        div().flex().flex_row().gap_2().flex_wrap().items_center()
                            .child(Button::new("export-cfg").outline().label("导出配置（脱敏）").on_click(cx.listener(|this, _, _, cx| this.export_config(cx))))
                            .child(Button::new("import-cfg").outline().label("导入配置").on_click(cx.listener(|this, _, _, cx| this.choose_import_config(cx))))
                            .child(Button::new("check-update").primary().label("检查更新").on_click(cx.listener(|this, _, _, cx| this.check_update(cx))))
                            .children(self.update_url.clone().map(|_| {
                                Button::new("open-update").outline().label("打开发布页").on_click(cx.listener(|this, _, _, cx| this.open_update_page(cx)))
                            })),
                    )
                    .children(self.update_msg.clone().map(|msg| hint(msg, c))),
            )
            .child(
                card(c)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .items_center()
                            .child(card_header("插件管理", Some("原生命令插件：plugins/<目录>/plugin.json 声明 id/name/kind(engine|tool)/command/args/timeout_secs"), c))
                            .child(Button::new("refresh-plugins").ghost().small().label("刷新插件").on_click(cx.listener(|this, _, _, cx| this.refresh_plugins(cx)))),
                    )
                    .child(hint("引擎插件通过 stdin/stdout JSON 协议通信（{\"action\":\"translate\",\"text\":...} → {\"translation\":...}），可在引擎页选择「插件: 名称」。旧版 .py 插件仅列出展示，需外部 Python 运行。", c))
                    .children(self.plugin_msg.clone().map(|msg| hint(msg, c)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(if self.plugin_infos.is_empty() {
                                Some(hint("未发现插件（可点击「刷新插件」重新扫描）", c).into_any_element())
                            } else {
                                None
                            })
                            .children(self.plugin_infos.iter().enumerate().map(|(idx, p)| {
                                div()
                                    .id(("plugin-row", idx))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(c.border)
                                    .bg(c.panel_alt)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .text_color(if p.legacy_python { c.warn } else { c.text })
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(p.name.clone()),
                                            )
                                            .child(badge(
                                                if p.legacy_python { "旧版 Python".to_string() } else { format!("{:?}", p.kind).to_lowercase() },
                                                if p.legacy_python { c.warn } else { c.accent },
                                                if p.legacy_python { c.panel } else { c.accent_soft },
                                                c,
                                            ))
                                            .child(div().text_size(px(11.)).text_color(c.faint).child(p.id.clone())),
                                    )
                                    .child(div().text_size(px(12.)).text_color(c.muted).child(p.description.clone()))
                            })),
                    ),
            )
            .child(
                card(c)
                    .child(card_header("存储位置", None, c))
                    .child(kv_row("配置文件", mtool_app::AppConfig::config_path().display().to_string(), c))
                    .child(kv_row("翻译缓存", mtool_app::AppConfig::cache_path().display().to_string(), c))
                    .child(kv_row("断点进度", "输入文件同目录下的 <文件名>.progress.json".to_string(), c)),
            )
            .child(
                card(c)
                    .child(card_header("关于", None, c))
                    .child(hint("MTool Translator v2.1 — 使用 Rust 与 GPUI（gpui-kit）重写自 Python 版 MTool-Translator-K。", c))
                    .child(hint("支持 13 种内置引擎 + 自定义命令插件引擎：谷歌、必应、MyMemory、百度、有道、DeepL、Azure、腾讯、阿里、IBM Watson、OpenAI 兼容、Gemini、Ollama、插件引擎。", c))
                    .child(hint("原 Python 版 MTool-Translator.py、plugins/ 与 CF-Worker代理/ 仍保留在仓库中作为参考实现与配套资源。", c))
                    .child(hint("v2.1：双引擎 A/B、LLM 精修、Embedding 免翻、语义校准、Prompt Cache 预热与统计、插件引擎、WebHook、更新检查、配置导入导出、DPAPI 密钥加密。", c)),
            )
    }
}

fn yes_no(v: bool) -> &'static str {
    if v { "是" } else { "否" }
}