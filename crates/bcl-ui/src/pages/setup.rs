//! 设置页 —— 对应 PCL 的 `PageSetupLeft` / `PageSetupLaunch` / `PageSetupUI` / `PageSetupSystem`。

use crate::app::{App, SetupTab};
use crate::theme::Palette;
use crate::widgets;
use bcl_core::util;
use egui::{RichText, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(RichText::new("设置").size(24.0).strong().color(p.text));
    ui.add_space(2.0);
    ui.label(
        RichText::new(format!("配置文件：{}", app.settings.path().display()))
            .size(12.0)
            .color(p.text_dim),
    );
    ui.add_space(14.0);

    // 标签
    ui.horizontal(|ui| {
        for (tab, label) in [
            (SetupTab::Launch, "启动"),
            (SetupTab::Download, "下载"),
            (SetupTab::Interface, "界面"),
            (SetupTab::System, "系统"),
        ] {
            let selected = app.setup_tab == tab;
            let color = if selected { p.primary } else { p.text_dim };
            if ui
                .add(
                    egui::Button::new(RichText::new(label).size(13.5).color(color))
                        .fill(if selected {
                            p.primary_bg
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .corner_radius(crate::theme::RADIUS_BUTTON)
                        .min_size(Vec2::new(64.0, 28.0)),
                )
                .clicked()
            {
                app.setup_tab = tab;
            }
        }
    });
    ui.add_space(12.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match app.setup_tab {
            SetupTab::Launch => launch_tab(app, ui, p),
            SetupTab::Download => download_tab(app, ui, p),
            SetupTab::Interface => interface_tab(app, ui, p),
            SetupTab::System => system_tab(app, ui, p),
        });
}

// ---------------------------------------------------------------------------
// 启动
// ---------------------------------------------------------------------------

fn launch_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "Java", |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("已检测到").size(13.0).color(p.text_dim));
            ui.label(
                RichText::new(format!("{} 个", app.java_list.len()))
                    .size(13.0)
                    .color(p.text),
            );
            if app.java_scanning {
                ui.spinner();
            }
            if widgets::ghost_button(ui, p, "重新扫描").clicked() {
                app.refresh_java();
            }
        });

        ui.add_space(8.0);

        let mut selected_java = app.settings.get_string("LaunchArgumentJava");
        let current = if selected_java.is_empty() {
            "（自动选择）".to_string()
        } else {
            selected_java.clone()
        };
        egui::ComboBox::from_id_salt("global-java")
            .selected_text(RichText::new(current).size(12.5))
            .width(ui.available_width().min(460.0))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(selected_java.is_empty(), "（自动选择）")
                    .clicked()
                {
                    selected_java.clear();
                }
                for j in &app.java_list {
                    let label = format!("{} — {}", j.display(), j.path.display());
                    if ui
                        .selectable_label(selected_java == j.path.to_string_lossy(), label)
                        .clicked()
                    {
                        selected_java = j.path.to_string_lossy().to_string();
                    }
                }
            });
        app.settings.set("LaunchArgumentJava", selected_java);

        if app.java_list.is_empty() {
            ui.add_space(6.0);
            ui.label(
                RichText::new("没有找到 Java。请安装 JDK，或在下方手动指定路径。")
                    .size(11.5)
                    .color(p.warning),
            );
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "启动参数", |ui| {
        let mut gc = app.settings.get_bool("LaunchArgumentEnableGC");
        if widgets::toggle(ui, p, &mut gc, "启用 GC 优化参数").changed() {
            app.settings.set("LaunchArgumentEnableGC", gc);
        }

        ui.add_space(8.0);
        ui.label(
            RichText::new("自定义 JVM 参数")
                .size(12.5)
                .color(p.text_faint),
        );
        let mut jvm = app.settings.get_string("LaunchArgumentJvm");
        if widgets::text_input(ui, p, &mut jvm, "-XX:+UseZGC …", 460.0).changed() {
            app.settings.set("LaunchArgumentJvm", jvm);
        }

        ui.add_space(8.0);
        ui.label(
            RichText::new("自定义游戏参数")
                .size(12.5)
                .color(p.text_faint),
        );
        let mut game = app.settings.get_string("LaunchArgumentGame");
        if widgets::text_input(ui, p, &mut game, "--fullscreen …", 460.0).changed() {
            app.settings.set("LaunchArgumentGame", game);
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "登录", |ui| {
        let mut name = app.settings.get_string("LoginLegacyName");
        ui.label(RichText::new("离线用户名").size(12.5).color(p.text_faint));
        if widgets::text_input(ui, p, &mut name, "Steve", 220.0).changed() {
            app.settings.set("LoginLegacyName", name.clone());
            app.login_name = name;
        }

        ui.add_space(8.0);
        let client_id = std::env::var("BCL_MS_CLIENT_ID").unwrap_or_default();
        if client_id.is_empty() {
            ui.label(
                RichText::new(
                    "微软登录需要 Azure 应用 Client ID：设置环境变量 BCL_MS_CLIENT_ID 后重启。",
                )
                .size(11.5)
                .color(p.warning),
            );
        } else {
            ui.label(
                RichText::new("已配置 Client ID，可在启动页切换微软账号。")
                    .size(11.5)
                    .color(p.success),
            );
        }
    });
}

// ---------------------------------------------------------------------------
// 下载
// ---------------------------------------------------------------------------

fn download_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "下载源", |ui| {
        let mut source = app.settings.get_string("DownloadSource");
        ui.horizontal(|ui| {
            for (value, label) in [
                ("auto", "自动（官方 + 镜像）"),
                ("official", "仅官方"),
                ("mirror", "仅镜像"),
            ] {
                if ui
                    .radio_value(
                        &mut source,
                        value.to_string(),
                        RichText::new(label).size(13.0),
                    )
                    .changed()
                {
                    app.settings.set("DownloadSource", source.clone());
                }
            }
        });

        ui.add_space(8.0);
        ui.label(RichText::new("镜像地址").size(12.5).color(p.text_faint));
        let mut mirror = app.settings.get_string("DownloadSourceMirror");
        if widgets::text_input(ui, p, &mut mirror, "bmclapi", 320.0).changed() {
            app.settings.set("DownloadSourceMirror", mirror);
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "并发与重试", |ui| {
        let mut threads = app.settings.get_i64("DownloadThread");
        ui.horizontal(|ui| {
            ui.label(RichText::new("最大并发文件数").size(13.0).color(p.text_dim));
            if ui
                .add(
                    egui::Slider::new(&mut threads, 1..=128).clamping(egui::SliderClamping::Always),
                )
                .changed()
            {
                app.settings.set("DownloadThread", threads);
            }
        });

        let mut per_file = app.settings.get_i64("DownloadThreadPerFile");
        ui.horizontal(|ui| {
            ui.label(RichText::new("单文件分片数").size(13.0).color(p.text_dim));
            if ui
                .add(
                    egui::Slider::new(&mut per_file, 1..=16).clamping(egui::SliderClamping::Always),
                )
                .changed()
            {
                app.settings.set("DownloadThreadPerFile", per_file);
            }
        });

        let mut retry = app.settings.get_i64("DownloadRetry");
        ui.horizontal(|ui| {
            ui.label(RichText::new("失败重试次数").size(13.0).color(p.text_dim));
            if ui
                .add(egui::Slider::new(&mut retry, 1..=10).clamping(egui::SliderClamping::Always))
                .changed()
            {
                app.settings.set("DownloadRetry", retry);
            }
        });

        ui.add_space(8.0);
        let mut verify = app.settings.get_bool("DownloadCheckFile");
        if widgets::toggle(ui, p, &mut verify, "下载后校验 SHA1").changed() {
            app.settings.set("DownloadCheckFile", verify);
        }

        let mut reuse = app.settings.get_bool("DownloadReuseFiles");
        if widgets::toggle(ui, p, &mut reuse, "复用本机已有的相同文件").changed() {
            app.settings.set("DownloadReuseFiles", reuse);
        }
    });
}

// ---------------------------------------------------------------------------
// 界面
// ---------------------------------------------------------------------------

fn interface_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "外观", |ui| {
        let mut dark = app.dark;
        if widgets::toggle(ui, p, &mut dark, "深色模式").changed() {
            app.dark = dark;
            app.settings.set("UiDarkMode", dark);
            crate::theme::install(ui.ctx(), dark);
        }

        ui.add_space(10.0);
        ui.label(RichText::new("主题色").size(13.0).color(p.text_dim));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let current = crate::theme::seed();
            for (name, hex) in crate::theme::SEEDS {
                let seed_color = crate::theme::parse_hex(hex).unwrap_or(p.primary);
                let selected = current.eq_ignore_ascii_case(hex);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(30.0, 30.0), egui::Sense::click());
                if selected {
                    widgets::squircle(ui.painter(), rect, 15.0, p.text);
                    widgets::squircle(ui.painter(), rect.shrink(2.5), 12.5, seed_color);
                } else {
                    widgets::squircle(ui.painter(), rect.shrink(1.0), 14.0, seed_color);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && !selected {
                    crate::theme::set_seed(hex);
                    app.settings.set("UiSeed", hex.to_string());
                    crate::theme::install(ui.ctx(), app.dark);
                }
                resp.on_hover_text(*name);
                ui.add_space(2.0);
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new("由种子色生成整套 Material You 色板（深浅色各一套）")
                .size(11.5)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(
        ui,
        p,
        "关于字体",
        |ui| match crate::theme::load_cjk_font() {
            Some((path, _)) => {
                ui.label(
                    RichText::new(format!("中文字体：{path}"))
                        .size(12.0)
                        .color(p.text_dim),
                );
            }
            None => {
                ui.label(
                    RichText::new(
                        "未找到中文字体，界面可能显示方块。可设置 BCL_FONT 指向字体文件。",
                    )
                    .size(12.0)
                    .color(p.warning),
                );
            }
        },
    );
}

// ---------------------------------------------------------------------------
// 系统
// ---------------------------------------------------------------------------

fn system_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "目录", |ui| {
        for (label, path) in [
            ("游戏目录", bcl_core::paths::PATHS.game.clone()),
            ("配置目录", bcl_core::paths::PATHS.appdata.clone()),
            ("临时目录", bcl_core::paths::PATHS.temp.clone()),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(13.0).color(p.text_dim));
                ui.label(
                    RichText::new(util::truncate(&path.to_string_lossy(), 60))
                        .size(12.0)
                        .color(p.text),
                );
                if ui
                    .add(
                        egui::Button::new(RichText::new("打开").size(11.5).color(p.primary))
                            .fill(p.primary_bg)
                            .corner_radius(crate::theme::RADIUS_SMALL),
                    )
                    .clicked()
                {
                    let _ = util::open_folder(&path);
                }
            });
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "调试", |ui| {
        let mut debug = app.settings.get_bool("SystemDebugMode");
        if widgets::toggle(ui, p, &mut debug, "调试模式").changed() {
            app.settings.set("SystemDebugMode", debug);
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "保存设置").clicked() {
                match app.settings.save() {
                    Ok(()) => app.hint_success("设置已保存"),
                    Err(e) => app.hint_error(format!("保存失败：{e}")),
                }
            }
            if widgets::danger_button(ui, p, "恢复默认").clicked() {
                app.settings.reset_all();
                let _ = app.settings.save();
                app.hint("已恢复默认设置");
            }
        });
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "环境", |ui| {
        widgets::kv_row(
            ui,
            p,
            "系统",
            &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        );
        widgets::kv_row(ui, p, "Minecraft 平台名", bcl_core::paths::os_name());
        widgets::kv_row(ui, p, "BCL 版本", bcl_core::VERSION);
        widgets::kv_row(
            ui,
            p,
            "程序目录",
            &bcl_core::paths::PATHS.base.to_string_lossy(),
        );
    });
}
