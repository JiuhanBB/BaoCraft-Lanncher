//! BCL 入口。
//!
//! 对应 PCL 的 `Application.xaml.vb`：初始化日志、目录、主题，然后拉起主窗口。

use bcl_core::paths::PATHS;
use eframe::egui;

fn main() -> eframe::Result {
    // 目录（日志目录要先建出来）
    if let Err(e) = PATHS.ensure() {
        eprintln!("创建目录失败：{e}");
    }

    // 日志：stderr + <appdata>/logs/bcl-YYYY-MM-DD.log
    bcl_core::logger::init(&PATHS.logs);

    log::info!("BCL {} 启动", bcl_core::VERSION);
    log::info!("程序目录：{}", PATHS.base.display());
    log::info!("游戏目录：{}", PATHS.game.display());
    log::info!("配置目录：{}", PATHS.appdata.display());

    // H5：窗口尺寸记忆（PCL `WindowWidth` / `WindowHeight`）
    let settings = bcl_core::config::Settings::load(&PATHS.appdata).ok();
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
            .with_decorations(false)
            .with_transparent(false)
            .with_title(format!(
                "{} — {}",
                bcl_core::APP_NAME,
                bcl_core::APP_FULL_NAME
            ))
            .with_app_id("bcl"),

        ..Default::default()
    };

    eframe::run_native(
        bcl_core::APP_FULL_NAME,
        options,
        Box::new(|cc| Ok(Box::new(bcl_ui::App::new(cc)))),
    )
}
