//! 全局字体：内嵌 MiSans（Regular / Medium / Semibold / Bold）。
//!
//! 字体来自仓库根目录 `MiSans/MiSans/ttf/`，由 `build.rs` 规范化字重后写入
//! `OUT_DIR`，这里通过 `include_bytes!` 内嵌进可执行文件，发布版单 exe 无需
//! 额外携带字体文件。启动时把字体注册进 GPUI 文本系统，并将主题的 UI 字体族
//! 与等宽字体族统一设为 `MiSans`，界面正文、输入框、弹层与日志全部使用 MiSans。

use gpui_kit::component::Theme;
use gpui_kit::*;
use std::borrow::Cow;

/// MiSans 字体族名（四个内嵌字重共用同一字族）。
pub const FAMILY: &str = "MiSans";

const FONT_DATA: [&[u8]; 4] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/MiSans-Regular.ttf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/MiSans-Medium.ttf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/MiSans-Semibold.ttf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/MiSans-Bold.ttf")),
];

/// 注册内嵌字体并替换全局主题字体族（须在创建窗口、布局任何文字之前调用）。
pub fn install(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = FONT_DATA.iter().map(|data| Cow::Borrowed(*data)).collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("[fonts] 注册 MiSans 字体失败：{err:#}");
    }

    Theme::update(cx, |theme| {
        theme.font_family = FAMILY.into();
        theme.mono_font_family = FAMILY.into();
    });
}