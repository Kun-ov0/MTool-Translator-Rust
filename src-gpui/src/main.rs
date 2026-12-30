// 发布构建使用 Windows GUI 子系统：双击 exe 不弹出黑色命令行窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod fonts;
mod theme;
mod views;

use app::{StartTranslation, TranslatorApp};
use gpui_kit::component::Theme;
use gpui_kit::*;

fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .expect("create tokio runtime");
    let _guard = runtime.enter();

    gpui_kit::application()
        // 使用完整 Lucide 图标库（AllAssets），界面图标统一为 Lucide 矢量图标
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            // 快捷键绑定到根焦点上下文 "Mtool"（由 TranslatorApp 根元素持有并聚焦）
            // 静态 KeyBinding 需写显式修饰键：macOS 用 cmd，其他平台用 ctrl
            let start_keystroke = if cfg!(target_os = "macos") {
                "cmd-enter"
            } else {
                "ctrl-enter"
            };
            cx.bind_keys([KeyBinding::new(start_keystroke, StartTranslation, Some("Mtool"))]);
            let dark = mtool_app::AppConfig::load().dark_mode;
            Theme::change(
                if dark {
                    gpui_kit::component::ThemeMode::Dark
                } else {
                    gpui_kit::component::ThemeMode::Light
                },
                None,
                cx,
            );
            // 全项目字体统一为内嵌 MiSans：注册字体并把 UI / 等宽字体族都指向 MiSans
            fonts::install(cx);

            let bounds = Bounds::centered(None, size(px(1240.), px(840.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // 无边框自定义标题栏：隐藏原生系统标题栏，由应用界面顶部的集成标题栏
                // 负责品牌区、拖动区、窗口控制按钮与窗口图标（图标见图标资源 ID 1）。
                titlebar: Some(TitlebarOptions {
                    title: Some("MTool Translator".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                app_owns_titlebar_drag: true,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| TranslatorApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}