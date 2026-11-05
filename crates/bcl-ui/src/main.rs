//! BCL 入口。
//!
//! 对应 PCL 的 `Application.xaml.vb`：初始化日志、目录、主题，然后拉起主窗口。

use bcl_core::paths::PATHS;
use eframe::egui;

fn main() -> eframe::Result {
    // 日志
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,bcl_core=debug,bcl_ui=debug"),
    )
    .format_timestamp_secs()
    .init();

    // 目录
    if let Err(e) = PATHS.ensure() {
        eprintln!("创建目录失败：{e}");
    }

    log::info!("BCL {} 启动", bcl_core::VERSION);
    log::info!("程序目录：{}", PATHS.base.display());
    log::info!("游戏目录：{}", PATHS.game.display());
    log::info!("配置目录：{}", PATHS.appdata.display());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1040.0, 660.0])
            .with_min_inner_size([860.0, 540.0])
            .with_decorations(false)
            .with_transparent(false)
            .with_title(format!("{} — {}", bcl_core::APP_NAME, bcl_core::APP_FULL_NAME))
            .with_app_id("bcl"),

        ..Default::default()
    };

    eframe::run_native(
        bcl_core::APP_FULL_NAME,
        options,
        Box::new(|cc| Ok(Box::new(bcl_ui::App::new(cc)))),
    )
}
