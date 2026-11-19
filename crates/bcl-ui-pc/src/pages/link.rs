//! 服务器页 —— 对应 PCL 的 `PageLink`（服务器入口部分）。
//!
//! PCL 的联机页核心是 EasyTier P2P 组网；那套要打包外部二进制、协调网络环境，
//! 跨平台成本很高。这里先做不依赖外部程序的半边：**服务器列表 + 服务器状态查询**。
//! 点「加入」会用 `--server` 参数直接启动游戏。
//!
//! 布局：顶部一条紧凑工具条（邀请码 / 添加服务器，添加表单可折叠），
//! 主体是「左侧列表 + 右侧详情」两栏 —— 列表常驻，避免表单把主要操作挤到屏幕外。

use crate::app::App;
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::util;
use egui::{Align, Color32, Layout, RichText, Vec2};

/// 折叠状态存在 egui 的临时数据里，避免为一个 UI 开关新增 App 字段。
fn add_open_id(ui: &egui::Ui) -> egui::Id {
    ui.make_persistent_id("link-add-open")
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    header(app, ui, p);
    widgets::v_gap(ui);
    toolbar(app, ui, p);
    ui.add_space(theme::PAGE_GAP);

    if app.servers.is_empty() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state_icon(
                ui,
                p,
                theme::Icon::Link,
                "还没有服务器：在上方粘贴邀请码，或点「添加服务器」填地址",
            );
        });
        return;
    }

    body(app, ui, p);
}

// ---------------------------------------------------------------------------
// 标题
// ---------------------------------------------------------------------------

fn header(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new("服务器")
                .size(theme::FONT_TITLE)
                .strong()
                .color(p.text),
        );
        if !app.servers.is_empty() {
            widgets::chip(ui, p, &format!("{} 个", app.servers.len()), p.text_dim);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "刷新状态").clicked() {
                app.ping_servers();
            }
        });
    });
    ui.add_space(theme::SPACE_4);
    ui.label(
        RichText::new("管理服务器列表，一键进入；Ping 走官方服务器列表协议")
            .size(theme::FONT_CAPTION)
            .color(p.text_dim),
    );
}

// ---------------------------------------------------------------------------
// 顶部工具条
// ---------------------------------------------------------------------------

fn toolbar(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let open_id = add_open_id(ui);
    let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);

    widgets::surface(ui, p, widgets::Level::Low, widgets::CARD_PAD, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            // 输入框吃掉除按钮以外的全部宽度，宽窗口下也不会空出一大截
            let input_w = (ui.available_width() - 196.0).clamp(150.0, 460.0);
            let resp = widgets::text_input(
                ui,
                p,
                &mut app.invite_input,
                "粘贴邀请码或含【邀请码】的消息…",
                input_w,
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if widgets::primary_button(ui, p, "解析").clicked() || enter {
                parse_invite(app);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if open { "收起" } else { "添加服务器" };
                if widgets::ghost_button(ui, p, label).clicked() {
                    ui.data_mut(|d| d.insert_temp(open_id, !open));
                }
            });
        });

        // ---- 折叠的添加表单 ----
        if open {
            ui.add_space(theme::SPACE_12);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                widgets::text_input(ui, p, &mut app.server_name_input, "备注名（可空）", 130.0);
                // 不设上限：地址框吃掉剩余宽度，右侧「添加」与上一行的「收起」对齐
                let addr_w = (ui.available_width() - 86.0).max(150.0);
                let resp = widgets::text_input(
                    ui,
                    p,
                    &mut app.server_input,
                    "地址，例如 mc.example.com:25565",
                    addr_w,
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if widgets::primary_button(ui, p, "添加").clicked() || enter {
                    app.add_server();
                }
            });
            ui.add_space(theme::SPACE_8);
            ui.label(
                RichText::new("支持 host 或 host:port；域名会自动解析 _minecraft._tcp SRV 记录")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        }

        // ---- 邀请码结果 / 说明 ----
        if let Some(r) = &app.invite_result {
            ui.add_space(theme::SPACE_8);
            ui.label(
                RichText::new(r)
                    .size(theme::FONT_CAPTION)
                    .color(if r.starts_with("失败") {
                        p.danger
                    } else {
                        p.success
                    }),
            );
        }
        if !open && app.invite_result.is_none() {
            ui.add_space(theme::SPACE_8);
            ui.label(
                RichText::new("邀请码仅做校验与规范化；EasyTier P2P 组网需要外部二进制")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        }
    });
}

fn parse_invite(app: &mut App) {
    match bcl_kernel::invite::parse(&app.invite_input) {
        Ok(code) => {
            app.invite_result = Some(format!(
                "端口 {} · 网络 {} · 节点 {} · v{}",
                code.port, code.network_name, code.node_id, code.version
            ));
            bcl_kernel::util::copy_to_clipboard(&code.raw);
            app.hint_success("邀请码有效，已复制规范化代码");
        }
        Err(e) => {
            app.invite_result = Some(format!("失败：{e}"));
            app.hint_error(e);
        }
    }
}

// ---------------------------------------------------------------------------
// 主体：列表 + 详情
// ---------------------------------------------------------------------------

fn body(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let total_h = ui.available_height();
    // 列表占可用宽度的 36%，窄窗口下把更多宽度让给右侧详情
    let list_w = (ui.available_width() * 0.36).clamp(190.0, 280.0);

    ui.horizontal_top(|ui| {
        // 两栏之间用显式间隔，去掉默认 item_spacing，
        // 保证与启动页、侧边栏的间隔完全一致
        ui.spacing_mut().item_spacing.x = 0.0;

        ui.allocate_ui_with_layout(
            Vec2::new(list_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                // 父布局列间距为 0，子栏恢复默认间距，卡片里控件才不会贴在一起
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                widgets::pane(ui, p, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut picked = None;
                            let mut removed = None;
                            for (idx, entry) in app.servers.iter().enumerate() {
                                let key = entry.display_address();
                                let status = app.server_states.get(&key).and_then(|s| s.as_ref());
                                let selected = app.server_selected == idx;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let row_w = (ui.available_width() - 46.0).max(60.0);
                                    if server_row(ui, p, entry, status, selected, row_w).clicked() {
                                        picked = Some(idx);
                                    }
                                    if widgets::small_button(ui, p, "移除", p.danger, 24.0)
                                        .clicked()
                                    {
                                        removed = Some(idx);
                                    }
                                });
                                ui.add_space(theme::SPACE_4);
                            }
                            if let Some(idx) = picked {
                                app.server_selected = idx;
                            }
                            if let Some(idx) = removed {
                                app.remove_server(idx);
                            }
                        });
                });
            },
        );

        ui.add_space(theme::PAGE_GAP);

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), total_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                widgets::pane(ui, p, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("server-detail")
                        .auto_shrink([false, false])
                        .show(ui, |ui| detail(app, ui, p));
                });
            },
        );
    });
}

/// 列表行：悬停/选中的底色过渡、按下内收，全部画在自身矩形内部。
#[allow(clippy::too_many_arguments)]
fn server_row(
    ui: &mut egui::Ui,
    p: Palette,
    entry: &bcl_kernel::server::ServerEntry,
    status: Option<&bcl_kernel::server::ServerStatus>,
    selected: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 46.0), egui::Sense::click());
    let (hover, press) = widgets::hover_press(ui, &resp);
    let sel = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("sel"), selected, theme::MOTION_BASE);
    let draw = rect.shrink(press);

    if hover > 0.01 {
        widgets::squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_ITEM,
            fade(p.card_hover, hover),
        );
    }
    if sel > 0.01 {
        widgets::squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_ITEM,
            fade(p.primary_bg, sel),
        );
    }
    if press > 0.01 {
        widgets::squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_ITEM,
            Color32::from_black_alpha((12.0 * press) as u8),
        );
    }

    // 状态点
    let (dot, sub) = match status {
        Some(s) => (
            p.success,
            format!(
                "{} · {} ms · {}",
                s.players_text(),
                s.latency_ms,
                util::truncate(&s.version_name, 16)
            ),
        ),
        None => (p.text_faint, "未知（点击刷新状态）".to_string()),
    };
    ui.painter().circle_filled(
        egui::pos2(draw.right() - 12.0, draw.center().y),
        3.5 * (1.0 - 0.15 * press),
        dot,
    );

    // 自绘文本按剩余宽度截断：右侧要留出状态点和内边距
    let name_color = mix(p.text, p.primary, sel);
    let name = widgets::truncated_galley(
        ui,
        &entry.name,
        egui::FontId::proportional(theme::FONT_BODY),
        name_color,
        draw.width() - 34.0,
    );
    ui.painter().galley(
        egui::pos2(
            draw.left() + 10.0,
            draw.center().y - 8.0 - name.size().y / 2.0,
        ),
        name,
        name_color,
    );
    let sub_galley = widgets::truncated_galley(
        ui,
        &sub,
        egui::FontId::proportional(theme::FONT_CAPTION),
        p.text_faint,
        draw.width() - 34.0,
    );
    ui.painter().galley(
        egui::pos2(
            draw.left() + 10.0,
            draw.center().y + 9.0 - sub_galley.size().y / 2.0,
        ),
        sub_galley,
        p.text_faint,
    );

    resp
}

fn detail(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let Some(entry) = app.servers.get(app.server_selected).cloned() else {
        widgets::card_flat(ui, p, |ui| {
            widgets::empty_state_icon(ui, p, theme::Icon::Link, "左侧选择一个服务器");
        });
        return;
    };
    let key = entry.display_address();
    let status = app.server_states.get(&key).and_then(|s| s.clone());

    widgets::card_flat(ui, p, |ui| {
        ui.horizontal(|ui| {
            // 给右侧「加入服务器」按钮预留宽度；标题强制单行省略，
            // 否则长名字会换行后钻到按钮下面
            let info_w = (ui.available_width() - 120.0).max(100.0);
            ui.vertical(|ui| {
                ui.set_max_width(info_w);
                ui.add(
                    egui::Label::new(RichText::new(&entry.name).size(19.0).strong().color(p.text))
                        .truncate(),
                );
                ui.add_space(theme::SPACE_4);
                ui.add(
                    egui::Label::new(
                        RichText::new(entry.display_address())
                            .size(theme::FONT_CAPTION)
                            .color(p.text_dim),
                    )
                    .truncate(),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if widgets::primary_button(ui, p, "加入服务器").clicked() {
                    app.join_server(app.server_selected);
                }
            });
        });

        ui.add_space(theme::SPACE_8);

        match &status {
            Some(s) => {
                ui.horizontal(|ui| {
                    widgets::chip(ui, p, &s.players_text(), p.success);
                    widgets::chip(ui, p, &format!("{} ms", s.latency_ms), p.primary);
                    widgets::chip(ui, p, &s.version_name, p.text_dim);
                });
                if let Some(srv) = &s.srv_target {
                    ui.add_space(theme::SPACE_8);
                    ui.label(
                        RichText::new(format!("SRV 记录：{srv}"))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_faint),
                    );
                }
                ui.add_space(theme::SPACE_8);
                widgets::separator(ui, p);
                ui.add_space(theme::SPACE_8);
                if s.motd.is_empty() {
                    ui.label(
                        RichText::new("（无 MOTD）")
                            .size(theme::FONT_CAPTION)
                            .color(p.text_faint),
                    );
                } else {
                    for line in s.motd.lines().take(6) {
                        ui.label(RichText::new(line).size(theme::FONT_CAPTION).color(p.text));
                    }
                }
            }
            None => {
                ui.label(
                    RichText::new("尚未获取状态。点右上角「刷新状态」试试。")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            }
        }
    });

    widgets::v_gap(ui);

    widgets::card_titled_flat(ui, p, "说明", |ui| {
        for text in [
            "「加入服务器」会用 --server 参数直接启动游戏，登录后自动进入。",
            "需要先在「启动」页选好版本、并确认能正常启动。",
            "Ping 走的是官方 Server List Ping 协议（1.7+），不依赖任何外部程序。",
            "域名会自动解析 _minecraft._tcp SRV 记录（如 2b2t.org / hypixel.net），无需手填真实地址。",
        ] {
            ui.label(
                RichText::new(format!("· {text}"))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
            );
        }
    });
}

// ---------------------------------------------------------------------------
// 颜色工具
// ---------------------------------------------------------------------------

/// 只缩放透明度，用来叠出"淡入的底色"。
fn fade(c: Color32, t: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        c.r(),
        c.g(),
        c.b(),
        (c.a() as f32 * t.clamp(0.0, 1.0)) as u8,
    )
}

/// 不改变透明度地混合两个颜色（文字色过渡用）。
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t) as u8;
    Color32::from_rgba_unmultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        f(a.a(), b.a()),
    )
}
