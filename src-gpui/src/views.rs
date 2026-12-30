//! 界面渲染：单窗口工作台壳层 + 各 pane（工作台 / 工具箱 / 引擎配置 / 术语表 / 质量检测 / 设置）。
//!
//! 遵循 CLAUDE.md 的设计约束：
//! - 颜色、圆角、间距、字号、布局尺寸全部来自 `crate::theme::Tokens`，组件代码不出现裸数值；
//! - 单窗口工作台：左侧导航切换 pane，主区是唯一内容滚动所有者（`pane_scroll`）；
//! - 每行只保留一个可见主操作，次要命令收进 `DropdownMenu`（触发按钮常驻可见）；
//! - 统一状态表达（运行中 / 完成 / 已停止 / 失败 / 空 / 禁用），图标全部使用 Lucide；
//! - 可点击元素统一走 Button / 下拉项（箭头光标、Tab 可聚焦、Enter/Space 可触发）。

use crate::app::{Pane, StartTranslation, TranslatorApp};
use crate::theme::{TextTokenExt, Tokens};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use mtool_app::runner::LogLevel;

// ==================== 基础设计组件（全部由 token 驱动） ====================

/// 语义状态色调：运行中 / 信息 / 成功 / 警告 / 失败 / 中性。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Neutral,
    Info,
    Running,
    Success,
    Warning,
    Danger,
}

impl Tone {
    /// 文本 / 图标前景色（浅色主题下已做可读性加深）。
    fn fg(self, t: &Tokens) -> Hsla {
        match self {
            Tone::Neutral => t.muted_fg,
            Tone::Info | Tone::Running => t.info_fg,
            Tone::Success => t.success_fg,
            Tone::Warning => t.warning_fg,
            Tone::Danger => t.danger_fg,
        }
    }

    /// 原始语义色（用于圆点、边框与浅底色）。
    fn raw(self, t: &Tokens) -> Hsla {
        match self {
            Tone::Neutral => t.muted,
            Tone::Info | Tone::Running => t.info,
            Tone::Success => t.success,
            Tone::Warning => t.warning,
            Tone::Danger => t.danger,
        }
    }

    fn icon(self) -> IconName {
        match self {
            Tone::Neutral | Tone::Info => IconName::Info,
            Tone::Running => IconName::LoaderCircle,
            Tone::Success => IconName::CircleCheck,
            Tone::Warning => IconName::TriangleAlert,
            Tone::Danger => IconName::CircleX,
        }
    }
}

fn dot(color: Hsla, t: &Tokens) -> Div {
    div()
        .w(t.dot_size())
        .h(t.dot_size())
        .rounded(t.r_full)
        .bg(color)
        .flex_shrink_0()
}

/// 卡片：唯一的常规内容容器。
fn card(t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.s_md)
        .p(t.s_lg)
        .rounded(t.r_xl)
        .border_1()
        .border_color(t.border)
        .bg(t.card)
}

/// 内嵌面板：卡片内的次级分组（配置子项、统计格、列表条目）。
fn panel(t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.s_sm)
        .p(t.s_md)
        .rounded(t.r_lg)
        .border_1()
        .border_color(t.border)
        .bg(t.subtle)
}

fn divider(t: &Tokens) -> Div {
    div().w_full().border_t_1().border_color(t.border)
}

/// 卡片标题区：标题（md 半粗）+ 可选说明（xs 弱化）。
fn section_head(t: &Tokens, title: &'static str, subtitle: Option<&'static str>) -> Div {
    let mut col = div()
        .flex()
        .flex_col()
        .gap(t.s_xxs)
        .min_w_0()
        .child(
            div()
                .text_token(&t.text_md)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(title),
        );
    if let Some(s) = subtitle {
        col = col.child(div().text_token(&t.text_xs).text_color(t.muted_fg).child(s));
    }
    col
}

fn hint(text: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .text_token(&t.text_xs)
        .text_color(t.muted_fg)
        .child(text.into())
}

fn faint(text: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .text_token(&t.text_xs)
        .text_color(t.muted_fg.opacity(0.75))
        .child(text.into())
}

/// 带说明文字的字段（占满剩余宽度）。
fn field(label: impl Into<SharedString>, input: impl IntoElement, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.s_xs)
        .flex_1()
        .min_w_0()
        .child(div().text_token(&t.text_xs).text_color(t.muted_fg).child(label.into()))
        .child(input)
}

/// 固定宽度的字段（宽度只接受布局 token）。
fn col_field(label: impl Into<SharedString>, input: impl IntoElement, width: Pixels, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.s_xs)
        .w(width)
        .flex_shrink_0()
        .child(div().text_token(&t.text_xs).text_color(t.muted_fg).child(label.into()))
        .child(input)
}

fn kv_row(label: &'static str, value: String, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(t.s_md)
        .items_start()
        .child(
            div()
                .w(t.label_width())
                .flex_shrink_0()
                .text_token(&t.text_xs)
                .text_color(t.muted_fg)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_token(&t.text_xs)
                .text_color(t.fg)
                .child(value),
        )
}

/// 状态徽标（纯文本）。
fn pill(text: impl Into<SharedString>, tone: Tone, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(t.s_xs)
        .px(t.s_sm)
        .py(t.s_xxs)
        .rounded(t.r_full)
        .bg(if tone == Tone::Neutral {
            t.subtle
        } else {
            tone.raw(t).opacity(0.12)
        })
        .border_1()
        .border_color(if tone == Tone::Neutral {
            t.border
        } else {
            tone.raw(t).opacity(0.28)
        })
        .text_token(&t.text_xs)
        .text_color(tone.fg(t))
        .child(text.into())
}

/// 带状态圆点的徽标。
fn pill_with_dot(text: impl Into<SharedString>, tone: Tone, t: &Tokens) -> Div {
    let color = tone.raw(t);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(t.s_xs)
        .px(t.s_sm)
        .py(t.s_xxs)
        .rounded(t.r_full)
        .bg(if tone == Tone::Neutral {
            t.subtle
        } else {
            tone.raw(t).opacity(0.12)
        })
        .border_1()
        .border_color(if tone == Tone::Neutral {
            t.border
        } else {
            tone.raw(t).opacity(0.28)
        })
        .text_token(&t.text_xs)
        .text_color(tone.fg(t))
        .child(dot(color, t))
        .child(text.into())
}

/// 带 Lucide 图标的徽标。
fn pill_with_icon(text: impl Into<SharedString>, icon: IconName, tone: Tone, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(t.s_xs)
        .px(t.s_sm)
        .py(t.s_xxs)
        .rounded(t.r_full)
        .bg(if tone == Tone::Neutral {
            t.subtle
        } else {
            tone.raw(t).opacity(0.12)
        })
        .border_1()
        .border_color(if tone == Tone::Neutral {
            t.border
        } else {
            tone.raw(t).opacity(0.28)
        })
        .text_token(&t.text_xs)
        .text_color(tone.fg(t))
        .child(Icon::new(icon).xsmall())
        .child(text.into())
}

/// 一致的状态提示条：语义色图标 + 语义色边框，文本保持正文色以保证可读性。
fn state_note(tone: Tone, msg: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(t.s_sm)
        .w_full()
        .px(t.s_md)
        .py(t.s_sm)
        .rounded(t.r_md)
        .bg(tone.raw(t).opacity(0.08))
        .border_1()
        .border_color(tone.raw(t).opacity(0.30))
        .child(Icon::new(tone.icon()).xsmall().mt(t.s_xxs).text_color(tone.fg(t)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_token(&t.text_sm)
                .text_color(t.fg)
                .child(msg.into()),
        )
}

/// 统一的空状态：Lucide 图标 + 弱化说明，居中展示。
fn empty_state(icon: IconName, text: &'static str, height: Pixels, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(t.s_sm)
        .w_full()
        .h(height)
        .child(Icon::new(icon).large().text_color(t.muted_fg.opacity(0.6)))
        .child(hint(text, t))
}

/// 引擎能力徽标：满足为成功色 + Check，不需要为中性色 + Minus。
fn cap_chip(label: &'static str, ok: bool, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(t.s_xs)
        .px(t.s_sm)
        .py(t.s_xxs)
        .rounded(t.r_full)
        .bg(if ok { t.success.opacity(0.10) } else { t.subtle })
        .border_1()
        .border_color(if ok { t.success.opacity(0.28) } else { t.border })
        .text_token(&t.text_xs)
        .text_color(if ok { t.success_fg } else { t.muted_fg })
        .child(Icon::new(if ok { IconName::Check } else { IconName::Minus }).xsmall())
        .child(label)
}

/// 侧栏导航项：Button ghost + selected 态，箭头光标，Tab 可聚焦，Enter/Space 可触发。
fn nav_item(pane: Pane, active: bool, idx: usize, t: &Tokens, cx: &mut Context<TranslatorApp>) -> Button {
    let text_color = if active { t.sidebar_accent_fg } else { t.sidebar_fg };
    Button::new(("nav", idx))
        .ghost()
        .selected(active)
        .w_full()
        .h(t.s_xxl)
        .px(t.s_sm)
        .rounded(t.r_md)
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(t.s_sm)
                .child(Icon::new(pane.icon()).small().text_color(text_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_token(&t.text_sm)
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(text_color)
                        .child(pane.title()),
                )
                .children(active.then(|| dot(t.sidebar_accent_fg, t))),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.pane = pane;
            cx.notify();
            // 切换 pane 后把焦点交还根元素，保持快捷键上下文一致
            window.focus(&this.focus_handle, cx);
        }))
}

impl TranslatorApp {
    /// 顶栏与进度卡片共用的任务状态（运行中 / 失败 / 已停止 / 已完成 / 就绪）。
    fn job_state(&self) -> (Tone, &'static str) {
        if self.job_running {
            (Tone::Running, "运行中")
        } else if self.last_job_failed {
            (Tone::Danger, "失败")
        } else if self.summary.as_ref().is_some_and(|s| s.output_path.is_empty()) {
            (Tone::Warning, "已停止")
        } else if self.summary.is_some() {
            (Tone::Success, "已完成")
        } else {
            (Tone::Neutral, "就绪")
        }
    }
}

// ==================== 壳层与渲染入口 ====================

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

        let t = Tokens::from_app(cx);
        let pane = self.pane;

        let body: AnyElement = match pane {
            Pane::Workbench => self.render_workbench(&t, cx).into_any_element(),
            Pane::Toolbox => self.render_toolbox(&t, cx).into_any_element(),
            Pane::Engine => self.render_engine(&t, cx).into_any_element(),
            Pane::Glossary => self.render_glossary(&t, cx).into_any_element(),
            Pane::Quality => self.render_quality(&t, cx).into_any_element(),
            Pane::Settings => self.render_settings(&t, cx).into_any_element(),
        };

        let (state_tone, state_label) = self.job_state();

        div()
            .id("mtool-root")
            // 焦点所有者：根元素；键盘上下文 "Mtool" 上绑定 Ctrl+Enter → StartTranslation
            .key_context("Mtool")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &StartTranslation, window, cx| {
                if this.pane == Pane::Workbench {
                    this.start_translation(window, cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(t.bg)
            .text_color(t.fg)
            .font_family(t.font_sans.clone())
            .text_size(t.text_sm.size)
            .line_height(t.text_sm.line_height)
            // ---------- 集成式标题栏（品牌 / 拖动 / 窗口控制，替代原生系统标题栏） ----------
            .child(self.render_title_bar(window, &t))
            // ---------- 标题栏下方：侧边导航 + 主工作区 ----------
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
            // ---------- 侧边导航（持久工作台） ----------
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(t.sidebar_width())
                    .h_full()
                    .flex_shrink_0()
                    .bg(t.sidebar)
                    .text_color(t.sidebar_fg)
                    .border_r_1()
                    .border_color(t.sidebar_border)
                    // 导航（pane 切换，非页面跳转）
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_xxs)
                            .px(t.s_sm)
                            .py(t.s_md)
                            .child(
                                div()
                                    .px(t.s_sm)
                                    .pb(t.s_xs)
                                    .text_token(&t.text_xs)
                                    .text_color(t.muted_fg)
                                    .child("工作区"),
                            )
                            .children(Pane::ALL.into_iter().enumerate().map(|(idx, p)| {
                                nav_item(p, p == pane, idx, &t, cx)
                            })),
                    )
                    .child(div().flex_1())
                    // 底部：当前引擎摘要
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_xs)
                            .mx(t.s_md)
                            .mb(t.s_sm)
                            .p(t.s_md)
                            .rounded(t.r_md)
                            .border_1()
                            .border_color(t.sidebar_border)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(t.s_xs)
                                    .child(dot(t.success, &t))
                                    .child(
                                        div()
                                            .text_token(&t.text_xs)
                                            .text_color(t.muted_fg)
                                            .child("当前翻译引擎"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_token(&t.text_sm)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.sidebar_fg)
                                    .child(self.config.engine.kind.display_name()),
                            )
                            .child(
                                div()
                                    .text_token(&t.text_xs)
                                    .text_color(t.muted_fg)
                                    .child(if self.config.engine.model.is_empty() {
                                        "默认模型".to_string()
                                    } else {
                                        self.config.engine.model.clone()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .px(t.s_lg)
                            .pb(t.s_md)
                            .text_token(&t.text_xs)
                            .text_color(t.muted_fg)
                            .child("配置保存在 %APPDATA%\\MTool-Translator"),
                    ),
            )
            // ---------- 主工作区 ----------
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    // 顶栏：标题 + 引擎 / 任务状态 + 主题切换
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(t.s_lg)
                            .px(t.s_xl)
                            .py(t.s_lg)
                            .border_b_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(t.s_xxs)
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_token(&t.text_xl)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(pane.title()),
                                    )
                                    .child(
                                        div()
                                            .text_token(&t.text_sm)
                                            .text_color(t.muted_fg)
                                            .child(pane.subtitle()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(t.s_sm)
                                    .flex_shrink_0()
                                    .child(pill_with_icon(
                                        self.config.engine.kind.display_name(),
                                        IconName::Cpu,
                                        Tone::Neutral,
                                        &t,
                                    ))
                                    .child(pill_with_dot(state_label, state_tone, &t))
                                    .child(
                                        Button::new("theme-toggle")
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(if self.dark_mode {
                                                IconName::Sun
                                            } else {
                                                IconName::Moon
                                            }))
                                            .label(if self.dark_mode { "浅色" } else { "深色" })
                                            .tooltip("切换浅色 / 深色主题")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let next = !this.dark_mode;
                                                this.set_dark_mode(next, window, cx);
                                            })),
                                    ),
                            ),
                    )
                    // 内容区：滚动所有者 pane_scroll
                    .child(
                        div()
                            .id("pane-body")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.pane_scroll)
                            .px(t.s_xl)
                            .py(t.s_lg)
                            .child(body),
                    ),
            )
            )
    }
}

impl TranslatorApp {
    /// 集成式标题栏：左侧品牌标记 + 中间拖动区 + 右侧最小化 / 最大化或还原 / 关闭按钮。
    /// 窗口使用 `appears_transparent` 隐藏原生标题栏，标题栏融入应用界面，不再与内容分离。
    fn render_title_bar(&self, window: &Window, t: &Tokens) -> Div {
        let maximized = window.is_maximized();
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(t.titlebar_height())
            .flex_shrink_0()
            .bg(t.bg)
            // 品牌区：与侧栏同宽同色，形成一体化顶栏
            .child(
                div()
                    .id("titlebar-brand")
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .h_full()
                    .w(t.sidebar_width())
                    .flex_shrink_0()
                    .pl(t.s_lg)
                    .pr(t.s_md)
                    .bg(t.sidebar)
                    .text_color(t.sidebar_fg)
                    .border_r_1()
                    .border_b_1()
                    .border_color(t.sidebar_border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(t.titlebar_logo())
                            .h(t.titlebar_logo())
                            .flex_shrink_0()
                            .rounded(t.r_md)
                            .bg(t.primary)
                            .text_color(t.primary_fg)
                            .child(Icon::new(IconName::Languages).small()),
                    )
                    .child(
                        div()
                            .text_token(&t.text_md)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("MTool Studio"),
                    )
                    .child(pill("v2.1", Tone::Neutral, t)),
            )
            // 拖动区：空白区域由系统命中测试负责拖动窗口与双击最大化
            .child(
                div()
                    .id("titlebar-drag")
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .h_full()
                    .pl(t.s_xl)
                    .child(
                        div()
                            .text_token(&t.text_xs)
                            .text_color(t.muted_fg)
                            .child("Localization Workbench"),
                    ),
            )
            // 窗口控制按钮
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h_full()
                    .flex_shrink_0()
                    .child(Self::window_control_button(
                        "titlebar-min",
                        IconName::WindowMinimize,
                        WindowControlArea::Min,
                        false,
                        t,
                    ))
                    .child(Self::window_control_button(
                        "titlebar-max",
                        if maximized {
                            IconName::WindowRestore
                        } else {
                            IconName::WindowMaximize
                        },
                        WindowControlArea::Max,
                        false,
                        t,
                    ))
                    .child(Self::window_control_button(
                        "titlebar-close",
                        IconName::WindowClose,
                        WindowControlArea::Close,
                        true,
                        t,
                    )),
            )
    }

    /// 窗口控制按钮：融入主题的扁平标题栏按钮。
    /// Windows 下由系统非客户区命中测试处理点击（HTMINBUTTON / HTMAXBUTTON / HTCLOSE）；
    /// 其他平台（本地调试）走普通点击回调。
    fn window_control_button(
        id: &'static str,
        icon: IconName,
        area: WindowControlArea,
        close: bool,
        t: &Tokens,
    ) -> Stateful<Div> {
        let hover_bg = if close { t.danger_solid } else { t.hover };
        let base_fg = t.muted_fg;
        let hover_fg = if close { t.on_danger } else { t.fg };
        div()
            .id(id)
            .role(Role::Button)
            .group(id)
            .flex()
            .items_center()
            .justify_center()
            .w(t.window_control_width())
            .h_full()
            .flex_shrink_0()
            .hover(move |style| style.bg(hover_bg))
            .window_control_area(area)
            .when(cfg!(not(target_os = "windows")), |this| {
                this.on_click(move |_, window, _| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    WindowControlArea::Close => window.remove_window(),
                    _ => {}
                })
            })
            // 直接使用 svg 元素并挂 group_hover：图标颜色才能随整个按钮的悬停状态变化
            .child(
                svg()
                    .path(icon.path())
                    .flex_shrink_0()
                    .size(t.text_md.size)
                    .text_color(base_fg)
                    .group_hover(id, move |style| style.text_color(hover_fg)),
            )
    }
}

/// 流水线摘要中的元信息格（label + value + Lucide 图标，中性底色）。
fn meta_cell(t: &Tokens, label: &'static str, value: String, icon: IconName) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(t.s_sm)
        .flex_1()
        .min_w(t.field_medium())
        .p(t.s_sm)
        .rounded(t.r_md)
        .bg(t.subtle)
        .border_1()
        .border_color(t.border)
        .child(Icon::new(icon).small().text_color(t.muted_fg))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.s_xxs)
                .min_w_0()
                .child(div().text_token(&t.text_xs).text_color(t.muted_fg).child(label))
                .child(
                    div()
                        .text_token(&t.text_sm)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(value),
                ),
        )
}

/// 进度统计格。
fn stat_tile(t: &Tokens, label: &'static str, value: String, value_color: Hsla) -> Div {
    panel(t)
        .flex_1()
        .min_w(t.field_narrow())
        .gap(t.s_xxs)
        .child(
            div()
                .text_token(&t.text_lg)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(value),
        )
        .child(div().text_token(&t.text_xs).text_color(t.muted_fg).child(label))
}

// ==================== 工作台 pane ====================

impl TranslatorApp {
    fn render_workbench(&mut self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = self.collect_config(cx);
        let app = cx.entity();

        // ---------- 流水线摘要 ----------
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
        let output_suffix = if cfg.output_suffix.trim().is_empty() {
            ".translated.json".to_string()
        } else {
            cfg.output_suffix.clone()
        };

        let pipeline_card = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .flex_wrap()
                    .child(section_head(t, "本地化流水线", Some("从输入到输出的完整链路")))
                    .children(
                        self.doc_summary
                            .as_ref()
                            .map(|s| pill(format!("待译 {} 条 · 共 {} 条", s.pending, s.total), Tone::Info, t)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(t.s_sm)
                    .child(meta_cell(t, "语言方向", lang_value, IconName::Languages))
                    .child(meta_cell(t, "翻译引擎", engine_value, IconName::Cpu))
                    .child(meta_cell(t, "智能增强", enhancements, IconName::Sparkles))
                    .child(meta_cell(t, "输出文件", output_suffix, IconName::FileText)),
            );

        // ---------- 输入文件 ----------
        let input_card = card(t)
            .child(section_head(
                t,
                "输入文件",
                Some("MTool 导出的 ManualTransFile.json 或已有译文 JSON"),
            ))
            .child(Input::new(&self.input_path).w_full())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .child(
                        Button::new("pick-file")
                            .primary()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("选择文件")
                            .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
                    )
                    // 次要命令收进 DropdownMenu（触发按钮常驻可见）
                    .child(
                        Button::new("input-more")
                            .outline()
                            .label("更多")
                            .icon(Icon::new(IconName::Ellipsis))
                            .dropdown_menu({
                                let app = app.clone();
                                move |menu, _window, _cx| {
                                    let a = app.clone();
                                    menu.item(
                                        PopupMenuItem::new("读取统计")
                                            .icon(Icon::new(IconName::RefreshCw))
                                            .on_click(move |_, window, cx| {
                                                let a = a.clone();
                                                a.update(cx, |this, cx| {
                                                    this.refresh_file_summary(window, cx);
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                }
                            }),
                    ),
            )
            .child(match self.file_summary.clone() {
                Some(summary) if summary.starts_with("读取失败") => state_note(Tone::Danger, summary, t),
                Some(summary) => state_note(Tone::Success, summary, t),
                None => state_note(
                    Tone::Neutral,
                    "选择文件后点击「更多 → 读取统计」，可查看条目数、已译/待译与预估费用。",
                    t,
                ),
            });

        // ---------- 翻译配置 ----------
        let engine_note = format!(
            "模型 {} · 端点 {}",
            if cfg.engine.model.is_empty() { "—" } else { cfg.engine.model.as_str() },
            if cfg.engine.base_url.is_empty() { "—" } else { cfg.engine.base_url.as_str() },
        );
        let config_card = card(t)
            .child(section_head(t, "翻译配置", Some("语言方向、当前引擎与并发参数")))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .items_end()
                    .child(field("源语言", Select::new(&self.source_select).w_full(), t))
                    .child(field("目标语言", Select::new(&self.target_select).w_full(), t)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_md)
                    .p(t.s_md)
                    .rounded(t.r_lg)
                    .bg(t.subtle)
                    .border_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_xxs)
                            .min_w_0()
                            .child(
                                div()
                                    .text_token(&t.text_sm)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(format!(
                                        "{} · 并发 {}",
                                        cfg.engine.kind.display_name(),
                                        cfg.max_workers
                                    )),
                            )
                            .child(hint(engine_note, t)),
                    )
                    .child(
                        Button::new("goto-engine")
                            .outline()
                            .small()
                            .icon(Icon::new(IconName::Settings2))
                            .label("配置引擎")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pane = Pane::Engine;
                                cx.notify();
                                window.focus(&this.focus_handle, cx);
                            })),
                    ),
            )
            .child(divider(t))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(t.s_md)
                    .child(col_field(
                        "并发数",
                        Input::new(&self.workers_input).w_full(),
                        t.field_narrow(),
                        t,
                    ))
                    .child(col_field(
                        "最大重试",
                        Input::new(&self.retry_input).w_full(),
                        t.field_narrow(),
                        t,
                    ))
                    .child(col_field(
                        "单条分段字符数",
                        Input::new(&self.chunk_input).w_full(),
                        t.field_medium(),
                        t,
                    ))
                    .child(col_field(
                        "LLM 批量条数",
                        Input::new(&self.batch_input).w_full().disabled(!self.batch_enabled),
                        t.field_narrow(),
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_md)
                    .child(
                        Switch::new("batch-enabled")
                            .checked(self.batch_enabled)
                            .label("批量翻译模式")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.batch_enabled = *checked;
                                cx.notify();
                            })),
                    )
                    .child(hint("一次请求翻译多条，适合 LLM 引擎；其余引擎自动逐条。", t)),
            )
            .child(divider(t))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(t.s_lg)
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
            );

        // ---------- 高级流程 ----------
        let advanced_card = card(t)
            .child(section_head(
                t,
                "高级流程",
                Some("多引擎并行、LLM 精修与 Embedding 智能免翻"),
            ))
            // 双引擎
            .child(
                panel(t)
                    .child(
                        Switch::new("dual-enabled")
                            .checked(self.dual_cb)
                            .label("双引擎 A/B 并行")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.dual_cb = *checked;
                                cx.notify();
                            })),
                    )
                    .child(hint("偶数条走引擎 A、奇数条走引擎 B，共享同一 Prompt Cache 身份并发翻译。", t))
                    .children(self.dual_cb.then(|| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_md)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(t.s_md)
                                    .items_end()
                                    .child(field(
                                        "引擎 B 类型",
                                        Select::new(&self.engine_b_select).w_full(),
                                        t,
                                    ))
                                    .child(col_field(
                                        "并发",
                                        Input::new(&self.b_workers_input).w_full(),
                                        t.field_narrow(),
                                        t,
                                    ))
                                    .child(col_field(
                                        "批量条数",
                                        Input::new(&self.b_batch_input).w_full(),
                                        t.field_narrow(),
                                        t,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(t.s_md)
                                    .child(field("API Key", Input::new(&self.b_api_key_input).w_full(), t))
                                    .child(field("模型", Input::new(&self.b_model_input).w_full(), t)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(t.s_md)
                                    .child(field("Base URL", Input::new(&self.b_base_url_input).w_full(), t))
                                    .child(field("账号标识（按需）", Input::new(&self.b_api_id_input).w_full(), t)),
                            )
                    })),
            )
            // LLM 精修
            .child(
                panel(t)
                    .child(
                        Switch::new("refine-enabled")
                            .checked(self.refine_cb)
                            .label("LLM 精修低分译文")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.refine_cb = *checked;
                                cx.notify();
                            })),
                    )
                    .child(hint("翻译完成后按质量分筛选低分译文，用 LLM 重新润色并校验后采纳。", t))
                    .children(self.refine_cb.then(|| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_md)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(t.s_md)
                                    .child(col_field(
                                        "分数阈值",
                                        Input::new(&self.refine_threshold_input).w_full(),
                                        t.field_narrow(),
                                        t,
                                    ))
                                    .child(col_field(
                                        "并发",
                                        Input::new(&self.refine_workers_input).w_full(),
                                        t.field_narrow(),
                                        t,
                                    ))
                                    .child(col_field(
                                        "每批最大字符",
                                        Input::new(&self.refine_batch_chars_input).w_full(),
                                        t.field_medium(),
                                        t,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(t.s_md)
                                    .child(field("LLM Base URL", Input::new(&self.refine_base_input).w_full(), t))
                                    .child(field("API Key", Input::new(&self.refine_key_input).w_full(), t)),
                            )
                            .child(field("精修模型", Input::new(&self.refine_model_input).w_full(), t))
                            .child(field(
                                "精修提示词",
                                Textarea::new(&self.refine_prompt_input)
                                    .w_full()
                                    .h(t.prompt_editor_height()),
                                t,
                            ))
                    })),
            )
            // Embedding 免翻
            .child(
                panel(t)
                    .child(
                        Switch::new("embed-enabled")
                            .checked(self.embed_cb)
                            .label("Embedding 智能免翻")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.embed_cb = *checked;
                                cx.notify();
                            })),
                    )
                    .child(hint("用 Ollama 向量模型识别资源名、内部标识符等无需翻译的条目并跳过。", t))
                    .children(self.embed_cb.then(|| {
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(t.s_md)
                            .child(field("Ollama 地址", Input::new(&self.embed_url_input).w_full(), t))
                            .child(field(
                                "Embedding 模型",
                                Input::new(&self.embed_model_input).w_full(),
                                t,
                            ))
                            .child(col_field(
                                "相似度阈值",
                                Input::new(&self.embed_threshold_input).w_full(),
                                t.field_narrow(),
                                t,
                            ))
                    })),
            )
            .child(hint("提示：语义校准（Embedding 源译相似度扫描）与 WebHook 通知在「设置」面板配置。", t));

        // ---------- 右栏：任务进度 + 上次任务 + 运行日志 ----------
        let total = self.progress.total.max(1);
        let percent = ((self.progress.done as f32 / total as f32) * 100.0).clamp(0.0, 100.0);
        let done = self.progress.done;
        let failed = self.progress.failed;
        let skipped = self.progress.skipped;
        let (state_tone, state_label) = self.job_state();
        let paused = self.job.as_ref().map(|j| j.is_paused()).unwrap_or(false);
        let has_result = self.summary.is_some() || self.last_job_failed;
        let start_label = if has_result { "重新翻译" } else { "开始翻译" };
        let start_icon = if has_result { IconName::RotateCw } else { IconName::Play };
        let status_line = if self.status_text == state_label {
            state_label.to_string()
        } else {
            format!("{state_label} · {}", self.status_text)
        };

        let mut progress_card = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .child(section_head(t, "任务进度", None))
                    .child(pill(format!("{done}/{}", self.progress.total), Tone::Neutral, t)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(t.s_sm)
                    .child(
                        div()
                            .text_token(&t.text_xl)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(format!("{percent:.0}%")),
                    )
                    .child(div().text_token(&t.text_xs).text_color(t.muted_fg).child("整体完成度")),
            )
            .child(Progress::new("job-progress").value(percent).w_full())
            .child(state_note(state_tone, status_line, t))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(t.s_sm)
                    .child(stat_tile(
                        t,
                        "失败",
                        failed.to_string(),
                        if failed > 0 { t.danger_fg } else { t.fg },
                    ))
                    .child(stat_tile(t, "跳过", skipped.to_string(), t.fg))
                    .child(stat_tile(t, "缓存命中", self.progress.cache_hits.to_string(), t.fg))
                    .child(stat_tile(
                        t,
                        "速率（条/秒）",
                        format!("{:.2}", self.progress.rate_per_sec),
                        t.fg,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.s_xxs)
                    .child(hint(
                        format!(
                            "已译字符 {} · 用时 {:.1}s · 预计剩余 {}",
                            self.progress.translated_chars,
                            self.progress.elapsed_ms as f64 / 1000.0,
                            match self.progress.eta_secs {
                                Some(eta) => format!("{}分{}秒", eta / 60, eta % 60),
                                None => "—".to_string(),
                            }
                        ),
                        t,
                    ))
                    .children(self.progress.dual.then(|| {
                        hint(
                            format!(
                                "引擎 A {}/失败{} · 引擎 B {}/失败{}",
                                self.progress.a_done,
                                self.progress.a_failed,
                                self.progress.b_done,
                                self.progress.b_failed
                            ),
                            t,
                        )
                    }))
                    .children((self.progress.prompt_cache.requests > 0).then(|| {
                        hint(
                            format!(
                                "Prompt Cache 命中率 {:.1}% · 输入 {} / 缓存读 {} / 输出 {} tokens",
                                self.progress.prompt_cache.hit_rate() * 100.0,
                                self.progress.prompt_cache.prompt,
                                self.progress.prompt_cache.cache_read,
                                self.progress.prompt_cache.completion,
                            ),
                            t,
                        )
                    })),
            )
            .child(divider(t));

        // 每行只保留一个可见主操作：运行中显示「暂停/继续」；空闲显示「开始翻译/重新翻译」。
        // 次要命令（停止任务 / 保存设置）收进「更多操作」下拉菜单。
        if self.job_running {
            let pause_label = if paused { "继续" } else { "暂停" };
            let pause_icon = if paused { IconName::Play } else { IconName::Pause };
            progress_card = progress_card
                .child(
                    Button::new("task-primary")
                        .primary()
                        .w_full()
                        .icon(Icon::new(pause_icon))
                        .label(pause_label)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(t.s_sm)
                        .child(
                            Button::new("task-more")
                                .outline()
                                .small()
                                .label("更多操作")
                                .icon(Icon::new(IconName::Ellipsis))
                                .dropdown_menu({
                                    let app = app.clone();
                                    move |menu, _window, _cx| {
                                        let a_stop = app.clone();
                                        let a_save = app.clone();
                                        menu.item(
                                            PopupMenuItem::new("停止任务")
                                                .icon(Icon::new(IconName::Square))
                                                .on_click(move |_, _window, cx| {
                                                    let a = a_stop.clone();
                                                    a.update(cx, |this, cx| {
                                                        this.stop_translation(cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("保存设置")
                                                .icon(Icon::new(IconName::Save))
                                                .on_click(move |_, _window, cx| {
                                                    let a = a_save.clone();
                                                    a.update(cx, |this, cx| {
                                                        this.save_config(cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                    }
                                }),
                        )
                        .child(hint(if paused { "任务已暂停，点击「继续」恢复" } else { "任务运行中，可暂停或停止" }, t)),
                );
        } else {
            progress_card = progress_card
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(t.s_sm)
                        .child(
                            Button::new("task-primary")
                                .primary()
                                .flex_1()
                                .icon(Icon::new(start_icon))
                                .label(start_label)
                                .on_click(cx.listener(|this, _, window, cx| this.start_translation(window, cx))),
                        )
                        .child(Kbd::label(if cfg!(target_os = "macos") { "⌘ Enter" } else { "Ctrl+Enter" })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(t.s_sm)
                        .child(
                            Button::new("task-more")
                                .outline()
                                .small()
                                .label("更多操作")
                                .icon(Icon::new(IconName::Ellipsis))
                                .dropdown_menu({
                                    let app = app.clone();
                                    move |menu, _window, _cx| {
                                        let a_save = app.clone();
                                        menu.item(
                                            PopupMenuItem::new("保存设置")
                                                .icon(Icon::new(IconName::Save))
                                                .on_click(move |_, _window, cx| {
                                                    let a = a_save.clone();
                                                    a.update(cx, |this, cx| {
                                                        this.save_config(cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                    }
                                }),
                        )
                        .child(hint("开始前可在「更多操作」中保存当前配置", t)),
                );
        }

        // 上次任务摘要：复制摘要按钮常驻可见（对应「复制译文」类关键操作）。
        let summary_block = self.summary.clone().map(|s| {
            let cancelled = s.output_path.is_empty();
            let tone = if cancelled || s.failed > 0 { Tone::Warning } else { Tone::Success };
            let badge_label = if cancelled {
                "已停止"
            } else if s.failed > 0 {
                "部分失败"
            } else {
                "成功"
            };
            panel(t)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(t.s_sm)
                        .child(dot(tone.raw(t), t))
                        .child(
                            div()
                                .text_token(&t.text_sm)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child("上次任务"),
                        )
                        .child(pill(badge_label, tone, t)),
                )
                .child(hint(
                    format!(
                        "成功 {} · 失败 {} · 跳过 {} · 缓存 {} · 免翻 {} · 精修 {}",
                        s.success, s.failed, s.skipped, s.cache_hits, s.embed_skipped, s.refined
                    ),
                    t,
                ))
                .child(hint(
                    format!(
                        "语义疑似 {} · Prompt Cache {:.1}% · 预估 ¥{:.4}",
                        s.semantic_issues,
                        s.prompt_cache.hit_rate() * 100.0,
                        s.cost_estimate
                    ),
                    t,
                ))
                .child(hint(
                    if cancelled {
                        "输出：（已停止，未写出）".to_string()
                    } else {
                        format!("输出：{}", s.output_path)
                    },
                    t,
                ))
                .child(
                    Button::new("copy-summary")
                        .outline()
                        .small()
                        .icon(Icon::new(IconName::Copy))
                        .label("复制摘要")
                        .on_click(cx.listener(|this, _, _, cx| this.copy_summary(cx))),
                )
        });

        // 运行日志
        let log_card = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.s_sm)
                            .child(Icon::new(IconName::Terminal).small().text_color(t.muted_fg))
                            .child(
                                div()
                                    .text_token(&t.text_md)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child("运行日志"),
                            )
                            .child(pill(format!("{} 条", self.logs.len()), Tone::Neutral, t)),
                    )
                    .child(
                        Button::new("log-more")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Ellipsis))
                            .tooltip("日志操作")
                            .dropdown_menu({
                                let app = app.clone();
                                move |menu, _window, _cx| {
                                    let a_copy = app.clone();
                                    let a_clear = app.clone();
                                    menu.item(
                                        PopupMenuItem::new("复制日志")
                                            .icon(Icon::new(IconName::Copy))
                                            .on_click(move |_, _window, cx| {
                                                let a = a_copy.clone();
                                                a.update(cx, |this, cx| {
                                                    this.copy_logs(cx);
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new("清空日志")
                                            .icon(Icon::new(IconName::Trash))
                                            .on_click(move |_, _window, cx| {
                                                let a = a_clear.clone();
                                                a.update(cx, |this, cx| {
                                                    this.clear_logs(cx);
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                }
                            }),
                    ),
            )
            .child(divider(t))
            .child(
                div()
                    .id("log-scroll")
                    .w_full()
                    .h(t.log_height())
                    .overflow_y_scroll()
                    .track_scroll(&self.log_scroll)
                    .flex()
                    .flex_col()
                    .gap(t.s_xxs)
                    .font_family(t.font_mono.clone())
                    .text_token(&t.text_mono)
                    .children(if self.logs.is_empty() {
                        Some(
                            empty_state(
                                IconName::Terminal,
                                "暂无日志 · 启动任务后将在此实时输出",
                                t.log_height(),
                                t,
                            )
                            .into_any_element(),
                        )
                    } else {
                        None
                    })
                    .children(
                        self.logs
                            .iter()
                            .skip(self.logs.len().saturating_sub(400))
                            .map(|(level, line)| {
                                let color = match level {
                                    LogLevel::Info => t.fg,
                                    LogLevel::Success => t.success_fg,
                                    LogLevel::Warn => t.warning_fg,
                                    LogLevel::Error => t.danger_fg,
                                };
                                div().text_color(color).child(line.clone())
                            }),
                    ),
            );

        div()
            .id("workbench-pane")
            .key_context("Workbench")
            .flex()
            .flex_col()
            .gap(t.s_lg)
            .child(pipeline_card)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(t.s_lg)
                    // 左栏：配置
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_lg)
                            .flex_1()
                            .min_w_0()
                            .child(input_card)
                            .child(config_card)
                            .child(advanced_card),
                    )
                    // 右栏：任务进度 / 上次任务 / 运行日志
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.s_lg)
                            .w(t.aside_width())
                            .flex_shrink_0()
                            .child(progress_card)
                            .children(summary_block)
                            .child(log_card),
                    ),
            )
    }
}

// ==================== 通用提示辅助 ====================

/// 单行图标 + 说明文字（中性）。
fn icon_hint(icon: IconName, text: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(t.s_xs)
        .child(Icon::new(icon).xsmall().mt(t.s_xxs).text_color(t.muted_fg))
        .child(div().flex_1().min_w_0().text_token(&t.text_xs).text_color(t.muted_fg).child(text.into()))
}

/// 术语技巧行：圆点 + 说明。
fn tip_row(text: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(t.s_sm)
        .child(dot(t.muted_fg, t).mt(t.s_xs))
        .child(div().flex_1().min_w_0().text_token(&t.text_sm).text_color(t.muted_fg).child(text.into()))
}

/// 引擎测试 / 缓存预热反馈：按消息前缀映射为统一的语义状态。
fn engine_msg_note(msg: &str, t: &Tokens) -> Div {
    let tone = if msg.starts_with("连接成功") || msg.starts_with("缓存预热成功") {
        Tone::Success
    } else if msg.starts_with("连接失败") || msg.starts_with("缓存预热失败") {
        Tone::Danger
    } else if msg.starts_with("缓存预热已跳过") {
        Tone::Info
    } else if msg.starts_with("正在") {
        Tone::Running
    } else {
        Tone::Warning
    };
    state_note(tone, msg.to_string(), t)
}

fn quality_msg_note(msg: &str, t: &Tokens) -> Div {
    let tone = if msg.contains("读取失败") {
        Tone::Danger
    } else if msg.starts_with("请先") {
        Tone::Warning
    } else {
        Tone::Info
    };
    state_note(tone, msg.to_string(), t)
}

fn semantic_msg_note(msg: &str, t: &Tokens) -> Div {
    let tone = if msg.contains("读取失败") {
        Tone::Danger
    } else if msg.starts_with("请先") || msg.contains("无法") {
        Tone::Warning
    } else if msg.contains("扫描中") {
        Tone::Running
    } else if msg.contains("完成") {
        Tone::Success
    } else {
        Tone::Info
    };
    state_note(tone, msg.to_string(), t)
}

fn generic_msg_note(msg: &str, t: &Tokens) -> Div {
    let tone = if msg.contains("失败") || msg.contains("错误") {
        Tone::Danger
    } else if msg.contains("正在") {
        Tone::Running
    } else if msg.contains("已保存") || msg.contains("成功") || msg.contains("完成") || msg.contains("已导入") || msg.contains("已导出") || msg.contains("已复制") || msg.contains("最新版本") || msg.contains("发现新版本") {
        Tone::Success
    } else if msg.contains("未发现") || msg.contains("暂无") {
        Tone::Neutral
    } else {
        Tone::Info
    };
    state_note(tone, msg.to_string(), t)
}

// ==================== 引擎配置 pane ====================

impl TranslatorApp {
    fn render_engine(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let kind = self.config.engine.kind;
        let model = if self.config.engine.model.is_empty() {
            "—".to_string()
        } else {
            self.config.engine.model.clone()
        };
        let endpoint = if self.config.engine.base_url.is_empty() {
            "—".to_string()
        } else {
            self.config.engine.base_url.clone()
        };
        let app = cx.entity();

        let overview = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_md)
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.s_md)
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(t.logo_size())
                                    .h(t.logo_size())
                                    .flex_shrink_0()
                                    .rounded(t.r_md)
                                    .bg(t.primary)
                                    .text_color(t.primary_fg)
                                    .child(Icon::new(IconName::Cpu).small()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(t.s_xxs)
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_token(&t.text_xs)
                                            .text_color(t.muted_fg)
                                            .child("当前翻译引擎"),
                                    )
                                    .child(
                                        div()
                                            .text_token(&t.text_lg)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(kind.display_name()),
                                    )
                                    .child(hint(format!("模型 {model} · 端点 {endpoint}"), t)),
                            ),
                    )
                    // 单一主操作：测试连接；次要命令「缓存预热」收进「更多」下拉
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.s_sm)
                            .flex_shrink_0()
                            .child(
                                Button::new("test-conn")
                                    .primary()
                                    .icon(Icon::new(IconName::Zap))
                                    .label("测试连接")
                                    .on_click(cx.listener(|this, _, window, cx| this.test_connection(window, cx))),
                            )
                            .child(
                                Button::new("engine-more")
                                    .outline()
                                    .label("更多")
                                    .icon(Icon::new(IconName::Ellipsis))
                                    .dropdown_menu({
                                        let app = app.clone();
                                        move |menu, _window, _cx| {
                                            let a = app.clone();
                                            menu.item(
                                                PopupMenuItem::new("缓存预热")
                                                    .icon(Icon::new(IconName::RefreshCw))
                                                    .on_click(move |_, _window, cx| {
                                                        let a = a.clone();
                                                        a.update(cx, |this, cx| {
                                                            this.warmup_prompt_cache(cx);
                                                            cx.notify();
                                                        });
                                                    }),
                                            )
                                        }
                                    }),
                            ),
                    ),
            )
            .children(self.engine_msg.clone().map(|msg| engine_msg_note(&msg, t)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(t.s_sm)
                    .child(cap_chip("API Key", kind.need_api_key(), t))
                    .child(cap_chip("API ID / 账号", kind.need_api_id(), t))
                    .child(cap_chip("自定义模型", kind.need_model(), t))
                    .child(cap_chip(
                        "Base URL",
                        kind.need_base_url() || kind.need_base_url_optional(),
                        t,
                    ))
                    .child(cap_chip("批量翻译", kind.supports_batch(), t))
                    .child(pill(format!("推荐并发 {}", kind.recommended_workers()), Tone::Info, t)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.s_xs)
                    .child(icon_hint(
                        IconName::Info,
                        "切换引擎类型会载入该引擎的推荐配置与并发数。",
                        t,
                    ))
                    .child(icon_hint(
                        IconName::Info,
                        "「缓存预热」：Ollama 预加载模型；DeepSeek / TokenHub 先对齐 64-token 前缀再预热。",
                        t,
                    )),
            );

        let credentials = card(t)
            .child(section_head(
                t,
                "引擎选择与凭据",
                Some("选择引擎后填写对应的 API Key、模型与端点"),
            ))
            .child(field("引擎类型", Select::new(&self.engine_select).w_full(), t))
            .children((kind == mtool_core::engine::EngineKind::Plugin).then(|| {
                icon_hint(
                    IconName::Puzzle,
                    format!(
                        "自定义插件引擎 ID：{}（在「设置 → 插件管理」查看插件目录与清单格式）",
                        self.config.engine.plugin_id
                    ),
                    t,
                )
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .child(field("API Key", Input::new(&self.api_key_input).w_full(), t))
                    .child(field(
                        "API ID / AppID / SecretId / Region（按引擎需要）",
                        Input::new(&self.api_id_input).w_full(),
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .child(field(
                        "模型名称（OpenAI 兼容 / Gemini / Ollama）",
                        Input::new(&self.model_input).w_full(),
                        t,
                    ))
                    .child(field("Base URL", Input::new(&self.base_url_input).w_full(), t)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .items_end()
                    .child(field(
                        "邮箱（仅 MyMemory 可选）",
                        Input::new(&self.email_input).w_full(),
                        t,
                    ))
                    .child(col_field(
                        "超时秒数",
                        Input::new(&self.timeout_input).w_full(),
                        t.field_medium(),
                        t,
                    )),
            )
            .child(field(
                "CF Worker 代理池（逗号分隔，仅谷歌/必应使用，留空直连）",
                Input::new(&self.proxies_input).w_full(),
                t,
            ))
            .child(icon_hint(
                IconName::ShieldCheck,
                "Windows 下 API Key 等敏感字段经 DPAPI 加密（enc: 前缀）后保存在本机用户目录的 config.json 中，仅当前用户可解密。",
                t,
            ));

        let engine_b = card(t)
            .child(section_head(
                t,
                "引擎 B",
                Some("双引擎 A/B 并行时使用：偶数条走 A，奇数条走 B"),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .items_end()
                    .child(field(
                        "引擎 B 类型",
                        Select::new(&self.engine_b_select).w_full(),
                        t,
                    ))
                    .child(col_field(
                        "并发",
                        Input::new(&self.b_workers_input).w_full(),
                        t.field_narrow(),
                        t,
                    ))
                    .child(col_field(
                        "批量条数",
                        Input::new(&self.b_batch_input).w_full(),
                        t.field_narrow(),
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .child(field("API Key", Input::new(&self.b_api_key_input).w_full(), t))
                    .child(field(
                        "API ID / AppID / SecretId（按引擎需要）",
                        Input::new(&self.b_api_id_input).w_full(),
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .child(field("模型名称", Input::new(&self.b_model_input).w_full(), t))
                    .child(field("Base URL", Input::new(&self.b_base_url_input).w_full(), t)),
            );

        div()
            .flex()
            .flex_col()
            .gap(t.s_lg)
            .child(overview)
            .child(credentials)
            .child(engine_b)
            // 单一可见主操作：保存设置（pane 切换由侧栏导航承担，不提供「返回工作台」跳转按钮）
            .child(
                div().flex().flex_row().items_center().gap(t.s_sm).child(
                    Button::new("engine-save")
                        .primary()
                        .icon(Icon::new(IconName::Save))
                        .label("保存设置")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_config(cx);
                            cx.notify();
                        })),
                ),
            )
    }

    // ==================== 术语表 pane ====================

    fn render_glossary(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let count = self.collect_config(cx).glossary_terms().len();
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(t.s_lg)
            // 编辑器
            .child(
                card(t)
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(t.s_sm)
                            .flex_wrap()
                            .child(section_head(
                                t,
                                "术语表",
                                Some("每行一条：原文=译文（也支持 Tab 分隔）；# 开头为注释"),
                            ))
                            .child(pill(format!("已解析 {count} 条"), Tone::Info, t)),
                    )
                    .child(Textarea::new(&self.glossary_input).w_full().h(t.editor_height()))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.s_md)
                            .flex_wrap()
                            .child(
                                Button::new("glossary-save")
                                    .primary()
                                    .icon(Icon::new(IconName::Save))
                                    .label("保存术语表")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_config(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(hint("翻译时仅注入与当前文本相关的术语，同一任务内保持一致。", t)),
                    ),
            )
            // 右侧统计与提示
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.s_lg)
                    .w(t.aside_width())
                    .flex_shrink_0()
                    .child(
                        card(t)
                            .child(section_head(t, "术语生效统计", None))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_baseline()
                                    .gap(t.s_sm)
                                    .child(
                                        div()
                                            .text_token(&t.text_xl)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(count.to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_token(&t.text_sm)
                                            .text_color(t.muted_fg)
                                            .child("条术语已解析"),
                                    ),
                            )
                            .child(hint(
                                "术语会在请求中作为上下文注入，帮助模型稳定译名、专有名词与角色名。",
                                t,
                            )),
                    )
                    .child(
                        card(t)
                            .child(section_head(t, "格式与技巧", None))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(t.s_sm)
                                    .child(tip_row("一行一条：原文=译文，例如「勇者 = 勇者」", t))
                                    .child(tip_row("也支持 Tab 分隔：# 开头为注释行，自动忽略", t))
                                    .child(tip_row("仅匹配当前文本中出现的原文条目，控制提示词长度", t))
                                    .child(tip_row("同一翻译任务内术语保持一致；修改后需重新保存任务", t)),
                            ),
                    ),
            )
    }

    // ==================== 质量检测 pane ====================

    fn render_quality(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let issues = self.quality_issues.clone();
        let semantic_issues = self.semantic_issues.clone();

        let rule_card = card(t).flex_1().min_w_0()
            .child(section_head(
                t,
                "规则质量检测",
                Some("对当前输入文件执行规则扫描：换行丢失、译文过短、拒绝/错误模式、占位符丢失、英文/日语残留等。"),
            ))
            .child(
                Button::new("run-quality")
                    .primary()
                    .icon(Icon::new(IconName::ScanSearch))
                    .label("检测当前文件")
                    .on_click(cx.listener(|this, _, _, cx| this.run_quality_check(cx))),
            )
            .children(self.quality_msg.clone().map(|msg| quality_msg_note(&msg, t)));

        let semantic_card = card(t).flex_1().min_w_0()
            .child(section_head(
                t,
                "语义校准扫描",
                Some("汉字预检 + Embedding 相似度（0.75×余弦 + 0.25×汉字匹配度），仅列出 0.40 ≤ 相似度 < 阈值的疑似误译/未译条目。"),
            ))
            .child(
                Button::new("run-semantic")
                    .outline()
                    .icon(Icon::new(IconName::ScanLine))
                    .label(if self.semantic_running { "扫描中..." } else { "语义校准扫描" })
                    .disabled(self.semantic_running)
                    .on_click(cx.listener(|this, _, _, cx| this.run_semantic_scan(cx))),
            )
            .children(self.semantic_msg.clone().map(|msg| semantic_msg_note(&msg, t)))
            .child(faint("阈值与向量模型在「设置 → 语义校准」中配置。", t));

        let rule_list = card(t)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .child(section_head(t, "规则问题列表", None))
                    .child(pill(
                        format!("{} 条", issues.len()),
                        if issues.is_empty() { Tone::Neutral } else { Tone::Warning },
                        t,
                    )),
            )
            .child(
                div()
                    .id("quality-list")
                    .flex()
                    .flex_col()
                    .gap(t.s_sm)
                    .h(t.list_height())
                    .overflow_y_scroll()
                    .track_scroll(&self.quality_scroll)
                    .children(if issues.is_empty() {
                        Some(
                            empty_state(
                                IconName::ListChecks,
                                "暂无规则问题（点击「检测当前文件」）",
                                t.list_height(),
                                t,
                            )
                            .into_any_element(),
                        )
                    } else {
                        None
                    })
                    .children(issues.iter().enumerate().map(|(idx, issue)| {
                        panel(t)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(t.s_sm)
                                    .child(pill(format!("#{}", idx + 1), Tone::Neutral, t))
                                    .child(
                                        div()
                                            .text_token(&t.text_sm)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.warning_fg)
                                            .child(issue.reason.clone()),
                                    ),
                            )
                            .child(hint(format!("原文：{}", issue.source), t))
                            .child(
                                div()
                                    .text_token(&t.text_sm)
                                    .text_color(t.fg)
                                    .child(format!("译文：{}", issue.target)),
                            )
                    })),
            );

        let semantic_list = card(t)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .child(section_head(t, "语义疑似列表", None))
                    .child(pill(
                        format!("{} 条", semantic_issues.len()),
                        if semantic_issues.is_empty() { Tone::Neutral } else { Tone::Danger },
                        t,
                    )),
            )
            .child(
                div()
                    .id("semantic-list")
                    .flex()
                    .flex_col()
                    .gap(t.s_sm)
                    .h(t.list_height())
                    .overflow_y_scroll()
                    .track_scroll(&self.semantic_scroll)
                    .children(if semantic_issues.is_empty() {
                        Some(
                            empty_state(
                                IconName::ScanLine,
                                "暂无语义疑似条目（点击「语义校准扫描」）",
                                t.list_height(),
                                t,
                            )
                            .into_any_element(),
                        )
                    } else {
                        None
                    })
                    .children(semantic_issues.iter().enumerate().map(|(idx, issue)| {
                        panel(t)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(t.s_sm)
                                    .child(pill(format!("#{}", idx + 1), Tone::Neutral, t))
                                    .child(pill(format!("相似度 {:.3}", issue.similarity), Tone::Danger, t)),
                            )
                            .child(hint(format!("原文：{}", issue.source), t))
                            .child(
                                div()
                                    .text_token(&t.text_sm)
                                    .text_color(t.fg)
                                    .child(format!("译文：{}", issue.target)),
                            )
                    })),
            );

        div()
            .flex()
            .flex_col()
            .gap(t.s_lg)
            // 两个扫描入口
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(t.s_lg)
                    .child(rule_card)
                    .child(semantic_card),
            )
            // 结果双栏
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(t.s_lg)
                    .child(rule_list)
                    .child(semantic_list),
            )
    }
}

/// 工具箱操作按钮：固定为 Button 组件（箭头光标、Tab 可聚焦、Enter/Space 可触发）。
fn tool_button(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    disabled: bool,
    action: fn(&mut TranslatorApp, &mut Context<TranslatorApp>),
    cx: &mut Context<TranslatorApp>,
) -> Button {
    Button::new(id)
        .primary()
        .icon(Icon::new(icon))
        .label(label)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
}

/// 工具箱「更多」下拉：把同一张工具卡的次要动作收进 DropdownMenu。
fn tool_more_menu(
    id: &'static str,
    disabled: bool,
    items: Vec<(&'static str, IconName, fn(&mut TranslatorApp, &mut Context<TranslatorApp>))>,
    app: Entity<TranslatorApp>,
) -> impl IntoElement {
    Button::new(id)
        .outline()
        .icon(Icon::new(IconName::Ellipsis))
        .label("更多")
        .disabled(disabled)
        .dropdown_menu(move |menu, _window, _cx| {
            let mut menu = menu;
            for (label, icon, action) in &items {
                let a = app.clone();
                let action = *action;
                menu = menu.item(
                    PopupMenuItem::new(*label)
                        .icon(Icon::new(*icon))
                        .on_click(move |_, _window, cx| {
                            let a = a.clone();
                            a.update(cx, |this, cx| {
                                action(this, cx);
                                cx.notify();
                            });
                        }),
                );
            }
            menu
        })
}

// ==================== 工具箱 pane ====================

impl TranslatorApp {
    fn render_toolbox(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let running = self.tool_running;
        let app = cx.entity();

        let (tool_tone, tool_label) = if self.tool_running {
            (Tone::Running, "运行中")
        } else if let Some(msg) = &self.tool_msg {
            if msg.contains("失败") || msg.contains("不存在") || msg.contains("请先") || msg.contains("请选择") {
                (Tone::Warning, "需要处理")
            } else if msg.contains("完成") || msg.contains("已恢复") {
                (Tone::Success, "已完成")
            } else {
                (Tone::Info, "就绪")
            }
        } else {
            (Tone::Neutral, "等待操作")
        };

        // 工具卡 1：识别与提取
        let detect_card = card(t)
            .flex_1()
            .min_w(t.field_medium() * 2.0)
            .child(section_head(t, "识别与提取", Some("识别引擎类型，提取游戏内可翻译文本")))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .flex_wrap()
                    .child(tool_button(
                        "tool-detect",
                        "识别引擎",
                        IconName::Search,
                        running,
                        |a, cx| a.tool_detect(cx),
                        cx,
                    ))
                    .child(tool_more_menu(
                        "tool-detect-more",
                        running,
                        vec![
                            ("文本提取", IconName::FileText, (|a: &mut TranslatorApp, cx: &mut Context<TranslatorApp>| a.tool_extract_text(cx)) as fn(&mut TranslatorApp, &mut Context<TranslatorApp>)),
                            ("万能提取", IconName::WandSparkles, (|a: &mut TranslatorApp, cx: &mut Context<TranslatorApp>| a.tool_universal_extract(cx)) as fn(&mut TranslatorApp, &mut Context<TranslatorApp>)),
                        ],
                        app.clone(),
                    )),
            )
            .child(faint(
                "文本提取 → _mtool_output/extracted.json；万能提取 → _mtool_output/universal_template.json",
                t,
            ));

        // 工具卡 2：内嵌与写回
        let embed_card = card(t)
            .flex_1()
            .min_w(t.field_medium() * 2.0)
            .child(section_head(t, "内嵌与写回", Some("RPG Maker 译文写回与万能本地化写回")))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .flex_wrap()
                    .child(tool_button(
                        "tool-embed-rpg",
                        "RPG 内嵌汉化",
                        IconName::Package,
                        running,
                        |a, cx| a.tool_embed_rpgmaker(cx),
                        cx,
                    ))
                    .child(tool_more_menu(
                        "tool-embed-more",
                        running,
                        vec![
                            ("恢复备份", IconName::Undo2, (|a: &mut TranslatorApp, cx: &mut Context<TranslatorApp>| a.tool_restore_rpgmaker(cx)) as fn(&mut TranslatorApp, &mut Context<TranslatorApp>)),
                            ("万能写回", IconName::Layers, (|a: &mut TranslatorApp, cx: &mut Context<TranslatorApp>| a.tool_universal_inject(cx)) as fn(&mut TranslatorApp, &mut Context<TranslatorApp>)),
                        ],
                        app.clone(),
                    )),
            )
            .child(faint(
                "RPG 首次写回前自动备份到 _data_backup；万能写回输出到 _mtool_output/localized",
                t,
            ));

        // 工具卡 3：Unity XUnity
        let xunity_card = card(t)
            .flex_1()
            .min_w(t.field_medium() * 2.0)
            .child(section_head(t, "Unity XUnity", Some("部署 BepInEx / AutoTranslator、注入译文并启动")))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .flex_wrap()
                    .child(tool_button(
                        "tool-xunity",
                        "部署并注入",
                        IconName::Rocket,
                        running,
                        |a, cx| a.tool_xunity_deploy(cx),
                        cx,
                    ))
                    .child(tool_more_menu(
                        "tool-xunity-more",
                        running,
                        vec![(
                            "启动游戏",
                            IconName::Play,
                            (|a: &mut TranslatorApp, cx: &mut Context<TranslatorApp>| a.tool_launch_game(cx)) as fn(&mut TranslatorApp, &mut Context<TranslatorApp>),
                        )],
                        app.clone(),
                    )),
            )
            .child(faint(
                "模板来自 plugins/xunity_template；非 ASCII 路径自动创建 junction 兼容入口",
                t,
            ));

        let summary_card = card(t).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(t.s_md)
                .flex_wrap()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.s_xxs)
                        .min_w_0()
                        .child(
                            div()
                                .text_token(&t.text_md)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child("Rust 原生工具箱"),
                        )
                        .child(
                            div()
                                .text_token(&t.text_xs)
                                .text_color(t.muted_fg)
                                .child("原 Python 插件已全部重写为 Rust：提取 / 内嵌汉化 / XUnity 注入 / 万能本地化与 XP3，全部在后台线程执行。"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(t.s_xs)
                        .flex_wrap()
                        .child(pill("提取器", Tone::Neutral, t))
                        .child(pill("RPG 内嵌", Tone::Neutral, t))
                        .child(pill("XUnity", Tone::Neutral, t))
                        .child(pill("XP3", Tone::Neutral, t)),
                ),
        );

        let paths_card = card(t)
            .child(section_head(
                t,
                "游戏目录",
                Some("选择游戏根目录；提取结果默认写入 _mtool_output，内嵌/写回操作会自动处理备份与原位覆写"),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(t.s_sm)
                    .child(field(
                        "游戏根目录（Unity / RPG Maker / 文本游戏均可）",
                        Input::new(&self.tool_dir_input).w_full(),
                        t,
                    ))
                    .child(
                        Button::new("tool-choose-dir")
                            .outline()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("选择目录")
                            .on_click(cx.listener(|this, _, _, cx| this.choose_tool_dir(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(t.s_sm)
                    .child(field(
                        "译文 JSON（RPG 内嵌 / XUnity 注入 / 万能写回时使用）",
                        Input::new(&self.tool_trans_input).w_full(),
                        t,
                    ))
                    .child(
                        Button::new("tool-choose-trans")
                            .outline()
                            .icon(Icon::new(IconName::FileText))
                            .label("选择 JSON")
                            .on_click(cx.listener(|this, _, _, cx| this.choose_tool_translation(cx))),
                    ),
            )
            .child(faint(
                "说明：原 Python 版依赖的 UnityPy / AssetRipper / pylivemaker 与第三方 SExtractor 规则未随迁，Rust 版内置引擎覆盖 Unity / RPGMV / JSON / CSV / TXT / Krkr_Reg 与未加密 XP3。",
                t,
            ));

        let log_card = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.s_sm)
                            .child(Icon::new(IconName::Terminal).small().text_color(t.muted_fg))
                            .child(
                                div()
                                    .text_token(&t.text_md)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child("输出日志"),
                            ),
                    )
                    .child(pill_with_dot(tool_label, tool_tone, t)),
            )
            .children(self.tool_msg.clone().map(|msg| state_note(tool_tone, msg, t)))
            .child(divider(t))
            .child(
                div()
                    .id("tool-log-scroll")
                    .flex()
                    .flex_col()
                    .gap(t.s_xxs)
                    .w_full()
                    .h(t.tool_log_height())
                    .overflow_y_scroll()
                    .track_scroll(&self.tool_log_scroll)
                    .font_family(t.font_mono.clone())
                    .text_token(&t.text_mono)
                    .children(if self.tool_logs.is_empty() {
                        Some(
                            empty_state(
                                IconName::Terminal,
                                "暂无输出 · 在上方选择工具开始执行",
                                t.tool_log_height(),
                                t,
                            )
                            .into_any_element(),
                        )
                    } else {
                        None
                    })
                    .children(self.tool_logs.iter().cloned().map(|line| {
                        let color = if line.contains("[错误]") {
                            t.danger_fg
                        } else if line.starts_with("[开始]") || line.contains("[提示]") {
                            t.info_fg
                        } else {
                            t.fg
                        };
                        div().text_color(color).child(line)
                    })),
            );

        div()
            .flex()
            .flex_col()
            .gap(t.s_lg)
            .child(summary_card)
            .child(paths_card)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(t.s_lg)
                    .flex_wrap()
                    .child(detect_card)
                    .child(embed_card)
                    .child(xunity_card),
            )
            .child(log_card)
    }

    // ==================== 设置 pane ====================

    fn render_settings(&mut self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let app = cx.entity();

        let appearance_card = card(t)
            .child(section_head(t, "外观与输出", None))
            .child(
                Switch::new("dark-mode")
                    .checked(self.dark_mode)
                    .label("深色模式")
                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                        this.set_dark_mode(*checked, window, cx)
                    })),
            )
            .child(field(
                "输出文件后缀（默认 .translated.json）",
                Input::new(&self.output_suffix_input).w_full(),
                t,
            ))
            .child(
                Button::new("settings-save")
                    .primary()
                    .icon(Icon::new(IconName::Save))
                    .label("保存设置")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_config(cx);
                        cx.notify();
                    })),
            )
            .children(self.settings_msg.clone().map(|msg| generic_msg_note(&msg, t)));

        let semantic_card = card(t)
            .child(section_head(
                t,
                "语义校准",
                Some("开启后翻译完成阶段自动执行语义校准，疑似问题条目会强制送入 LLM 精修"),
            ))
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
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .items_end()
                    .child(field("Ollama 地址", Input::new(&self.semantic_url_input).w_full(), t))
                    .child(field(
                        "Embedding 模型",
                        Input::new(&self.semantic_model_input).w_full(),
                        t,
                    ))
                    .child(col_field(
                        "相似度阈值（默认 0.75）",
                        Input::new(&self.semantic_threshold_input).w_full(),
                        t.field_medium(),
                        t,
                    )),
            );

        let webhook_card = card(t)
            .child(section_head(
                t,
                "WebHook 通知",
                Some("任务结束后推送翻译结果；留空 URL 则不发送"),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(t.s_md)
                    .child(field("WebHook URL", Input::new(&self.webhook_url_input).w_full(), t))
                    .child(field(
                        "类型（generic / dingtalk / wecom）",
                        Input::new(&self.webhook_type_input).w_full(),
                        t,
                    )),
            );

        let update_card = card(t)
            .child(section_head(
                t,
                "配置导入导出与更新",
                Some("导出时 API Key 会替换为 ***；导入时 *** 自动保留当前密钥"),
            ))
            // 单一可见主操作：检查更新；导出 / 导入 / 打开发布页收进「更多」下拉
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .child(
                        Button::new("check-update")
                            .primary()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label("检查更新")
                            .on_click(cx.listener(|this, _, _, cx| this.check_update(cx))),
                    )
                    .child({
                        let has_url = self.update_url.is_some();
                        Button::new("config-more")
                            .outline()
                            .label("更多")
                            .icon(Icon::new(IconName::Ellipsis))
                            .dropdown_menu({
                                let app = app.clone();
                                move |menu, _window, _cx| {
                                    let a_export = app.clone();
                                    let a_import = app.clone();
                                    let a_open = app.clone();
                                    let mut menu = menu
                                        .item(
                                            PopupMenuItem::new("导出配置（脱敏）")
                                                .icon(Icon::new(IconName::Download))
                                                .on_click(move |_, _window, cx| {
                                                    let a = a_export.clone();
                                                    a.update(cx, |this, cx| {
                                                        this.export_config(cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("导入配置")
                                                .icon(Icon::new(IconName::Upload))
                                                .on_click(move |_, _window, cx| {
                                                    let a = a_import.clone();
                                                    a.update(cx, |this, cx| {
                                                        this.choose_import_config(cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        );
                                    if has_url {
                                        menu = menu.item(
                                            PopupMenuItem::new("打开发布页")
                                                .icon(Icon::new(IconName::ExternalLink))
                                                .on_click(move |_, _window, cx| {
                                                    let a = a_open.clone();
                                                    a.update(cx, |this, cx| {
                                                        this.open_update_page(cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                }
                            })
                    }),
            )
            .children(self.update_msg.clone().map(|msg| generic_msg_note(&msg, t)));

        let plugins_card = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.s_sm)
                    .child(section_head(t, "插件管理", None))
                    .child(pill(format!("{} 个", self.plugin_infos.len()), Tone::Neutral, t)),
            )
            .child(hint(
                "全部插件均为 Rust 原生可执行文件：plugins/<目录>/plugin.json 声明 id/name/kind(engine|tool)/command/args/timeout_secs；示例引擎走 stdin/stdout JSON 协议，「工具箱」面板可直接调用提取、内嵌与万能本地化。",
                t,
            ))
            .children(self.plugin_msg.clone().map(|msg| generic_msg_note(&msg, t)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.s_sm)
                    .children(if self.plugin_infos.is_empty() {
                        Some(
                            empty_state(
                                IconName::Puzzle,
                                "未发现插件（点击下方「刷新插件」重新扫描）",
                                t.field_medium() * 2.0,
                                t,
                            )
                            .into_any_element(),
                        )
                    } else {
                        None
                    })
                    .children(self.plugin_infos.iter().map(|p| {
                        let (icon, icon_color) = if p.legacy_python {
                            (IconName::TriangleAlert, t.warning_fg)
                        } else if p.kind == mtool_core::plugin::PluginKind::Engine {
                            (IconName::Cpu, t.info_fg)
                        } else {
                            (IconName::Wrench, t.muted_fg)
                        };
                        let (kind_label, kind_tone) = if p.legacy_python {
                            ("旧版 Python".to_string(), Tone::Warning)
                        } else {
                            (format!("{:?}", p.kind).to_lowercase(), Tone::Neutral)
                        };
                        panel(t)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(t.s_sm)
                                    .child(Icon::new(icon).small().text_color(icon_color))
                                    .child(
                                        div()
                                            .text_token(&t.text_sm)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(p.name.clone()),
                                    )
                                    .child(pill(kind_label, kind_tone, t)),
                            )
                            .child(hint(p.description.clone(), t))
                            .child(faint(p.id.clone(), t))
                    })),
            )
            // 单一可见操作：刷新插件
            .child(
                Button::new("refresh-plugins")
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .label("刷新插件")
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_plugins(cx))),
            );

        let storage_card = card(t)
            .child(section_head(t, "存储位置", None))
            .child(kv_row(
                "配置文件",
                mtool_app::AppConfig::config_path().display().to_string(),
                t,
            ))
            .child(kv_row(
                "翻译缓存",
                mtool_app::AppConfig::cache_path().display().to_string(),
                t,
            ))
            .child(kv_row(
                "断点进度",
                "输入文件同目录下的 <文件名>.progress.json".to_string(),
                t,
            ));

        let about_card = card(t)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.s_sm)
                    .child(dot(t.success, t))
                    .child(
                        div()
                            .text_token(&t.text_sm)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(format!("MTool Translator v{}", mtool_core::update::APP_VERSION)),
                    ),
            )
            .child(hint("使用 Rust 与 GPUI（gpui-kit）重写自 Python 版 MTool-Translator-K。", t))
            .child(hint(
                "13 种内置引擎 + 命令插件引擎：谷歌、必应、MyMemory、百度、有道、DeepL、Azure、腾讯、阿里、IBM Watson、OpenAI 兼容、Gemini、Ollama、插件引擎。",
                t,
            ))
            .child(faint(
                "原 Python 插件已全部重构为 Rust（mtool-plugins：提取 / 内嵌 / XUnity / 万能本地化 / XP3），不再依赖 Python 运行时。",
                t,
            ));

        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(t.s_lg)
            // 左列：常规设置
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.s_lg)
                    .flex_1()
                    .min_w_0()
                    .child(appearance_card)
                    .child(semantic_card)
                    .child(webhook_card)
                    .child(update_card),
            )
            // 右列：插件、存储与关于
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.s_lg)
                    .w(t.aside_width())
                    .flex_shrink_0()
                    .child(plugins_card)
                    .child(storage_card)
                    .child(about_card),
            )
    }
}