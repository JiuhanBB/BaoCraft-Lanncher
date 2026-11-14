//! 启动页 —— 对应 PCL 的 `PageLaunchLeft` / `PageLaunchRight`。

use crate::app::App;
use crate::theme::Palette;
use crate::widgets;
use bcl_core::instance::InstanceState;
use bcl_core::util;
use egui::{Align, Layout, RichText, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let total_w = ui.available_width();
    let total_h = ui.available_height();
    let left_w = (total_w * 0.40).clamp(280.0, 420.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, total_h),
            Layout::top_down(Align::Min),
            |ui| left_panel(app, ui, p),
        );
        ui.add_space(14.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), total_h),
            Layout::top_down(Align::Min),
            |ui| right_panel(app, ui, p),
        );
    });
}

fn left_panel(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card(ui, p, |ui| {
        ui.label(RichText::new("启动游戏").size(19.0).strong().color(p.text));
        ui.add_space(2.0);
        ui.label(
            RichText::new("选择一个版本，然后开始")
                .size(12.5)
                .color(p.text_dim),
        );
        ui.add_space(12.0);

        // ---- 版本选择 ----
        ui.label(RichText::new("版本").size(12.5).color(p.text_faint));
        ui.add_space(2.0);

        let current = app
            .current_instance()
            .map(|i| i.display_name())
            .unwrap_or_else(|| "（没有可用的版本）".to_string());

        let mut picked: Option<usize> = None;
        egui::ComboBox::from_id_salt("instance-select")
            .selected_text(RichText::new(current).size(13.5).color(p.text))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (idx, inst) in app.instances.iter().enumerate() {
                    let label = format!(
                        "{}  ·  {}",
                        inst.display_name(),
                        crate::pages::instance::state_text(inst.state)
                    );
                    if ui
                        .selectable_label(app.selected == idx, RichText::new(label).size(13.0))
                        .clicked()
                    {
                        picked = Some(idx);
                    }
                }
            });
        if let Some(idx) = picked {
            app.selected = idx;
            app.refresh_mods();
        }

        if app.instances.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("还没有任何版本，去「下载」页装一个吧")
                    .size(12.0)
                    .color(p.text_faint),
            );
        }

        ui.add_space(12.0);

        // ---- 账号 ----
        ui.horizontal(|ui| {
            // 头像
            let size = 46.0;
            if let Some(tex) = &app.skin_texture {
                ui.add(
                    egui::Image::new(tex)
                        .fit_to_exact_size(Vec2::splat(size))
                        .corner_radius(6),
                );
            } else {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(6), p.primary_bg);
                let initial = app
                    .auth
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".into());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    initial,
                    egui::FontId::proportional(20.0),
                    p.primary,
                );
            }

            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("玩家名").size(12.5).color(p.text_faint));
                ui.horizontal(|ui| {
                    let resp = widgets::text_input(ui, p, &mut app.login_name, "输入玩家名", 150.0);
                    let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("离线登录").size(12.5).color(p.primary),
                            )
                            .fill(p.primary_bg)
                            .corner_radius(crate::theme::RADIUS_BUTTON)
                            .min_size(Vec2::new(0.0, 28.0)),
                        )
                        .clicked()
                        || submit
                    {
                        let name = app.login_name.clone();
                        app.login_offline(&name);
                    }
                });

                if app.accounts.len() > 1 {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("已保存").size(11.0).color(p.text_faint));
                        let mut picked: Option<String> = None;
                        egui::ComboBox::from_id_salt("account-switch")
                            .selected_text(
                                RichText::new(util::truncate(&app.auth.name, 12)).size(11.5),
                            )
                            .width(110.0)
                            .show_ui(ui, |ui| {
                                for name in &app.accounts {
                                    if ui
                                        .selectable_label(
                                            app.auth.name == *name,
                                            RichText::new(name).size(12.0),
                                        )
                                        .clicked()
                                    {
                                        picked = Some(name.clone());
                                    }
                                }
                            });
                        if let Some(name) = picked {
                            app.login_offline(&name);
                        }
                    });
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("登录方式").size(11.0).color(p.text_faint));
                    match app.auth.user_type.as_str() {
                        "msa" => widgets::chip(ui, p, "微软账号", p.success),
                        _ => widgets::chip(ui, p, "离线账号", p.text),
                    }
                    if app.ms_device.is_none()
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new("微软登录").size(12.0).color(p.primary),
                                )
                                .fill(p.primary_bg)
                                .corner_radius(crate::theme::RADIUS_BUTTON)
                                .min_size(Vec2::new(0.0, 24.0)),
                            )
                            .clicked()
                    {
                        app.start_ms_login();
                    }
                });

                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("UUID {}", app.auth.uuid_dashed()))
                        .size(10.5)
                        .color(p.text_faint),
                );
            });
        });

        ui.add_space(12.0);

        // ---- 皮肤预览（E7）----
        widgets::card_titled(ui, p, "皮肤", |ui| {
            ui.horizontal(|ui| {
                if let Some(tex) = &app.skin_body_texture {
                    // 2D 平铺预览：Minecraft 皮肤是 64×64，正面上半身是 (8,8)-(24,24)
                    ui.add(
                        egui::Image::new(tex)
                            .fit_to_exact_size(Vec2::new(64.0, 64.0))
                            .corner_radius(8),
                    );
                    ui.add_space(8.0);
                }
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(app.auth.name.clone())
                            .size(13.0)
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(bcl_core::auth::skin_model(&app.auth.uuid))
                            .size(11.5)
                            .color(p.text_faint),
                    );
                    ui.add_space(4.0);
                    if widgets::ghost_button(ui, p, "官方换肤").clicked() {
                        let _ = util::open_url(bcl_core::skin::change_skin_page());
                    }
                });
            });
            if app.skin_body_texture.is_none() {
                ui.label(
                    RichText::new("离线账号没有皮肤原图，可在设置页切换 Steve / Alex 模型")
                        .size(11.0)
                        .color(p.text_faint),
                );
            }
        });

        ui.add_space(12.0);

        // ---- 内存 ----
        let ram_type = app.settings.get_i64("LaunchRamType").clamp(0, 2);
        ui.horizontal(|ui| {
            ui.label(RichText::new("内存分配").size(12.5).color(p.text_faint));
            ui.label(
                RichText::new(match ram_type {
                    0 => "自动",
                    1 => "档位",
                    _ => "固定",
                })
                .size(11.5)
                .color(p.primary),
            );
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            for (v, label) in [(0i64, "自动"), (1, "档位"), (2, "固定")] {
                if ui
                    .radio_value(&mut { ram_type }, v, RichText::new(label).size(11.5))
                    .clicked()
                {
                    app.settings.set("LaunchRamType", v);
                }
            }
        });
        ui.add_space(4.0);
        match ram_type {
            0 => {
                let inst = app.current_instance();
                let rec = inst
                    .map(|i| {
                        bcl_core::memory::recommend_mb(
                            &i.dir,
                            i.modable(),
                            i.loader == bcl_core::instance::LoaderKind::OptiFine,
                        )
                    })
                    .unwrap_or_else(|| bcl_core::memory::available_mb() as u32);
                ui.label(
                    RichText::new(format!(
                        "按 Mod 数量与可用内存自动计算：{}（可用 {}）",
                        bcl_core::util::format_bytes(rec as u64 * 1024 * 1024),
                        bcl_core::util::format_bytes(
                            bcl_core::memory::available_mb() * 1024 * 1024
                        )
                    ))
                    .size(11.5)
                    .color(p.text_dim),
                );
            }
            1 => {
                let mut step = app.settings.get_i64("LaunchRamCustom").clamp(0, 40);
                let before = step;
                ui.add(egui::Slider::new(&mut step, 0..=40).clamping(egui::SliderClamping::Always));
                if step != before {
                    app.settings.set("LaunchRamCustom", step);
                }
                ui.label(
                    RichText::new(format!(
                        "→ {}",
                        bcl_core::util::format_bytes(
                            bcl_core::memory::manual_ram_mb(step) as u64 * 1024 * 1024
                        )
                    ))
                    .size(11.5)
                    .color(p.primary),
                );
            }
            _ => {
                ui.add(
                    egui::Slider::new(&mut app.launch_ram, 512..=32768)
                        .suffix(" MB")
                        .clamping(egui::SliderClamping::Always),
                );
                app.settings.set("VersionRam", app.launch_ram as i64);
            }
        }

        ui.add_space(10.0);

        // ---- 服务器 ----
        ui.label(
            RichText::new("自动进入服务器（可选）")
                .size(12.5)
                .color(p.text_faint),
        );
        ui.add_space(2.0);
        widgets::text_input(
            ui,
            p,
            &mut app.launch_server,
            "例如 play.example.com",
            220.0,
        );

        ui.add_space(16.0);

        // ---- 启动按钮 ----
        let ready = app
            .current_instance()
            .map(|i| i.state == InstanceState::Ready)
            .unwrap_or(false);
        let running = app.game.is_some();

        if running {
            // 运行中时给「结束游戏」而不是一个禁用按钮：游戏卡死需要出口
            if widgets::danger_button(ui, p, "结束游戏").clicked() {
                app.stop_game();
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("游戏正在运行，点上面结束它（等同于关闭游戏窗口）")
                    .size(11.0)
                    .color(p.text_faint),
            );
        } else {
            let label = "启动 Minecraft";
            if widgets::primary_button_enabled(ui, p, label, ready).clicked() {
                app.launch_game();
            }
        }

        if !ready && app.current_instance().is_some() {
            ui.add_space(6.0);
            ui.label(
                RichText::new("该版本尚未就绪，可到「版本」页补全文件")
                    .size(11.5)
                    .color(p.warning),
            );
        }

        // ---- 状态摘要 ----
        ui.add_space(14.0);
        widgets::separator(ui, p);
        ui.add_space(8.0);

        let java_text = match bcl_core::java::select_best(&app.java_list, 17) {
            Some(j) => j.display(),
            None => "未找到".to_string(),
        };
        widgets::kv_row(ui, p, "Java", &java_text);

        if let Some(inst) = app.current_instance() {
            widgets::kv_row(ui, p, "目录大小", &util::format_bytes(inst.size));
            widgets::kv_row(ui, p, "加载器", inst.loader.name());
            if !inst.loader_version.is_empty() {
                widgets::kv_row(ui, p, "加载器版本", &inst.loader_version);
            }
        }

        if let Some(game) = &app.game {
            widgets::kv_row(ui, p, "运行时长", &util::format_duration(game.elapsed()));
        }
    });
}

fn right_panel(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let height = ui.available_height();
    egui::Frame::NONE
        .fill(p.card)
        .corner_radius(crate::theme::RADIUS_CARD)
        .stroke(egui::Stroke::new(1.0, p.border))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), height - 28.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("运行日志").size(15.0).strong().color(p.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("清空").size(11.5).color(p.text_dim),
                                    )
                                    .fill(egui::Color32::TRANSPARENT)
                                    .corner_radius(crate::theme::RADIUS_SMALL),
                                )
                                .clicked()
                            {
                                app.log.clear();
                            }
                            if widgets::ghost_button(ui, p, "分析日志").clicked() {
                                app.analyze_crash();
                            }
                        });
                    });
                    ui.add_space(8.0);
                    widgets::separator(ui, p);
                    ui.add_space(6.0);

                    let avail = ui.available_height();
                    widgets::log_view(ui, p, &app.log, avail);
                },
            );
        });
}
