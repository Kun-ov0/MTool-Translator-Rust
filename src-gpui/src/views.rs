//! 页面渲染：工作台、引擎配置、术语表、质量检测、设置。
//!
//! 设计语言「极光工作台 / Aurora Studio」：
//! - 渐变画布背景 + 悬浮侧栏 + 玻璃质感流水线横幅
//! - 统一图标磁贴卡片头、12/16px 圆角、内嵌面板、柔和投影
//! - 工作台「左侧配置 + 右侧驾驶舱（进度/统计/终端日志）」双栏
//! - 浅色 / 深色两套完整配色，终端日志面板恒为深色以保持对比度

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
    bg_top: Hsla,
    bg_bottom: Hsla,
    sidebar: Hsla,
    panel: Hsla,
    panel_alt: Hsla,
    border: Hsla,
    text: Hsla,
    muted: Hsla,
    faint: Hsla,
    accent: Hsla,
    accent2: Hsla,
    accent_soft: Hsla,
    cyan: Hsla,
    success: Hsla,
    warn: Hsla,
    error: Hsla,
    glow_a: Hsla,
    glow_b: Hsla,
    hero_from: Hsla,
    hero_to: Hsla,
    term_bg: Hsla,
    term_border: Hsla,
    term_text: Hsla,
    term_muted: Hsla,
}

fn palette(dark: bool) -> Colors {
    if dark {
        let accent: Hsla = rgb(0x6b9bff).into();
        let accent2: Hsla = rgb(0xa78bfa).into();
        let cyan: Hsla = rgb(0x22d3ee).into();
        Colors {
            bg_top: rgb(0x060a14).into(),
            bg_bottom: rgb(0x0b1324).into(),
            sidebar: rgb(0x0c1322).into(),
            panel: rgb(0x0f172a).into(),
            panel_alt: rgb(0x141f36).into(),
            border: rgb(0x1e2c48).into(),
            text: rgb(0xf1f5ff).into(),
            muted: rgb(0x94a6c6).into(),
            faint: rgb(0x64769a).into(),
            accent,
            accent2,
            accent_soft: rgb(0x17264a).into(),
            cyan,
            success: rgb(0x34d399).into(),
            warn: rgb(0xfbbf24).into(),
            error: rgb(0xfb7185).into(),
            glow_a: accent2.opacity(0.22),
            glow_b: cyan.opacity(0.14),
            hero_from: rgb(0x121f42).into(),
            hero_to: rgb(0x241b4d).into(),
            term_bg: rgb(0x070c18).into(),
            term_border: rgb(0x1b2946).into(),
            term_text: rgb(0xcbd5e1).into(),
            term_muted: rgb(0x7c8ba8).into(),
        }
    } else {
        let accent: Hsla = rgb(0x3f5bf6).into();
        let accent2: Hsla = rgb(0x7c5cff).into();
        let cyan: Hsla = rgb(0x0891b2).into();
        Colors {
            bg_top: rgb(0xf4f6fc).into(),
            bg_bottom: rgb(0xeef1fa).into(),
            sidebar: rgb(0xffffff).into(),
            panel: rgb(0xffffff).into(),
            panel_alt: rgb(0xf5f7fc).into(),
            border: rgb(0xe2e8f3).into(),
            text: rgb(0x0f172a).into(),
            muted: rgb(0x5b6b85).into(),
            faint: rgb(0x8a99b5).into(),
            accent,
            accent2,
            accent_soft: rgb(0xeef1ff).into(),
            cyan,
            success: rgb(0x059669).into(),
            warn: rgb(0xd97706).into(),
            error: rgb(0xe11d48).into(),
            glow_a: accent2.opacity(0.20),
            glow_b: cyan.opacity(0.12),
            hero_from: rgb(0xe9efff).into(),
            hero_to: rgb(0xf4edff).into(),
            term_bg: rgb(0x0a1020).into(),
            term_border: rgb(0x1e2a45).into(),
            term_text: rgb(0xcbd5e1).into(),
            term_muted: rgb(0x7c8ba8).into(),
        }
    }
}

fn page_subtitle(page: Page) -> &'static str {
    match page {
        Page::Workbench => "导入 MTool JSON，配置翻译流水线并实时监控进度",
        Page::Toolbox => "原生 Rust 插件：文本提取、内嵌汉化、XUnity 注入与万能本地化",
        Page::Engine => "管理翻译引擎、凭据与连接参数",
        Page::Glossary => "维护术语对照，翻译时自动注入相关条目",
        Page::Quality => "扫描译文质量问题，并进行语义校准",
        Page::Settings => "外观、语义校准、通知、插件与更新",
    }
}

// ==================== 基础视觉组件 ====================

/// 双色线性渐变（gpui 0.3 的 linear_gradient 需要显式 LinearColorStop）。
fn grad(angle: f32, from: Hsla, to: Hsla) -> Background {
    linear_gradient(angle, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0))
}

fn card(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .rounded(px(16.))
        .border_1()
        .border_color(c.border)
        .bg(c.panel)
        .shadow_sm()
}

/// 带极光渐变与柔光圆斑的主视觉卡片（流水线横幅 / 任务进度 / 引擎横幅 / 术语统计）。
fn hero_card(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .rounded(px(18.))
        .border_1()
        .border_color(c.accent.opacity(0.30))
        .bg(grad(130., c.hero_from, c.hero_to))
        .shadow_lg()
        .relative()
        .overflow_hidden()
}

fn glow(size: f32, color: Hsla, top: f32, right: f32) -> Div {
    div()
        .absolute()
        .top(px(top))
        .right(px(right))
        .w(px(size))
        .h(px(size))
        .rounded(px(size / 2.0))
        .bg(color)
}

fn icon_tile(glyph: &'static str, from: Hsla, to: Hsla, _c: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(34.))
        .h(px(34.))
        .flex_shrink_0()
        .rounded(px(10.))
        .bg(grad(135., from.opacity(0.24), to.opacity(0.16)))
        .border_1()
        .border_color(from.opacity(0.32))
        .text_color(from)
        .text_size(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(glyph)
}

fn icon_tile_sm(glyph: &'static str, from: Hsla, to: Hsla, _c: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(28.))
        .h(px(28.))
        .flex_shrink_0()
        .rounded(px(8.))
        .bg(grad(135., from.opacity(0.22), to.opacity(0.14)))
        .border_1()
        .border_color(from.opacity(0.28))
        .text_color(from)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(glyph)
}

fn section_head(glyph: &'static str, title: &'static str, subtitle: Option<&'static str>, c: Colors) -> Div {
    let mut col = div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child(title));
    if let Some(s) = subtitle {
        col = col.child(div().text_size(px(12.)).text_color(c.muted).child(s));
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .child(icon_tile(glyph, c.accent, c.accent2, c))
        .child(col)
}

fn hint(text: impl Into<SharedString>, c: Colors) -> impl IntoElement {
    div().text_size(px(12.)).text_color(c.muted).child(text.into())
}

fn faint(text: impl Into<SharedString>, c: Colors) -> impl IntoElement {
    div().text_size(px(11.)).text_color(c.faint).child(text.into())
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
        .rounded(px(12.))
        .bg(c.panel_alt)
        .border_1()
        .border_color(c.border)
}

fn glass(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(12.))
        .bg(c.panel.opacity(0.62))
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

fn badge(text: impl Into<SharedString>, fg: Hsla, bg: Hsla, c: Colors) -> Div {
    badge_el(text.into(), fg, bg, c)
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

fn stat_tile(label: &'static str, value: String, value_color: Hsla, c: Colors) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(142.))
        .p_3()
        .rounded(px(10.))
        .bg(c.panel.opacity(0.62))
        .border_1()
        .border_color(c.border)
        .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(value_color).child(value))
        .child(div().text_size(px(11.)).text_color(c.faint).child(label))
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

/// 流水线横幅中的一个阶段节点。
fn stage_chip(glyph: &'static str, label: &'static str, value: String, c: Colors) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_1()
        .min_w_0()
        .p_3()
        .rounded(px(12.))
        .bg(c.panel.opacity(0.66))
        .border_1()
        .border_color(c.accent.opacity(0.22))
        .child(icon_tile_sm(glyph, c.accent, c.accent2, c))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .child(div().text_size(px(10.)).text_color(c.faint).child(label))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child(value),
                ),
        )
}

fn connector(c: Colors) -> Div {
    div().w(px(14.)).h(px(2.)).rounded(px(1.)).flex_shrink_0().bg(c.accent.opacity(0.35))
}

fn cap_chip(label: &'static str, ok: bool, c: Colors) -> Div {
    badge(
        label,
        if ok { c.success } else { c.faint },
        if ok { c.success.opacity(0.12) } else { c.panel.opacity(0.55) },
        c,
    )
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
        if let Some(path) = self.pending_tool_dir.take() {
            self.tool_dir_input.update(cx, |s, cx| s.set_value(path, window, cx));
        }
        if let Some(path) = self.pending_tool_trans.take() {
            self.tool_trans_input.update(cx, |s, cx| s.set_value(path, window, cx));
        }

        let c = palette(self.dark_mode);
        let page = self.page;

        let body: AnyElement = match page {
            Page::Workbench => self.render_workbench(c, cx).into_any_element(),
            Page::Toolbox => self.render_toolbox(c, cx).into_any_element(),
            Page::Engine => self.render_engine(c, cx).into_any_element(),
            Page::Glossary => self.render_glossary(c, cx).into_any_element(),
            Page::Quality => self.render_quality(c, cx).into_any_element(),
            Page::Settings => self.render_settings(window, c, cx).into_any_element(),
        };

        let cancelled_summary = self
            .summary
            .as_ref()
            .is_some_and(|s| s.output_path.is_empty());
        let (state_label, state_color, state_bg) = if self.job_running {
            ("运行中", c.accent, c.accent_soft)
        } else if cancelled_summary {
            ("已停止", c.warn, c.warn.opacity(0.14))
        } else if self.summary.is_some() {
            ("已完成", c.success, c.success.opacity(0.12))
        } else {
            ("就绪", c.muted, c.panel_alt)
        };

        div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_row()
            .size_full()
            .bg(grad(155., c.bg_top, c.bg_bottom))
            .text_color(c.text)
            .font_family("Microsoft YaHei UI")
            // ---------- 悬浮侧边栏 ----------
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(238.))
                    .flex_shrink_0()
                    .h_full()
                    .pl_3()
                    .py_3()
                    .pr_1()
                    .child(
                        div()
                            .relative()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .rounded(px(18.))
                            .border_1()
                            .border_color(c.border)
                            .bg(c.sidebar)
                            .shadow_lg()
                            // 品牌区
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .px_4()
                                    .pt_5()
                                    .pb_4()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(40.))
                                            .h(px(40.))
                                            .flex_shrink_0()
                                            .rounded(px(12.))
                                            .bg(grad(135., c.accent, c.accent2))
                                            .shadow_md()
                                            .text_color(rgb(0xffffff))
                                            .text_size(px(19.))
                                            .font_weight(FontWeight::BOLD)
                                            .child("M"),
                                    )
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
                                                    .child(
                                                        div()
                                                            .text_size(px(16.))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(c.text)
                                                            .child("MTool Studio"),
                                                    )
                                                    .child(badge("v2.1", c.accent, c.accent_soft, c)),
                                            )
                                            .child(div().text_size(px(11.)).text_color(c.faint).child("Localization Workbench")),
                                    ),
                            )
                            .child(div().px_4().child(divider(c)))
                            // 导航
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .px_3()
                                    .py_4()
                                    .child(div().px_3().pb_2().text_size(px(10.)).text_color(c.faint).child("工作区导航"))
                                    .children(
                                        [Page::Workbench, Page::Toolbox, Page::Engine, Page::Glossary, Page::Quality, Page::Settings]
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
                                                    .gap_3()
                                                    .px_3()
                                                    .py_2()
                                                    .rounded(px(11.))
                                                    .cursor_pointer()
                                                    .text_size(px(13.))
                                                    .bg(if active {
                                                        grad(95., c.accent.opacity(0.20), c.accent2.opacity(0.10))
                                                    } else {
                                                        grad(95., c.sidebar, c.sidebar)
                                                    })
                                                    .border_1()
                                                    .border_color(if active { c.accent.opacity(0.34) } else { c.sidebar })
                                                    .text_color(if active { c.accent } else { c.muted })
                                                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .w(px(26.))
                                                            .h(px(26.))
                                                            .rounded(px(8.))
                                                            .bg(if active { c.accent.opacity(0.18) } else { c.panel_alt })
                                                            .text_size(px(12.))
                                                            .child(page_icon_text(p)),
                                                    )
                                                    .child(page_title(p))
                                                    .children(active.then(|| div().flex_1().flex().justify_end().child(dot(c.accent))))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.page = target;
                                                        cx.notify();
                                                    }))
                                            }),
                                    ),
                            )
                            .child(div().flex_1())
                            // 底部引擎状态卡
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .px_4()
                                    .pb_4()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .p_3()
                                            .rounded(px(12.))
                                            .bg(grad(135., c.accent.opacity(0.16), c.accent2.opacity(0.08)))
                                            .border_1()
                                            .border_color(c.accent.opacity(0.25))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(dot(c.accent))
                                                    .child(faint("当前翻译引擎", c)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(c.text)
                                                    .child(self.config.engine.kind.display_name()),
                                            )
                                            .child(faint(
                                                if self.config.engine.model.is_empty() {
                                                    "默认模型".to_string()
                                                } else {
                                                    self.config.engine.model.clone()
                                                },
                                                c,
                                            )),
                                    )
                                    .child(div().text_size(px(10.5)).text_color(c.faint).child("配置保存在 %APPDATA%\\MTool-Translator")),
                            ),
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
                            .pt_5()
                            .pb_3()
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
                                            .child(dot(c.accent2))
                                            .child(div().text_size(px(10.5)).text_color(c.faint).child("MTOOL STUDIO · 本地化工作台")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(26.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(c.text)
                                            .child(page_title(page)),
                                    )
                                    .child(div().text_size(px(12.5)).text_color(c.muted).child(page_subtitle(page))),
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
                                    .child(badge_el(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(dot(c.accent))
                                            .child(self.config.engine.kind.display_name()),
                                        c.muted,
                                        c.panel,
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
                                        if self.job_running {
                                            c.accent
                                        } else if cancelled_summary {
                                            c.warn
                                        } else if self.summary.is_some() {
                                            c.success
                                        } else {
                                            c.muted
                                        },
                                        state_bg,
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
                            .px_6()
                            .pt_2()
                            .pb_6()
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
        let cfg = self.collect_config(cx);

        // ---------- 流水线横幅 ----------
        let enhancements = {
            let mut items: Vec<&str> = Vec::new();
            if cfg.refine_enabled {
                items.push("LLM精修");
            }
            if cfg.embed_skip_enabled {
                items.push("免翻");
            }
            if cfg.semantic_enabled {
                items.push("语义校准");
            }
            if items.is_empty() {
                "标准模式".to_string()
            } else {
                items.join(" · ")
            }
        };
        let engine_value = if cfg.dual_enabled && cfg.engine_b.validate().is_none() {
            format!("{} + {}", cfg.engine.kind.display_name(), cfg.engine_b.kind.display_name())
        } else {
            cfg.engine.kind.display_name().to_string()
        };
        let lang_value = format!(
            "{} → {}",
            mtool_core::lang::lang_name(&cfg.source_lang),
            mtool_core::lang::lang_name(&cfg.target_lang)
        );
        let ribbon = hero_card(c)
            .child(glow(260., c.glow_a, -120., -70.))
            .child(glow(180., c.glow_b, 40., 190.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(px(14.)).text_color(c.accent).child("✦"))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child("本地化流水线"))
                            .child(div().text_size(px(11.5)).text_color(c.muted).child("从输入到输出的完整链路")),
                    )
                    .children(self.doc_summary.as_ref().map(|s| {
                        badge(format!("待译 {} 条 · 共 {} 条", s.pending, s.total), c.accent, c.panel.opacity(0.72), c)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(stage_chip("文", "语言方向", lang_value, c))
                    .child(connector(c))
                    .child(stage_chip("译", "翻译引擎", engine_value, c))
                    .child(connector(c))
                    .child(stage_chip("✦", "智能增强", enhancements, c))
                    .child(connector(c))
                    .child(stage_chip(
                        "▤",
                        "输出文件",
                        if cfg.output_suffix.trim().is_empty() {
                            ".translated.json".to_string()
                        } else {
                            cfg.output_suffix.clone()
                        },
                        c,
                    )),
            );

        let body = div()
            .flex()
            .flex_row()
            .items_start()
            .gap_5()
            // ================= 左栏：配置 =================
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .flex_1()
                    .min_w_0()
                    // 输入文件
                    .child(
                        card(c)
                            .child(section_head("▤", "输入文件", Some("MTool 导出的 ManualTransFile.json 或已有译文 JSON"), c))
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
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(dot(c.success))
                                            .child(div().text_size(px(12.)).text_color(c.text).child(summary)),
                                    )
                                    .into_any_element(),
                                None => div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(dot(c.faint))
                                    .child(hint("选择文件后点击「读取统计」，可查看条目数、已译/待译与预估费用。", c))
                                    .into_any_element(),
                            }),
                    )
                    // 翻译配置
                    .child(
                        card(c)
                            .child(section_head("◈", "翻译配置", Some("语言方向、当前引擎与并发参数"), c))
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
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .p_3()
                                    .rounded(px(12.))
                                    .bg(grad(115., c.accent.opacity(0.12), c.accent2.opacity(0.06)))
                                    .border_1()
                                    .border_color(c.accent.opacity(0.26))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .min_w_0()
                                            .child(icon_tile_sm("译", c.accent, c.accent2, c))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_size(px(13.))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(c.text)
                                                            .child(format!(
                                                                "{} · 并发 {}",
                                                                cfg.engine.kind.display_name(),
                                                                cfg.max_workers
                                                            )),
                                                    )
                                                    .child(hint(
                                                        format!(
                                                            "模型 {} · 端点 {}",
                                                            if cfg.engine.model.is_empty() { "—" } else { cfg.engine.model.as_str() },
                                                            if cfg.engine.base_url.is_empty() { "—" } else { cfg.engine.base_url.as_str() },
                                                        ),
                                                        c,
                                                    )),
                                            ),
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
                            )
                            .child(divider(c))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_3()
                                    .child(col_field("并发数", Input::new(&self.workers_input).w_full(), 122., c))
                                    .child(col_field("最大重试", Input::new(&self.retry_input).w_full(), 122., c))
                                    .child(col_field("单条分段字符数", Input::new(&self.chunk_input).w_full(), 138., c))
                                    .child(col_field("LLM 批量条数", Input::new(&self.batch_input).w_full().disabled(!self.batch_enabled), 122., c)),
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
                            .child(divider(c))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_5()
                                    .items_center()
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
                            .child(section_head("✦", "高级流程", Some("多引擎并行、LLM 精修与 Embedding 智能免翻"), c))
                            // 双引擎
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .p_4()
                                    .rounded(px(12.))
                                    .bg(c.panel_alt)
                                    .border_1()
                                    .border_color(c.border)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(icon_tile_sm("⇄", c.cyan, c.accent, c))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        Switch::new("dual-enabled")
                                                            .checked(self.dual_cb)
                                                            .label("双引擎 A/B 并行")
                                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                                this.dual_cb = *checked;
                                                                cx.notify();
                                                            })),
                                                    )
                                                    .child(hint("偶数条走引擎 A、奇数条走引擎 B，共享同一 Prompt Cache 身份并发翻译。", c)),
                                            ),
                                    )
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
                            // 精修
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .p_4()
                                    .rounded(px(12.))
                                    .bg(c.panel_alt)
                                    .border_1()
                                    .border_color(c.border)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(icon_tile_sm("✧", c.accent2, c.accent, c))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        Switch::new("refine-enabled")
                                                            .checked(self.refine_cb)
                                                            .label("LLM 精修低分译文")
                                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                                this.refine_cb = *checked;
                                                                cx.notify();
                                                            })),
                                                    )
                                                    .child(hint("翻译完成后按质量分筛选低分译文，用 LLM 重新润色并校验后采纳。", c)),
                                            ),
                                    )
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
                            // Embedding 免翻
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .p_4()
                                    .rounded(px(12.))
                                    .bg(c.panel_alt)
                                    .border_1()
                                    .border_color(c.border)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(icon_tile_sm("◎", c.success, c.cyan, c))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        Switch::new("embed-enabled")
                                                            .checked(self.embed_cb)
                                                            .label("Embedding 智能免翻")
                                                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                                this.embed_cb = *checked;
                                                                cx.notify();
                                                            })),
                                                    )
                                                    .child(hint("用 Ollama 向量模型识别资源名、内部标识符等无需翻译的条目并跳过。", c)),
                                            ),
                                    )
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
            // ================= 右栏：驾驶舱 =================
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .w(px(342.))
                    .flex_shrink_0()
                    // 任务进度
                    .child({
                        let total = self.progress.total.max(1);
                        let percent = ((self.progress.done as f32 / total as f32) * 100.0).clamp(0.0, 100.0);
                        let done = self.progress.done;
                        let failed = self.progress.failed;
                        let skipped = self.progress.skipped;
                        hero_card(c)
                            .child(glow(220., c.glow_a, -110., -70.))
                            .child(glow(150., c.glow_b, 120., 200.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(dot(c.accent))
                                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child("任务进度")),
                                    )
                                    .child(badge(
                                        format!("{done}/{}", self.progress.total),
                                        c.muted,
                                        c.panel.opacity(0.62),
                                        c,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(44.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(c.accent)
                                            .child(format!("{percent:.0}%")),
                                    )
                                    .child(div().pb_2().text_size(px(11.5)).text_color(c.muted).child("整体完成度")),
                            )
                            .child(Progress::new("job-progress").value(percent).w_full())
                            .child(div().text_size(px(12.)).text_color(c.muted).child(self.status_text.clone()))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(stat_tile("失败", failed.to_string(), if failed > 0 { c.error } else { c.text }, c))
                                    .child(stat_tile("跳过", skipped.to_string(), c.text, c))
                                    .child(stat_tile("缓存命中", self.progress.cache_hits.to_string(), c.cyan, c))
                                    .child(stat_tile("速率（条/秒）", format!("{:.2}", self.progress.rate_per_sec), c.accent2, c)),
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
                            .child(div().h(px(1.)).w_full().bg(c.accent.opacity(0.18)))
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
                                glass(c)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(dot(c.success))
                                            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child("上次任务")),
                                    )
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
                    // 终端风格日志
                    .child({
                        let log_color = |level: &LogLevel| match level {
                            LogLevel::Info => c.term_text,
                            LogLevel::Success => c.success,
                            LogLevel::Warn => c.warn,
                            LogLevel::Error => c.error,
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_4()
                            .rounded(px(16.))
                            .border_1()
                            .border_color(c.term_border)
                            .bg(c.term_bg)
                            .shadow_md()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(9.)).h(px(9.)).rounded(px(5.)).bg(c.error))
                                    .child(div().w(px(9.)).h(px(9.)).rounded(px(5.)).bg(c.warn))
                                    .child(div().w(px(9.)).h(px(9.)).rounded(px(5.)).bg(c.success))
                                    .child(div().ml_2().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(c.term_text).child("运行日志"))
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .id("clear-log")
                                            .cursor_pointer()
                                            .px_2()
                                            .py_1()
                                            .rounded(px(999.))
                                            .bg(rgb(0xffffff).opacity(0.07))
                                            .border_1()
                                            .border_color(rgb(0xffffff).opacity(0.10))
                                            .text_size(px(11.))
                                            .text_color(c.term_muted)
                                            .hover(|style| style.bg(rgb(0xffffff).opacity(0.14)))
                                            .child("清空")
                                            .on_click(cx.listener(|this, _, _, cx| this.clear_logs(cx))),
                                    ),
                            )
                            .child(div().h(px(1.)).w_full().bg(rgb(0xffffff).opacity(0.07)))
                            .child(
                                div()
                                    .id("log-scroll")
                                    .w_full()
                                    .h(px(230.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.log_scroll)
                                    .font_family("Consolas")
                                    .text_size(px(11.))
                                    .children(if self.logs.is_empty() {
                                        Some(div().text_size(px(12.)).text_color(c.term_muted).child("暂无日志 · 启动任务后将在此实时输出").into_any_element())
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
                                                let color = log_color(&level);
                                                div().text_color(color).child(line)
                                            }),
                                    ),
                            )
                    }),
            );
        div().flex().flex_col().gap_5().child(ribbon).child(body)
    }

    fn render_engine(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        let kind = self.config.engine.kind;
        let model = if self.config.engine.model.is_empty() { "—".to_string() } else { self.config.engine.model.clone() };
        let endpoint = if self.config.engine.base_url.is_empty() { "—".to_string() } else { self.config.engine.base_url.clone() };
        div()
            .flex()
            .flex_col()
            .gap_5()
            // 引擎主视觉
            .child(
                hero_card(c)
                    .child(glow(280., c.glow_a, -130., -80.))
                    .child(glow(190., c.glow_b, 70., 220.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_4()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(46.))
                                            .h(px(46.))
                                            .flex_shrink_0()
                                            .rounded(px(14.))
                                            .bg(grad(135., c.accent, c.accent2))
                                            .shadow_md()
                                            .text_color(rgb(0xffffff))
                                            .text_size(px(20.))
                                            .font_weight(FontWeight::BOLD)
                                            .child("译"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .min_w_0()
                                            .child(div().text_size(px(11.)).text_color(c.muted).child("当前翻译引擎"))
                                            .child(
                                                div()
                                                    .text_size(px(24.))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(c.text)
                                                    .child(kind.display_name()),
                                            )
                                            .child(hint(format!("模型 {model} · 端点 {endpoint}"), c)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .flex_shrink_0()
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
                            ),
                    )
                    .children(self.engine_msg.clone().map(|msg| {
                        let (color, mark) = if msg.starts_with("连接成功") || msg.starts_with("缓存预热成功") {
                            (c.success, "✓")
                        } else if msg.starts_with("连接失败") || msg.starts_with("缓存预热失败") {
                            (c.error, "✕")
                        } else if msg.starts_with("缓存预热已跳过") {
                            (c.accent, "i")
                        } else if msg.starts_with("正在") {
                            (c.accent, "…")
                        } else {
                            (c.warn, "!")
                        };
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .rounded(px(12.))
                            .bg(color.opacity(0.10))
                            .border_1()
                            .border_color(color.opacity(0.26))
                            .px_3()
                            .py_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded(px(11.))
                                    .bg(color.opacity(0.16))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(color)
                                    .child(mark),
                            )
                            .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(c.text).child(msg))
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .child(cap_chip("API Key", kind.need_api_key(), c))
                            .child(cap_chip("API ID / 账号", kind.need_api_id(), c))
                            .child(cap_chip("自定义模型", kind.need_model(), c))
                            .child(cap_chip("Base URL", kind.need_base_url() || kind.need_base_url_optional(), c))
                            .child(cap_chip("批量翻译", kind.supports_batch(), c))
                            .child(badge(format!("推荐并发 {}", kind.recommended_workers()), c.accent, c.panel.opacity(0.62), c)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(icon_tile_sm("◈", c.accent, c.accent2, c))
                                    .child(hint("切换引擎类型会载入该引擎的推荐配置与并发数。", c)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(icon_tile_sm("✦", c.accent2, c.accent, c))
                                    .child(hint("「缓存预热」：Ollama 预加载模型；DeepSeek / TokenHub 先对齐 64-token 前缀再预热。", c)),
                            ),
                    ),
            )
            // 引擎选择与凭据
            .child(
                card(c)
                    .child(section_head("◇", "引擎选择与凭据", Some("选择引擎后填写对应的 API Key、模型与端点"), c))
                    .child(field("引擎类型", Select::new(&self.engine_select).w_full(), c))
                    .children((kind == mtool_core::engine::EngineKind::Plugin).then(|| {
                        hint(
                            format!(
                                "自定义插件引擎 ID：{}（在「设置 → 插件管理」查看插件目录与清单格式）",
                                self.config.engine.plugin_id
                            ),
                            c,
                        )
                    }))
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
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(dot(c.success))
                            .child(hint("Windows 下 API Key 等敏感字段经 DPAPI 加密（enc: 前缀）后保存在本机用户目录的 config.json 中，仅当前用户可解密。", c)),
                    ),
            )
            // 引擎 B
            .child(
                card(c)
                    .child(section_head("⇄", "引擎 B", Some("双引擎 A/B 并行时使用：偶数条走 A，奇数条走 B"), c))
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
            .flex_row()
            .items_start()
            .gap_5()
            // 编辑器
            .child(
                card(c)
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(section_head("≡", "术语表", Some("每行一条：原文=译文（也支持 Tab 分隔）；# 开头为注释"), c))
                            .child(badge(format!("已解析 {count} 条"), c.accent, c.accent_soft, c)),
                    )
                    .child(Textarea::new(&self.glossary_input).w_full().h(px(430.)))
                    .child(
                        div().flex().flex_row().gap_3().items_center()
                            .child(Button::new("glossary-save").primary().label("保存术语表").on_click(cx.listener(|this, _, _, cx| {
                                this.save_config(cx);
                                cx.notify();
                            })))
                            .child(hint("翻译时仅注入与当前文本相关的术语，同一任务内保持一致。", c)),
                    ),
            )
            // 右侧统计与提示
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .w(px(320.))
                    .flex_shrink_0()
                    .child(
                        hero_card(c)
                            .child(glow(220., c.glow_a, -110., -70.))
                            .child(glow(150., c.glow_b, 110., 180.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(icon_tile_sm("≡", c.accent, c.accent2, c))
                                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child("术语生效统计")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(48.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(c.accent)
                                            .child(count.to_string()),
                                    )
                                    .child(div().pb_2().text_size(px(12.)).text_color(c.muted).child("条术语已解析")),
                            )
                            .child(hint("术语会在请求中作为上下文注入，帮助模型稳定译名、专有名词与角色名。", c)),
                    )
                    .child(
                        card(c)
                            .child(section_head("✎", "格式与技巧", None, c))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div().flex().flex_row().gap_2().items_start()
                                            .child(dot(c.accent))
                                            .child(hint("一行一条：原文=译文，例如「勇者 = 勇者」", c)),
                                    )
                                    .child(
                                        div().flex().flex_row().gap_2().items_start()
                                            .child(dot(c.accent2))
                                            .child(hint("也支持 Tab 分隔：# 开头为注释行，自动忽略", c)),
                                    )
                                    .child(
                                        div().flex().flex_row().gap_2().items_start()
                                            .child(dot(c.cyan))
                                            .child(hint("仅匹配当前文本中出现的原文条目，控制提示词长度", c)),
                                    )
                                    .child(
                                        div().flex().flex_row().gap_2().items_start()
                                            .child(dot(c.success))
                                            .child(hint("同一翻译任务内术语保持一致；修改后需重新保存任务", c)),
                                    ),
                            ),
                    ),
            )
    }

    fn render_quality(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        let issues = self.quality_issues.clone();
        let semantic_issues = self.semantic_issues.clone();

        let empty_state = |glyph: &'static str, text: &'static str, c: Colors| -> AnyElement {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .h(px(240.))
                .w_full()
                .child(div().text_size(px(28.)).text_color(c.faint.opacity(0.6)).child(glyph))
                .child(hint(text, c))
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap_5()
            // 两个扫描入口
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_5()
                    .child(
                        card(c)
                            .flex_1()
                            .min_w_0()
                            .child(section_head("✓", "规则质量检测", Some("对当前输入文件执行规则扫描：换行丢失、译文过短、拒绝/错误模式、占位符丢失、英文/日语残留等。"), c))
                            .child(
                                div().flex().flex_row().gap_3().items_center().flex_wrap()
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
                            .flex_1()
                            .min_w_0()
                            .child(section_head("◎", "语义校准扫描", Some("汉字预检 + Embedding 相似度（0.75×余弦 + 0.25×汉字匹配度），仅列出 0.40 ≤ 相似度 < 阈值的疑似误译/未译条目。"), c))
                            .child(
                                div().flex().flex_row().gap_3().items_center().flex_wrap()
                                    .child(
                                        Button::new("run-semantic")
                                            .outline()
                                            .label(if self.semantic_running { "扫描中..." } else { "语义校准扫描" })
                                            .disabled(self.semantic_running)
                                            .on_click(cx.listener(|this, _, _, cx| this.run_semantic_scan(cx))),
                                    )
                                    .children(self.semantic_msg.clone().map(|msg| hint(msg, c))),
                            )
                            .child(faint("阈值与向量模型在「设置 → 语义校准」中配置。", c)),
                    ),
            )
            // 结果双栏
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_5()
                    .child(
                        card(c)
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(section_head("▤", "规则问题列表", None, c))
                                    .child(badge(
                                        format!("{} 条", issues.len()),
                                        if issues.is_empty() { c.muted } else { c.warn },
                                        if issues.is_empty() { c.panel_alt } else { c.warn.opacity(0.10) },
                                        c,
                                    )),
                            )
                            .child(
                                div()
                                    .id("quality-list")
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .h(px(380.))
                                    .overflow_y_scroll()
                                    .children(if issues.is_empty() {
                                        Some(empty_state("✓", "暂无规则问题（点击「检测当前文件」）", c))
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
                                            .rounded(px(10.))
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
                                                    .child(div().text_size(px(12.)).text_color(c.warn).font_weight(FontWeight::SEMIBOLD).child(issue.reason.clone())),
                                            )
                                            .child(div().text_size(px(12.)).text_color(c.muted).child(format!("原文：{}", issue.source)))
                                            .child(div().text_size(px(12.)).text_color(c.text).child(format!("译文：{}", issue.target)))
                                    })),
                            ),
                    )
                    .child(
                        card(c)
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(section_head("◎", "语义疑似列表", None, c))
                                    .child(badge(
                                        format!("{} 条", semantic_issues.len()),
                                        if semantic_issues.is_empty() { c.muted } else { c.error },
                                        if semantic_issues.is_empty() { c.panel_alt } else { c.error.opacity(0.10) },
                                        c,
                                    )),
                            )
                            .child(
                                div()
                                    .id("semantic-list")
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .h(px(380.))
                                    .overflow_y_scroll()
                                    .children(if semantic_issues.is_empty() {
                                        Some(empty_state("◎", "暂无语义疑似条目（点击「语义校准扫描」）", c))
                                    } else {
                                        None
                                    })
                                    .children(semantic_issues.iter().enumerate().map(|(idx, issue)| {
                                        div()
                                            .id(("sem-issue", idx))
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .p_3()
                                            .rounded(px(10.))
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
                                                    .child(badge(
                                                        format!("相似度 {:.3}", issue.similarity),
                                                        c.error,
                                                        c.error.opacity(0.10),
                                                        c,
                                                    )),
                                            )
                                            .child(div().text_size(px(12.)).text_color(c.muted).child(format!("原文：{}", issue.source)))
                                            .child(div().text_size(px(12.)).text_color(c.text).child(format!("译文：{}", issue.target)))
                                    })),
                            ),
                    ),
            )
    }

    fn render_toolbox(&mut self, c: Colors, cx: &mut Context<Self>) -> Div {
        let action_btn = |id: &'static str, label: &'static str, primary: bool, disabled: bool, cx: &mut Context<Self>, f: fn(&mut TranslatorApp, &mut Context<Self>)| {
            let btn = if primary { Button::new(id).primary() } else { Button::new(id).outline() };
            btn.small().label(label).disabled(disabled).on_click(cx.listener(move |this, _, _, cx| f(this, cx)))
        };
        let running = self.tool_running;
        div()
            .flex()
            .flex_col()
            .gap_5()
            // 顶部横幅
            .child(
                hero_card(c)
                    .child(glow(220., c.glow_a, 300., 560.))
                    .child(glow(140., c.glow_b, 280., 760.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .child(icon_tile("⚒", c.accent, c.accent2, c))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(c.text).child("Rust 原生工具箱"))
                                    .child(div().text_size(px(12.)).text_color(c.muted).child("原 Python 插件已全部重写为 Rust：提取 / 内嵌汉化 / XUnity 注入 / 万能本地化与 XP3，全部在后台线程执行。")),
                            )
                            .child(div().flex_1())
                            .child(badge("提取器", c.accent, c.accent_soft, c))
                            .child(badge("RPG 内嵌", c.accent2, c.accent2.opacity(0.12), c))
                            .child(badge("XUnity", c.cyan, c.cyan.opacity(0.12), c))
                            .child(badge("XP3", c.success, c.success.opacity(0.12), c)),
                    ),
            )
            // 输入路径卡
            .child(
                card(c)
                    .child(section_head("▤", "游戏目录", Some("选择游戏根目录；提取结果默认写入 _mtool_output，内嵌/写回操作会自动处理备份与原位覆写"), c))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap_3()
                            .child(field("游戏根目录（Unity / RPG Maker / 文本游戏均可）", Input::new(&self.tool_dir_input).w_full(), c))
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("tool-choose-dir").outline().small().label("选择目录")
                                        .on_click(cx.listener(|this, _, _, cx| this.choose_tool_dir(cx))),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap_3()
                            .child(field("译文 JSON（RPG 内嵌 / XUnity 注入 / 万能写回时使用）", Input::new(&self.tool_trans_input).w_full(), c))
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("tool-choose-trans").outline().small().label("选择 JSON")
                                        .on_click(cx.listener(|this, _, _, cx| this.choose_tool_translation(cx))),
                                ),
                            ),
                    )
                    .child(faint("说明：原 Python 版依赖的 UnityPy / AssetRipper / pylivemaker 与第三方 SExtractor 规则未随迁，Rust 版内置引擎覆盖 Unity / RPGMV / JSON / CSV / TXT / Krkr_Reg 与未加密 XP3。", c)),
            )
            // 三大工具卡
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_5()
                    .child(
                        card(c)
                            .flex_1()
                            .min_w_0()
                            .child(section_head("⌕", "识别与提取", Some("识别引擎类型，提取游戏内可翻译文本"), c))
                            .child(
                                div().flex().flex_col().gap_3()
                                    .child(
                                        div().flex().flex_row().gap_2().flex_wrap()
                                            .child(action_btn("tool-detect", "识别引擎", true, running, cx, |a, cx| a.tool_detect(cx)))
                                            .child(action_btn("tool-extract-text", "文本提取", false, running, cx, |a, cx| a.tool_extract_text(cx)))
                                            .child(action_btn("tool-univ-extract", "万能提取", false, running, cx, |a, cx| a.tool_universal_extract(cx))),
                                    )
                                    .child(faint("文本提取 → _mtool_output/extracted.json；万能提取 → _mtool_output/universal_template.json", c)),
                            ),
                    )
                    .child(
                        card(c)
                            .flex_1()
                            .min_w_0()
                            .child(section_head("⇄", "内嵌与写回", Some("RPG Maker 译文写回与万能本地化写回"), c))
                            .child(
                                div().flex().flex_col().gap_3()
                                    .child(
                                        div().flex().flex_row().gap_2().flex_wrap()
                                            .child(action_btn("tool-embed-rpg", "RPG 内嵌汉化", true, running, cx, |a, cx| a.tool_embed_rpgmaker(cx)))
                                            .child(action_btn("tool-restore-rpg", "恢复备份", false, running, cx, |a, cx| a.tool_restore_rpgmaker(cx)))
                                            .child(action_btn("tool-univ-inject", "万能写回", false, running, cx, |a, cx| a.tool_universal_inject(cx))),
                                    )
                                    .child(faint("RPG 首次写回前自动备份到 _data_backup；万能写回输出到 _mtool_output/localized", c)),
                            ),
                    )
                    .child(
                        card(c)
                            .flex_1()
                            .min_w_0()
                            .child(section_head("▶", "Unity XUnity", Some("部署 BepInEx / AutoTranslator、注入译文并启动"), c))
                            .child(
                                div().flex().flex_col().gap_3()
                                    .child(
                                        div().flex().flex_row().gap_2().flex_wrap()
                                            .child(action_btn("tool-xunity", "部署并注入", true, running, cx, |a, cx| a.tool_xunity_deploy(cx)))
                                            .child(action_btn("tool-launch", "启动游戏", false, running, cx, |a, cx| a.tool_launch_game(cx))),
                                    )
                                    .child(faint("模板来自 plugins/xunity_template；非 ASCII 路径自动创建 junction 兼容入口", c)),
                            ),
                    ),
            )
            // 输出面板
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(c.term_border)
                    .bg(c.term_bg)
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(dot(if self.tool_running { c.warn } else { c.success }))
                            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(c.term_text).child("输出日志"))
                            .child(div().flex_1())
                            .child(div().text_size(px(11.)).text_color(c.term_muted).child(self.tool_msg.clone().unwrap_or_else(|| "等待操作".into()))),
                    )
                    .child(div().h(px(1.)).w_full().bg(rgb(0xffffff).opacity(0.07)))
                    .child(
                        div()
                            .id("tool-log-scroll")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .w_full()
                            .h(px(190.))
                            .overflow_y_scroll()
                            .font_family("Consolas")
                            .text_size(px(11.5))
                            .children(if self.tool_logs.is_empty() {
                                Some(div().text_color(c.term_muted).child("暂无输出 · 在上方选择工具开始执行").into_any_element())
                            } else {
                                None
                            })
                            .children(self.tool_logs.iter().cloned().map(|line| {
                                let color = if line.starts_with('✖') || line.contains("[错误]") {
                                    c.error
                                } else if line.starts_with('▶') || line.contains("[提示]") {
                                    c.cyan
                                } else {
                                    c.term_text
                                };
                                div().text_color(color).child(line)
                            })),
                    ),
            )
    }

    fn render_settings(&mut self, _window: &mut Window, c: Colors, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap_5()
            // 左列：常规设置
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .flex_1()
                    .min_w_0()
                    // 外观与输出
                    .child(
                        card(c)
                            .child(section_head("◐", "外观与输出", None, c))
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
                    // 语义校准
                    .child(
                        card(c)
                            .child(section_head("◎", "语义校准", Some("开启后翻译完成阶段自动执行语义校准，疑似问题条目会强制送入 LLM 精修"), c))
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
                    // WebHook
                    .child(
                        card(c)
                            .child(section_head("⇢", "WebHook 通知", Some("任务结束后推送翻译结果；留空 URL 则不发送"), c))
                            .child(
                                div().flex().flex_row().gap_3()
                                    .child(field("WebHook URL", Input::new(&self.webhook_url_input).w_full(), c))
                                    .child(field("类型（generic / dingtalk / wecom）", Input::new(&self.webhook_type_input).w_full(), c)),
                            ),
                    )
                    // 配置与更新
                    .child(
                        card(c)
                            .child(section_head("↻", "配置导入导出与更新", Some("导出时 API Key 会替换为 ***；导入时 *** 自动保留当前密钥"), c))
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
                    ),
            )
            // 右列：插件、存储与关于
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .w(px(360.))
                    .flex_shrink_0()
                    // 插件管理
                    .child(
                        card(c)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(section_head("⚙", "插件管理", None, c))
                                    .child(Button::new("refresh-plugins").ghost().small().label("刷新").on_click(cx.listener(|this, _, _, cx| this.refresh_plugins(cx)))),
                            )
                            .child(hint("全部插件均为 Rust 原生可执行文件：plugins/<目录>/plugin.json 声明 id/name/kind(engine|tool)/command/args/timeout_secs；示例引擎走 stdin/stdout JSON 协议，「工具箱」页可直接调用提取、内嵌与万能本地化。", c))
                            .children(self.plugin_msg.clone().map(|msg| hint(msg, c)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .children(if self.plugin_infos.is_empty() {
                                        Some(inset(c).child(hint("未发现插件（可点击「刷新」重新扫描）", c)).into_any_element())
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
                                            .rounded(px(12.))
                                            .border_1()
                                            .border_color(c.border)
                                            .bg(c.panel_alt)
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(icon_tile_sm(
                                                        if p.legacy_python {
                                                            "◌"
                                                        } else if p.kind == mtool_core::plugin::PluginKind::Engine {
                                                            "译"
                                                        } else {
                                                            "⚙"
                                                        },
                                                        if p.legacy_python { c.warn } else { c.accent },
                                                        c.accent2,
                                                        c,
                                                    ))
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
                                                        if p.legacy_python { c.warn.opacity(0.10) } else { c.accent_soft },
                                                        c,
                                                    )),
                                            )
                                            .child(div().text_size(px(12.)).text_color(c.muted).child(p.description.clone()))
                                            .child(faint(p.id.clone(), c))
                                    })),
                            ),
                    )
                    // 存储位置
                    .child(
                        card(c)
                            .child(section_head("▤", "存储位置", None, c))
                            .child(kv_row("配置文件", mtool_app::AppConfig::config_path().display().to_string(), c))
                            .child(kv_row("翻译缓存", mtool_app::AppConfig::cache_path().display().to_string(), c))
                            .child(kv_row("断点进度", "输入文件同目录下的 <文件名>.progress.json".to_string(), c)),
                    )
                    // 关于
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_5()
                            .rounded(px(16.))
                            .border_1()
                            .border_color(c.accent.opacity(0.25))
                            .bg(grad(135., c.accent.opacity(0.12), c.accent2.opacity(0.06)))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(dot(c.accent))
                                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c.text).child("MTool Translator v2.1")),
                            )
                            .child(hint("使用 Rust 与 GPUI（gpui-kit）重写自 Python 版 MTool-Translator-K。", c))
                            .child(hint("13 种内置引擎 + 命令插件引擎：谷歌、必应、MyMemory、百度、有道、DeepL、Azure、腾讯、阿里、IBM Watson、OpenAI 兼容、Gemini、Ollama、插件引擎。", c))
                            .child(faint("原 Python 插件已全部重构为 Rust（mtool-plugins：提取 / 内嵌 / XUnity / 万能本地化 / XP3），不再依赖 Python 运行时。", c)),
                    ),
            )
    }
}