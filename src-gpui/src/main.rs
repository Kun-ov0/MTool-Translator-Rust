// 发布构建使用 Windows GUI 子系统：双击 exe 不弹出黑色命令行窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod views;

use app::TranslatorApp;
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
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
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

            let bounds = Bounds::centered(None, size(px(1240.), px(840.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("MTool Translator".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| TranslatorApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}