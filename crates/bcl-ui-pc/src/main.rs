//! BCL 入口。
//!
//! 对应 PCL 的 `Application.xaml.vb`：初始化日志、目录、主题，然后拉起主窗口。
//!
//! 启动器是 GUI 程序：Windows 下始终隐藏控制台窗口，避免它浮在主界面之上
//! 形成"第二个窗口"。日志同时写入 `<appdata>/logs/`，排查不受影响。

#![cfg_attr(windows, windows_subsystem = "windows")]

use bcl_kernel::paths::PATHS;
use eframe::egui;
use std::io::Write as _;

fn main() -> eframe::Result {
    // 目录（日志目录要先建出来）
    if let Err(e) = PATHS.ensure() {
        // GUI 子系统下 stderr 可能无效，`eprintln!` 会 panic
        let _ = writeln!(std::io::stderr(), "创建目录失败：{e}");
    }

    // 日志：stderr + <appdata>/logs/bcl-YYYY-MM-DD.log
    bcl_kernel::logger::init(&PATHS.logs);

    log::info!("BCL {} 启动", bcl_kernel::VERSION);
    log::info!("程序目录：{}", PATHS.base.display());
    log::info!("游戏目录：{}", PATHS.game.display());
    log::info!("配置目录：{}", PATHS.appdata.display());

    // H5：窗口尺寸记忆（PCL `WindowWidth` / `WindowHeight`）
    let settings = bcl_kernel::config::Settings::load(&PATHS.appdata).ok();
    let (w, h, maximized) = settings
        .as_ref()
        .map(|s| {
            (
                s.get_i64("WindowWidth").clamp(860, 3840) as f32,
                s.get_i64("WindowHeight").clamp(540, 2160) as f32,
                s.get_bool("UiWindowMaximized"),
            )
        })
        .unwrap_or((1040.0, 660.0, false));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([w, h])
            .with_maximized(maximized)
            .with_min_inner_size([860.0, 540.0])
            // 不用系统标题栏：窗口透明，圆角由 egui 自绘背景裁出（跨平台）
            .with_decorations(false)
            .with_transparent(true)
            .with_title(format!(
                "{} — {}",
                bcl_kernel::APP_NAME,
                bcl_kernel::APP_FULL_NAME
            ))
            .with_app_id("bcl"),

        ..Default::default()
    };

    eframe::run_native(
        bcl_kernel::APP_FULL_NAME,
        options,
        Box::new(|cc| Ok(Box::new(bcl_ui_pc::App::new(cc)))),
    )
}
