//! 设计 token 层（对应 CLAUDE.md 第 1 条「先 token，后数值」）。
//!
//! 组件代码（`views.rs`）只能通过这里的语义 token 取颜色、圆角、间距、字号与布局尺寸：
//! - 颜色角色（页面背景 / 卡片 / 文字 / 边框 / 主色 / 语义状态色 / 侧栏）来自 `gpui-kit` 的 `Theme`；
//! - 圆角、间距、排版档位直接取 `Theme::semantic_tokens()`；
//! - 少量布局宽度/高度由间距档位派生，不在组件里发明裸像素值。

use gpui_kit::component::{Colorize, TextStyleToken, Theme};
use gpui_kit::*;

/// 解析后的设计 token 快照（浅色 / 深色主题各一份，随 `cx.theme()` 实时构建）。
#[derive(Clone)]
pub struct Tokens {
    // ---- 颜色角色 ----
    pub bg: Hsla,
    pub fg: Hsla,
    pub subtle: Hsla,
    pub card: Hsla,
    pub border: Hsla,
    pub muted: Hsla,
    pub muted_fg: Hsla,
    pub primary: Hsla,
    pub primary_fg: Hsla,
    /// 语义状态色（用于边框、底色、图标底色）。
    pub success: Hsla,
    pub warning: Hsla,
    pub info: Hsla,
    pub danger: Hsla,
    /// 实心危险底色（关闭按钮 hover 等强提示场景，浅色主题为原色、深色主题加深以保证白图标对比度）。
    pub danger_solid: Hsla,
    /// 可读性修正后的语义前景色（浅色主题下向 `fg` 方向加深，用于文字与图标）。
    pub success_fg: Hsla,
    pub warning_fg: Hsla,
    pub info_fg: Hsla,
    pub danger_fg: Hsla,
    /// 危险底色上的前景色（如关闭按钮 hover 时的图标颜色，保持纯白高对比）。
    pub on_danger: Hsla,
    /// 通用 hover 底色（窗口控制按钮、轻量悬浮态）。
    pub hover: Hsla,
    pub sidebar: Hsla,
    pub sidebar_fg: Hsla,
    pub sidebar_border: Hsla,
    pub sidebar_accent_fg: Hsla,

    // ---- 间距档位 ----
    pub s_xxs: Pixels,
    pub s_xs: Pixels,
    pub s_sm: Pixels,
    pub s_md: Pixels,
    pub s_lg: Pixels,
    pub s_xl: Pixels,
    pub s_xxl: Pixels,

    // ---- 圆角档位 ----
    pub r_md: Pixels,
    pub r_lg: Pixels,
    pub r_xl: Pixels,
    pub r_full: Pixels,

    // ---- 排版档位 ----
    pub font_sans: SharedString,
    pub font_mono: SharedString,
    pub text_xs: TextStyleToken,
    pub text_sm: TextStyleToken,
    pub text_md: TextStyleToken,
    pub text_lg: TextStyleToken,
    pub text_xl: TextStyleToken,
    pub text_mono: TextStyleToken,
}

impl Tokens {
    pub fn from_theme(theme: &Theme) -> Self {
        let semantic = theme.semantic_tokens();
        let colors = semantic.colors;
        let radius = semantic.radius;
        let spacing = semantic.spacing;
        let typography = semantic.typography;
        let dark = theme.is_dark();

        // 浅色主题下语义色（黄/绿/青）直接作文字对比度不足，统一向正文色方向加深。
        let readable = |color: Hsla| -> Hsla {
            if dark {
                color
            } else {
                color.mix_oklab(theme.foreground, 0.32)
            }
        };

        Self {
            bg: colors.background,
            fg: colors.foreground,
            subtle: theme.muted,
            card: theme.popover,
            border: colors.border,
            muted: colors.muted,
            muted_fg: colors.muted_foreground,
            primary: colors.primary,
            primary_fg: colors.primary_foreground,
            success: theme.success,
            warning: theme.warning,
            info: theme.info,
            danger: theme.danger,
            danger_solid: theme.danger.darken(if dark { 0.35 } else { 0.05 }),
            success_fg: readable(theme.success),
            warning_fg: readable(theme.warning),
            info_fg: readable(theme.info),
            danger_fg: readable(theme.danger),
            on_danger: white(),
            hover: theme.secondary_hover,
            sidebar: theme.sidebar,
            sidebar_fg: theme.sidebar_foreground,
            sidebar_border: theme.sidebar_border,
            sidebar_accent_fg: theme.sidebar_accent_foreground,

            s_xxs: spacing.xxs,
            s_xs: spacing.xs,
            s_sm: spacing.sm,
            s_md: spacing.md,
            s_lg: spacing.lg,
            s_xl: spacing.xl,
            s_xxl: spacing.xxl,

            r_md: radius.md,
            r_lg: radius.lg,
            r_xl: radius.xl,
            r_full: radius.full,

            font_sans: typography.sans.clone(),
            font_mono: typography.mono.clone(),
            text_xs: typography.xs.clone(),
            text_sm: typography.sm.clone(),
            text_md: typography.md.clone(),
            text_lg: typography.lg.clone(),
            text_xl: typography.xl.clone(),
            text_mono: typography.mono_md.clone(),
        }
    }

    pub fn from_app(cx: &App) -> Self {
        Self::from_theme(Theme::global(cx))
    }

    // ---- 布局尺寸：一律由间距档位派生，组件层不出现裸 px 数值 ----

    /// 侧边导航栏宽度（6 × xxl + xl = 216px）：
    /// 贴合品牌标题（logo + 名称 + 版本徽标）与导航项内容，避免右侧留白过多。
    pub fn sidebar_width(&self) -> Pixels {
        self.s_xxl * 6.0 + self.s_xl
    }

    /// 工作台右侧栏 / 设置右侧栏宽度（11 × xxl）。
    pub fn aside_width(&self) -> Pixels {
        self.s_xxl * 11.0
    }

    /// 窄输入框宽度（3.5 × xxl）。
    pub fn field_narrow(&self) -> Pixels {
        self.s_xxl * 3.5
    }

    /// 中等输入框宽度（4.5 × xxl）。
    pub fn field_medium(&self) -> Pixels {
        self.s_xxl * 4.5
    }

    /// 键值行标签列宽度（2 × xxl）。
    pub fn label_width(&self) -> Pixels {
        self.s_xxl * 2.0
    }

    /// 运行日志滚动区高度（7.5 × xxl）。
    pub fn log_height(&self) -> Pixels {
        self.s_xxl * 7.5
    }

    /// 工具箱输出日志高度（6 × xxl）。
    pub fn tool_log_height(&self) -> Pixels {
        self.s_xxl * 6.0
    }

    /// 质量检测结果列表高度（12 × xxl）。
    pub fn list_height(&self) -> Pixels {
        self.s_xxl * 12.0
    }

    /// 术语表编辑器高度（13.5 × xxl）。
    pub fn editor_height(&self) -> Pixels {
        self.s_xxl * 13.5
    }

    /// 精修提示词输入区高度（3 × xxl）。
    pub fn prompt_editor_height(&self) -> Pixels {
        self.s_xxl * 3.0
    }

    /// 品牌 / 引擎头像方块（1.25 × xxl）。
    pub fn logo_size(&self) -> Pixels {
        self.s_xxl * 1.25
    }

    /// 状态圆点直径（0.5 × xxl）。
    pub fn dot_size(&self) -> Pixels {
        self.s_xxl * 0.5
    }

    /// 集成式标题栏高度（xxl + sm = 40px）。
    pub fn titlebar_height(&self) -> Pixels {
        self.s_xxl + self.s_sm
    }

    /// 标题栏品牌标记尺寸（lg + sm = 24px）。
    pub fn titlebar_logo(&self) -> Pixels {
        self.s_lg + self.s_sm
    }

    /// 标题栏窗口控制按钮宽度（xxl + lg = 48px）。
    pub fn window_control_width(&self) -> Pixels {
        self.s_xxl + self.s_lg
    }
}

/// 把排版 token 应用到元素：字号 + 行高 + 字重一次完成。
pub trait TextTokenExt: Styled + Sized {
    fn text_token(self, token: &TextStyleToken) -> Self {
        self.text_size(token.size)
            .line_height(token.line_height)
            .font_weight(token.weight)
    }
}

impl<E: Styled> TextTokenExt for E {}