//! 仪表盘 —— BCL 的主页。
//!
//! 设计取向：干净的卡片栅格 + 大号留白 + 实时数据。
//! 所有数字都来自真实状态（实例 / Java / 模组 / 服务器 / 下载统计），没有占位值。

use crate::app::{App, DownloadSection, Page};
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::resources::ResourceKind;
use bcl_kernel::util;
use chrono::Timelike;
use egui::{Align, Color32, Layout, RichText, Sense, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let full_h = ui.available_height();
    // G6：自定义主页（本地 home.json / 预设）替换默认仪表盘
    if let Some(page) = app.home_page.clone() {
        custom_home(app, ui, p, &page);
        return;
    }
    let page_bg = app.page_bg(p);
    widgets::page_scroll(ui, page_bg, |ui| {
        ui.set_min_height(full_h);
        greeting(app, ui, p);
        widgets::v_gap(ui);
        hero(app, ui, p);
        widgets::v_gap(ui);
        stats(app, ui, p);
        widgets::v_gap(ui);
        live(app, ui, p);
        widgets::v_gap(ui);
        quick_actions(app, ui, p);
        ui.add_space(theme::SPACE_24);
    });
}

/// G6：数据驱动的自定义主页（PCL 的 XAML 主页在 egui 下的等价物）。
fn custom_home(
    app: &mut App,
    ui: &mut egui::Ui,
    p: Palette,
    page: &bcl_kernel::homepage::HomePage,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&page.title)
                .size(theme::FONT_TITLE)
                .strong()
                .color(p.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "刷新").clicked() {
                app.run_home_event(bcl_kernel::homepage::HomeEvent::Refresh);
            }
            if widgets::ghost_button(ui, p, "默认仪表盘").clicked() {
                app.home_page = None;
                app.settings.set("UiCustomType", 0i64);
            }
        });
    });
    widgets::v_gap(ui);
    let page_bg = app.page_bg(p);
    widgets::page_scroll(ui, page_bg, |ui| {
        let mut event: Option<(bcl_kernel::homepage::HomeEvent, bool)> = None;
        for card in &page.cards {
            widgets::card_titled(ui, p, &card.title, |ui| {
                for line in card.body.lines() {
                    ui.label(
                        RichText::new(line)
                            .size(theme::FONT_CAPTION)
                            .color(p.text_dim),
                    );
                }
                if let Some(action) = &card.action {
                    ui.add_space(theme::SPACE_8);
                    if widgets::ghost_button(ui, p, &action.label).clicked() {
                        event = Some((action.event.clone(), action.confirm));
                    }
                }
            });
            ui.add_space(theme::SPACE_8);
        }
        if let Some((ev, confirm)) = event {
            let dangerous = confirm && !app.home_confirm_exempt;
            if dangerous {
                app.show_message("确认执行", "该主页操作可能修改系统状态，确定继续吗？");
            } else {
                app.run_home_event(ev);
            }
        }
    });
}

fn greeting(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let hour = chrono::Local::now().hour();
    let hello = match hour {
        5..=10 => "早上好",
        11..=13 => "中午好",
        14..=17 => "下午好",
        18..=22 => "晚上好",
        _ => "夜深了",
    };
    ui.horizontal(|ui| {
        // 头像
        let size = 46.0;
        if let Some(tex) = &app.skin_texture {
            ui.add(
                egui::Image::new(tex)
                    .fit_to_exact_size(Vec2::splat(size))
                    .corner_radius(14),
            );
        } else {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
            widgets::squircle(ui.painter(), rect, 14.0, p.primary_container);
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
        ui.add_space(theme::SPACE_8);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("{hello}，{}", app.auth.name))
                    .size(theme::FONT_DISPLAY)
                    .strong()
                    .color(p.text),
            );
            ui.label(
                RichText::new(match app.current_instance() {
                    Some(i) => format!("当前版本 {} · {}", i.display_name(), i.loader.name()),
                    None => "还没有安装任何版本".to_string(),
                })
                .size(theme::FONT_CAPTION)
                .color(p.text_dim),
            );
        });
    });
}

fn hero(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 132.0), Sense::hover());

    // 主卡配色：浅色用 primary（深蓝底白字），深色用 primary_container
    // （深蓝底浅字）—— 深色下 primary 是高亮度色，白字会看不清
    let (hero_bg, hero_fg) = if p.dark {
        (p.primary_container, p.on_primary_container)
    } else {
        (p.primary, Color32::WHITE)
    };
    // 主卡：上浅下深的纵向渐变直接烘进超椭圆顶点。
    // 以前用一条条横片叠渐变，最外侧的角只能退回普通圆弧，
    // 现在填充和圆角都是连续曲率，边缘不会再出现"圆弧角"。
    let radius = theme::SQUIRCLE_CARD + 6.0;
    let top_bg = hero_bg.gamma_multiply(if p.dark { 1.10 } else { 1.06 });
    let bottom_bg = hero_bg.gamma_multiply(if p.dark { 0.98 } else { 0.95 });
    widgets::card_shadow(ui, rect, radius, p);
    widgets::squircle_gradient(ui.painter(), rect, radius, top_bg, bottom_bg);
    // 细内描边：让主卡边缘更利落（用和填充一致的圆角几何，避免圆角处留缝）
    widgets::squircle_stroke(
        ui.painter(),
        rect.shrink(0.5),
        radius - 0.5,
        1.0,
        Color32::from_white_alpha(if p.dark { 10 } else { 20 })
            .gamma_multiply(widgets::edge_alpha(rect)),
    );

    let inst = app.current_instance().cloned();
    let mut launch = false;
    let mut go_instance = false;

    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(24.0, 20.0))),
        |ui| {
            ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
                ui.vertical(|ui| {
                    // 给右侧按钮留出固定宽度，长版本名截断，避免压到按钮上
                    ui.set_max_width((ui.available_width() - 210.0).max(120.0));
                    let title = inst
                        .as_ref()
                        .map(|i| i.display_name())
                        .unwrap_or_else(|| "未选择版本".into());
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .size(theme::FONT_SECTION)
                                .strong()
                                .color(hero_fg),
                        )
                        .truncate(),
                    );
                    ui.add_space(theme::SPACE_4);
                    let sub = match &inst {
                        Some(i) => format!(
                            "{} · Java {} · {} 个模组",
                            i.loader.name(),
                            i.java_major,
                            app.mods.len()
                        ),
                        None => "去「下载」页装一个版本吧".to_string(),
                    };
                    ui.label(
                        RichText::new(sub)
                            .size(theme::FONT_CAPTION)
                            .color(hero_fg.gamma_multiply(0.82)),
                    );
                });

                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = inst
                        .as_ref()
                        .map(|i| i.state == bcl_kernel::instance::InstanceState::Ready)
                        .unwrap_or(false);
                    // 主卡底色就是主色，普通填充按钮会"消失"，必须用反白按钮
                    if widgets::on_primary_button(ui, p, "启动游戏", ready && app.game.is_none())
                        .clicked()
                    {
                        launch = true;
                    }
                    if widgets::on_primary_button(ui, p, "版本详情", true).clicked() {
                        go_instance = true;
                    }
                });
            });
        },
    );

    if launch {
        app.launch_game();
    }
    if go_instance {
        app.page = Page::Instance;
        app.refresh_mods();
    }
    // scope_builder 会把光标回退到内容实际高度，必须补一次前进，
    // 否则下面的统计卡片会压到主卡上
    ui.advance_cursor_after_rect(rect);
}

fn stats(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let online = app.server_states.values().filter(|s| s.is_some()).count();
    let items = [
        ("版本", format!("{}", app.instances.len()), p.primary),
        ("Java", format!("{}", app.java_list.len()), p.success),
        ("模组", format!("{}", app.mods.len()), p.warning),
        (
            "服务器在线",
            format!("{online}/{}", app.servers.len()),
            p.text,
        ),
    ];

    let total_w = ui.available_width();
    let gap = 12.0;
    let max_per_row = ((total_w + gap) / (170.0 + gap)).floor().clamp(2.0, 4.0) as usize;
    // 4 个磁贴时优先均分（4 列或 2 列），避免窄窗口下排成 3+1
    let per_row = [4, 2]
        .into_iter()
        .find(|n| *n <= max_per_row && items.len() % n == 0)
        .unwrap_or(max_per_row);
    let tile_w = (total_w - gap * (per_row as f32 - 1.0)) / per_row as f32;

    // 四宫格的横缝和竖缝必须是同一个值：外层 top_down 自带 8px 行间距，
    // 会叠在 add_space(gap) 上，让竖缝变成 gap + 8。
    let spacing_y = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    for (row, chunk) in items.chunks(per_row).enumerate() {
        // 行间距只加在行与行之间，末尾不再多留，
        // 保证与下一个大圆角布局的间隔和别处一致
        if row > 0 {
            ui.add_space(gap);
        }
        ui.horizontal(|ui| {
            // 间隔只由 add_space 控制，保证最右磁贴与上下的卡片右缘对齐
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, (label, value, color)) in chunk.iter().enumerate() {
                if i > 0 {
                    ui.add_space(gap);
                }
                widgets::stat_tile(ui, p, label, value, *color, tile_w);
            }
        });
    }
    // 只影响这组磁贴，不能泄露给后续卡片
    ui.spacing_mut().item_spacing.y = spacing_y;
}

fn live(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "实时连接统计", |ui| {
        let bytes = bcl_kernel::stats::DOWNLOAD.bytes();
        let history = app.speed.history().to_vec();
        let speed = app.speed.speed();

        ui.horizontal(|ui| {
            // 速度
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(util::format_speed(speed))
                        .size(26.0)
                        .strong()
                        .color(p.primary),
                );
                ui.label(
                    RichText::new("当前速度")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            });
            ui.add_space(theme::SPACE_24);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(util::format_bytes(bytes))
                        .size(18.0)
                        .color(p.text),
                );
                ui.label(
                    RichText::new("本次下载")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            });
            ui.add_space(theme::SPACE_24);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(format!("{}", bcl_kernel::stats::DOWNLOAD.files()))
                        .size(18.0)
                        .color(p.text),
                );
                ui.label(
                    RichText::new("已完成文件")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            });
            ui.add_space(theme::SPACE_24);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(util::format_duration(app.started_at.elapsed()))
                        .size(18.0)
                        .color(p.text),
                );
                ui.label(
                    RichText::new("运行时长")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            });
        });

        ui.add_space(theme::SPACE_12);
        widgets::sparkline(ui, p, &history, 72.0, p.primary);

        ui.add_space(theme::SPACE_8);
        let task_line = match app.tasks.iter().find(|t| t.is_active()) {
            Some(t) => format!(
                "{} · {} · {:.0}%",
                t.title,
                t.task.message(),
                t.task.progress() * 100.0
            ),
            None => "当前没有进行中的任务".to_string(),
        };
        ui.label(
            RichText::new(task_line)
                .size(theme::FONT_CAPTION)
                .color(p.text_faint),
        );
    });
}

fn quick_actions(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "快速操作", |ui| {
        ui.horizontal_wrapped(|ui| {
            if widgets::ghost_button(ui, p, "安装版本").clicked() {
                app.goto_download(DownloadSection::Install);
            }
            if widgets::ghost_button(ui, p, "下载整合包").clicked() {
                app.goto_download(DownloadSection::Resources(ResourceKind::Modpack));
            }
            if widgets::ghost_button(ui, p, "导入整合包").clicked() {
                app.page = Page::Instance;
                app.modpack_open = true;
            }
            if widgets::ghost_button(ui, p, "检查 Mod 更新").clicked() {
                if let Some(inst) = app.current_instance().cloned() {
                    app.selected = app
                        .instances
                        .iter()
                        .position(|i| i.id == inst.id)
                        .unwrap_or(app.selected);
                }
                app.page = Page::Instance;
                app.instance_tab = crate::app::InstanceTab::Mods;
                app.refresh_mods();
                app.check_mod_updates();
            }
            if widgets::ghost_button(ui, p, "服务器状态").clicked() {
                app.page = Page::Link;
                app.ping_servers();
            }
            if widgets::ghost_button(ui, p, "打开游戏目录").clicked() {
                let _ = util::open_folder(&bcl_kernel::paths::PATHS.game);
            }
        });

        ui.add_space(theme::SPACE_8);
        widgets::separator(ui, p);
        ui.add_space(theme::SPACE_8);

        // 最近日志三行
        let recent: Vec<String> = app.log.iter().rev().take(3).rev().cloned().collect();
        if recent.is_empty() {
            ui.label(
                RichText::new("还没有操作记录，启动一次游戏试试")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        } else {
            for line in recent {
                ui.label(
                    RichText::new(util::truncate(&line, 96))
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
            }
        }
    });
}
