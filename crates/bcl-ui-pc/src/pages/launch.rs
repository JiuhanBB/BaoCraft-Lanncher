//! 启动页 —— 对应 PCL 的 `PageLaunchLeft` / `PageLaunchRight`。
//!
//! 布局分两档：
//! * 宽窗口：顶部主启动卡 + 下方「启动设置 / 运行日志」两栏等高；
//! * 小窗（宽度小于 [`TWO_COLUMN_MIN_WIDTH`]）：主卡压成一条操作栏，
//!   下方设置与日志改成页签切换，两者都能拿到整块高度 ——
//!   启动设置不再被日志栏挤成一条窄缝。

use crate::app::App;
use crate::theme::{
    self, Palette, FONT_BODY, FONT_CAPTION, FONT_SECTION, FONT_TITLE, SPACE_12, SPACE_24, SPACE_4,
    SPACE_8,
};
use crate::widgets;
use bcl_kernel::instance::InstanceState;
use bcl_kernel::util;
use egui::{Align, Layout, RichText, Vec2};

/// 低于这个内容宽度时改用「设置 / 日志」页签。
const TWO_COLUMN_MIN_WIDTH: f32 = 700.0;

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let wide = ui.available_width() >= TWO_COLUMN_MIN_WIDTH;
    if wide {
        hero(app, ui, p);
    } else {
        compact_hero(app, ui, p);
    }
    ui.add_space(theme::PAGE_GAP);

    let rest = ui.available_height().max(160.0);
    if wide {
        let width = ui.available_width();
        let settings_w = (width * 0.46).clamp(300.0, 430.0);
        ui.horizontal_top(|ui| {
            // 两栏之间用显式间距，去掉默认 item_spacing，保证与侧边栏间隔一致
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                Vec2::new(settings_w, rest),
                Layout::top_down(Align::Min),
                |ui| {
                    reset_spacing(ui);
                    settings_panel(app, ui, p);
                },
            );
            ui.add_space(theme::PAGE_GAP);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), rest),
                Layout::top_down(Align::Min),
                |ui| {
                    reset_spacing(ui);
                    log_panel(app, ui, p);
                },
            );
        });
    } else {
        tabbed(app, ui, p, rest);
    }
}

/// 两栏父布局把列间距设成 0，子栏必须恢复默认间距，
/// 否则卡片里所有控件都会贴在一起（之前按钮没有间隔的根因）。
fn reset_spacing(ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
}

// ---------------------------------------------------------------------------
// 主启动卡
// ---------------------------------------------------------------------------

fn hero(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::surface(ui, p, widgets::Level::Low, widgets::CARD_PAD, |ui| {
        reset_spacing(ui);
        let width = ui.available_width();

        // ---- 标题 + 启动按钮 ----
        // 手动切分这一行：左侧文字列、右侧固定宽按钮列。
        // 若直接 right_to_left 铺满剩余空间，子布局会拿整张卡片的高度，
        // 按钮被垂直居中到页面中部、后续内容全被挤出视口。
        let btn_w = (width * 0.28).clamp(160.0, 210.0);
        let row_h = 46.0;
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, row_h), egui::Sense::hover());
        let text_rect = egui::Rect::from_min_max(
            row.min,
            egui::pos2(row.right() - btn_w - theme::PAGE_GAP, row.bottom()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.label(
                    RichText::new("启动游戏")
                        .size(FONT_TITLE)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(SPACE_4);
                let hint = if !launch_ready(app) && app.current_instance().is_some() {
                    RichText::new("该版本尚未就绪，可到「版本」页补全文件")
                        .size(FONT_CAPTION)
                        .color(p.warning)
                } else {
                    RichText::new("选好版本，一键开始冒险")
                        .size(FONT_CAPTION)
                        .color(p.text_dim)
                };
                ui.label(hint);
            },
        );
        let btn_rect = egui::Rect::from_center_size(
            egui::pos2(row.right() - btn_w / 2.0, row.center().y),
            Vec2::new(btn_w, theme::BTN_H_LG),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(btn_rect)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| launch_button(app, ui, p),
        );

        ui.add_space(SPACE_12);

        // ---- 版本 / 账号 / 环境：一条紧凑的控制行 ----
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(SPACE_8);
            version_picker(app, ui, p, (width * 0.30).clamp(170.0, 250.0));
            account_inline(app, ui, p);
            env_chips(app, ui, p);
        });
    });
}

/// 小窗模式的主卡：只保留版本、账号和启动按钮，省下的高度全给下面。
fn compact_hero(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::surface(ui, p, widgets::Level::Low, widgets::CARD_PAD, |ui| {
        reset_spacing(ui);
        let width = ui.available_width();
        let btn_w = 166.0;
        let left_w = (width - btn_w - theme::PAGE_GAP).max(120.0);

        let (row, _) =
            ui.allocate_exact_size(Vec2::new(width, theme::BTN_H_LG), egui::Sense::hover());
        let left_rect =
            egui::Rect::from_min_max(row.min, egui::pos2(row.left() + left_w, row.bottom()));
        let btn_rect =
            egui::Rect::from_min_max(egui::pos2(row.right() - btn_w, row.top()), row.max);

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                reset_spacing(ui);
                ui.label(
                    RichText::new("启动游戏")
                        .size(FONT_SECTION)
                        .strong()
                        .color(p.text),
                );
                version_picker(app, ui, p, (left_w * 0.32).clamp(110.0, 190.0));
                account_inline(app, ui, p);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(btn_rect)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| launch_button(app, ui, p),
        );
    });
}

fn launch_ready(app: &App) -> bool {
    app.current_instance()
        .map(|i| i.state == InstanceState::Ready)
        .unwrap_or(false)
}

fn launch_button(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let running = app.game.is_some();
    let label = if running {
        "游戏运行中…"
    } else {
        "启动 Minecraft"
    };
    if widgets::primary_button_large(ui, p, label, launch_ready(app) && !running).clicked() {
        app.launch_game();
    }
}

/// 版本选择：标签与下拉框并排，不额外占一行高度。
fn version_picker(app: &mut App, ui: &mut egui::Ui, p: Palette, width: f32) {
    ui.label(RichText::new("版本").size(FONT_CAPTION).color(p.text_faint));

    let current = app
        .current_instance()
        .map(|i| i.display_name())
        .unwrap_or_else(|| "（暂无版本）".to_string());

    let mut picked: Option<usize> = None;
    let combo = widgets::combo(p, "instance-select")
        .selected_text(RichText::new(current).size(FONT_BODY).color(p.text))
        .width(width)
        // 与同一行的启动按钮（44px）等高，避免一行里两个控件高矮不齐
        .height(44.0)
        .show_ui(ui, |ui| {
            for (idx, inst) in app.instances.iter().enumerate() {
                let label = format!(
                    "{}  ·  {}",
                    inst.display_name(),
                    crate::pages::instance::state_text(inst.state)
                );
                if widgets::combo_item(
                    ui,
                    p,
                    app.selected == idx,
                    RichText::new(label).size(FONT_BODY),
                )
                .clicked()
                {
                    picked = Some(idx);
                }
            }
        });
    combo.response.on_hover_text(if app.instances.is_empty() {
        "还没有版本，去「下载」页装一个吧"
    } else {
        "选择要启动的版本"
    });
    if let Some(idx) = picked {
        app.selected = idx;
        app.refresh_mods();
    }
}

fn account_inline(app: &App, ui: &mut egui::Ui, p: Palette) {
    avatar(app, ui, p, 26.0);
    ui.label(
        RichText::new(util::truncate(&app.auth.name, 12))
            .size(FONT_BODY)
            .strong()
            .color(p.text),
    );
    match app.auth.user_type.as_str() {
        "msa" => widgets::chip(ui, p, "微软", p.success),
        _ => widgets::chip(ui, p, "离线", p.text_dim),
    };
}

fn env_chips(app: &App, ui: &mut egui::Ui, p: Palette) {
    let Some(inst) = app.current_instance() else {
        return;
    };
    widgets::chip(ui, p, inst.loader.name(), p.primary);
    if !inst.loader_version.is_empty() {
        widgets::chip(ui, p, &inst.loader_version, p.text_dim);
    }
    if let Some(java) = bcl_kernel::java::select_best(&app.java_list, 17) {
        widgets::chip(ui, p, &java.display(), p.text_dim);
    }
    widgets::chip(ui, p, &util::format_bytes(inst.size), p.text_dim);
    if let Some(game) = &app.game {
        widgets::chip(ui, p, &util::format_duration(game.elapsed()), p.success);
    }
}

fn avatar(app: &App, ui: &mut egui::Ui, p: Palette, size: f32) {
    if let Some(tex) = &app.skin_texture {
        ui.add(
            egui::Image::new(tex)
                .fit_to_exact_size(Vec2::splat(size))
                .corner_radius(8),
        );
    } else {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        widgets::squircle(ui.painter(), rect, 8.0, p.primary_bg);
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
            egui::FontId::proportional(size * 0.44),
            p.primary,
        );
    }
}

// ---------------------------------------------------------------------------
// 启动设置
// ---------------------------------------------------------------------------

fn settings_panel(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::pane(ui, p, |ui| {
        reset_spacing(ui);
        egui::ScrollArea::vertical()
            .id_salt("launch-settings")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(
                    RichText::new("启动设置")
                        .size(FONT_SECTION)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(SPACE_4);
                settings_body(app, ui, p, false);
            });
    });
}

/// 设置内容。`two_columns` 为真时按两列排布（页签模式 / 宽卡片）。
fn settings_body(app: &mut App, ui: &mut egui::Ui, p: Palette, two_columns: bool) {
    if !two_columns {
        account_section(app, ui, p);
        section_gap(ui, p);
        memory_section(app, ui, p);
        section_gap(ui, p);
        server_section(app, ui, p);
        section_gap(ui, p);
        skin_section(app, ui, p);
        section_gap(ui, p);
        env_section(app, ui, p);
        return;
    }

    let gap = SPACE_24;
    let col_w = ((ui.available_width() - gap) / 2.0).max(160.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(Vec2::new(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
            reset_spacing(ui);
            account_section(app, ui, p);
            section_gap(ui, p);
            memory_section(app, ui, p);
            section_gap(ui, p);
            server_section(app, ui, p);
        });
        ui.add_space(gap);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                reset_spacing(ui);
                skin_section(app, ui, p);
                section_gap(ui, p);
                env_section(app, ui, p);
                section_gap(ui, p);
                tips(ui, p);
            },
        );
    });
}

fn section_gap(ui: &mut egui::Ui, p: Palette) {
    ui.add_space(SPACE_12);
    widgets::separator(ui, p);
    ui.add_space(SPACE_12);
}

fn account_section(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(
        RichText::new("账号")
            .size(FONT_SECTION)
            .strong()
            .color(p.text),
    );
    ui.add_space(SPACE_8);

    ui.horizontal(|ui| {
        avatar(app, ui, p, 34.0);
        ui.add_space(SPACE_8);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&app.auth.name)
                        .size(FONT_BODY)
                        .strong()
                        .color(p.text),
                );
                match app.auth.user_type.as_str() {
                    "msa" => widgets::chip(ui, p, "微软账号", p.success),
                    _ => widgets::chip(ui, p, "离线账号", p.text_dim),
                };
            });
            ui.add_space(SPACE_4);
            ui.label(
                RichText::new(format!("UUID {}", app.auth.uuid_dashed()))
                    .size(FONT_CAPTION)
                    .color(p.text_faint),
            );
        });
    });

    ui.add_space(SPACE_8);
    ui.horizontal_wrapped(|ui| {
        let resp = widgets::text_input(ui, p, &mut app.login_name, "输入玩家名", 140.0);
        let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if widgets::ghost_button(ui, p, "离线登录").clicked() || submit {
            let name = app.login_name.clone();
            app.login_offline(&name);
        }

        if app.accounts.len() > 1 {
            let mut picked: Option<String> = None;
            widgets::combo(p, "account-switch")
                .selected_text(RichText::new(util::truncate(&app.auth.name, 10)).size(FONT_CAPTION))
                .width(104.0)
                .show_ui(ui, |ui| {
                    for name in &app.accounts {
                        if widgets::combo_item(
                            ui,
                            p,
                            app.auth.name == *name,
                            RichText::new(name).size(FONT_CAPTION),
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
        }

        if app.ms_device.is_none() && widgets::small_button(ui, p, "微软登录", p.primary).clicked()
        {
            app.start_ms_login();
        }
    });
}

fn memory_section(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let ram_type = app.settings.get_i64("LaunchRamType").clamp(0, 2);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("内存分配")
                .size(FONT_SECTION)
                .strong()
                .color(p.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(match ram_type {
                    0 => "自动计算",
                    1 => "按档位",
                    _ => "自定义",
                })
                .size(FONT_CAPTION)
                .color(p.text_faint),
            );
        });
    });
    ui.add_space(SPACE_8);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_8;
        for (v, label) in [(0i64, "自动"), (1, "档位"), (2, "固定")] {
            if widgets::seg_button(ui, p, label, ram_type == v).clicked() {
                app.settings.set("LaunchRamType", v);
            }
        }
    });
    ui.add_space(SPACE_8);

    ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(60.0);
    match ram_type {
        0 => {
            let inst = app.current_instance();
            let rec = inst
                .map(|i| {
                    bcl_kernel::memory::recommend_mb(
                        &i.dir,
                        i.modable(),
                        i.loader == bcl_kernel::instance::LoaderKind::OptiFine,
                    )
                })
                .unwrap_or_else(|| bcl_kernel::memory::available_mb() as u32);
            ui.label(
                RichText::new(format!(
                    "按 Mod 数量与可用内存自动计算：{}（可用 {}）",
                    bcl_kernel::util::format_bytes(rec as u64 * 1024 * 1024),
                    bcl_kernel::util::format_bytes(
                        bcl_kernel::memory::available_mb() * 1024 * 1024
                    )
                ))
                .size(FONT_CAPTION)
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
                    "约 {}",
                    bcl_kernel::util::format_bytes(
                        bcl_kernel::memory::manual_ram_mb(step) as u64 * 1024 * 1024
                    )
                ))
                .size(FONT_CAPTION)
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
}

fn server_section(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(
        RichText::new("自动进入服务器")
            .size(FONT_SECTION)
            .strong()
            .color(p.text),
    );
    ui.add_space(SPACE_8);
    let w = ui.available_width();
    widgets::text_input(
        ui,
        p,
        &mut app.launch_server,
        "例如 play.example.com:25565",
        w,
    );
    ui.add_space(SPACE_8);
    ui.label(
        RichText::new("留空则启动后停在主菜单")
            .size(FONT_CAPTION)
            .color(p.text_faint),
    );
}

/// 皮肤预览：从皮肤纹理里裁出头部正面与躯干正面拼成一个人形。
///
/// 之前是直接 `Image::new(tex)` 把整张 64×64 纹理缩放出来，屏幕上只是
/// 一片五颜六色的方块拼贴，看不出是皮肤。头部 (8,8)-(16,16) 与躯干
/// (20,20)-(28,32) 在 64×32 与 64×64 两种格式里位置相同，不必区分。
fn skin_preview(ui: &mut egui::Ui, tex: &egui::TextureHandle) {
    let w = 40.0;
    let head_h = w;
    let body_h = w * 1.5;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, head_h + body_h), egui::Sense::hover());

    // uv 是相对纹理尺寸的归一化坐标，64×32 老格式的 y 分母不同
    let size = tex.size_vec2();
    let (tw, th) = (size.x.max(1.0), size.y.max(1.0));
    let uv = |x0: f32, y0: f32, x1: f32, y1: f32| {
        egui::Rect::from_min_max(egui::pos2(x0 / tw, y0 / th), egui::pos2(x1 / tw, y1 / th))
    };
    let painter = ui.painter();
    painter.image(
        tex.id(),
        egui::Rect::from_min_size(rect.min, Vec2::new(w, head_h)),
        uv(8.0, 8.0, 16.0, 16.0),
        egui::Color32::WHITE,
    );
    painter.image(
        tex.id(),
        egui::Rect::from_min_size(rect.min + Vec2::new(0.0, head_h), Vec2::new(w, body_h)),
        uv(20.0, 20.0, 28.0, 32.0),
        egui::Color32::WHITE,
    );
}

fn skin_section(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(
        RichText::new("当前皮肤")
            .size(FONT_SECTION)
            .strong()
            .color(p.text),
    );
    ui.add_space(SPACE_8);
    let local = app.settings.get_string("LaunchLocalSkin");
    ui.horizontal(|ui| {
        if let Some(tex) = &app.skin_body_texture {
            skin_preview(ui, tex);
            ui.add_space(SPACE_12);
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(&app.auth.name).size(FONT_BODY).color(p.text));
            ui.add_space(SPACE_4);
            ui.label(
                RichText::new(bcl_kernel::auth::skin_model(&app.auth.uuid))
                    .size(FONT_CAPTION)
                    .color(p.text_faint),
            );
            ui.add_space(SPACE_8);
            ui.horizontal(|ui| {
                if widgets::small_button(ui, p, "导入皮肤", p.primary).clicked() {
                    app.pick_local_skin();
                }
                if !local.is_empty()
                    && widgets::small_button(ui, p, "清除本地皮肤", p.text_dim).clicked()
                {
                    app.clear_local_skin();
                }
            });
        });
    });
    ui.add_space(SPACE_8);
    let tip = if app.skin_body_texture.is_none() {
        "支持 64×64 / 64×32 的 PNG，也可以直接把皮肤文件拖进窗口"
    } else if app.auth.user_type == "legacy" {
        "离线账号启动时会注入本地皮肤服务，游戏内生效"
    } else if local.is_empty() {
        "当前显示的是账号皮肤"
    } else {
        "本地皮肤只影响预览与离线启动，正版账号请到官网更换皮肤"
    };
    ui.label(RichText::new(tip).size(FONT_CAPTION).color(p.text_faint));
}

fn env_section(app: &App, ui: &mut egui::Ui, p: Palette) {
    ui.label(
        RichText::new("运行环境")
            .size(FONT_SECTION)
            .strong()
            .color(p.text),
    );
    ui.add_space(SPACE_8);
    if app.current_instance().is_none() {
        ui.label(
            RichText::new("选择版本后显示加载器、Java 与占用空间")
                .size(FONT_CAPTION)
                .color(p.text_faint),
        );
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(SPACE_8);
        env_chips(app, ui, p);
    });
}

fn tips(ui: &mut egui::Ui, p: Palette) {
    ui.label(
        RichText::new("小提示")
            .size(FONT_SECTION)
            .strong()
            .color(p.text),
    );
    ui.add_space(SPACE_8);
    ui.label(
        RichText::new("内存留 2~4 GB 给系统更稳\n启动设置会即时保存\n日志报错可点「分析日志」")
            .size(FONT_CAPTION)
            .color(p.text_faint),
    );
}

// ---------------------------------------------------------------------------
// 运行日志
// ---------------------------------------------------------------------------

fn log_panel(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::pane(ui, p, |ui| {
        reset_spacing(ui);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("运行日志")
                    .size(FONT_SECTION)
                    .strong()
                    .color(p.text),
            );
            if app.game.is_some() {
                ui.add_space(SPACE_4);
                widgets::chip(ui, p, "运行中", p.success);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::small_button(ui, p, "清空", p.text_dim).clicked() {
                    app.log.clear();
                }
                if widgets::ghost_button(ui, p, "分析日志").clicked() {
                    app.analyze_crash();
                }
            });
        });
        ui.add_space(SPACE_8);
        widgets::separator(ui, p);
        ui.add_space(SPACE_8);
        log_body(app, ui, p);
    });
}

fn log_body(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let avail = ui.available_height();
    widgets::log_view(ui, p, &app.log, avail, "launch-log");
}

/// 小窗模式：设置与日志共用一张卡片，用页签切换。
fn tabbed(app: &mut App, ui: &mut egui::Ui, p: Palette, height: f32) {
    let id = ui.make_persistent_id("launch-tab");
    let mut tab = ui.data(|d| d.get_temp::<u8>(id)).unwrap_or(0);

    widgets::pane(ui, p, |ui| {
        reset_spacing(ui);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), (height - 28.0).max(80.0)),
            Layout::top_down(Align::Min),
            |ui| {
                reset_spacing(ui);
                ui.horizontal(|ui| {
                    for (v, label) in [(0u8, "启动设置"), (1u8, "运行日志")] {
                        if widgets::seg_button(ui, p, label, tab == v).clicked() && tab != v {
                            tab = v;
                            ui.data_mut(|d| d.insert_temp(id, v));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if tab == 0 {
                            ui.label(
                                RichText::new("自动保存")
                                    .size(FONT_CAPTION)
                                    .color(p.text_faint),
                            );
                        } else {
                            if widgets::small_button(ui, p, "清空", p.text_dim).clicked() {
                                app.log.clear();
                            }
                            if widgets::ghost_button(ui, p, "分析日志").clicked() {
                                app.analyze_crash();
                            }
                        }
                    });
                });
                ui.add_space(SPACE_8);
                widgets::separator(ui, p);
                ui.add_space(SPACE_12);

                if tab == 0 {
                    egui::ScrollArea::vertical()
                        .id_salt("launch-tab-settings")
                        .auto_shrink([false, false])
                        .show(ui, |ui| settings_body(app, ui, p, true));
                } else {
                    log_body(app, ui, p);
                }
            },
        );
    });
}
