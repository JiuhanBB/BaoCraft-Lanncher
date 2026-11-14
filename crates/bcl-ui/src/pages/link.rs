//! 服务器页 —— 对应 PCL 的 `PageLink`（服务器入口部分）。
//!
//! PCL 的联机页核心是 EasyTier P2P 组网；那套要打包外部二进制、协调网络环境，
//! 跨平台成本很高。这里先做不依赖外部程序的半边：**服务器列表 + 服务器状态查询**。
//! 点「加入」会用 `--server` 参数直接启动游戏。

use crate::app::App;
use crate::theme::Palette;
use crate::widgets;
use bcl_core::util;
use egui::{Align, Layout, RichText, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("服务器").size(24.0).strong().color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "刷新状态").clicked() {
                app.ping_servers();
            }
        });
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new("管理服务器列表，一键进入；支持 Minecraft 服务器列表 Ping")
            .size(12.5)
            .color(p.text_dim),
    );
    ui.add_space(14.0);

    // F3：邀请码解析（PCL PageLink 的加入房间入口）
    widgets::card(ui, p, |ui| {
        ui.label(
            RichText::new("联机邀请码")
                .size(13.0)
                .strong()
                .color(p.text),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            widgets::text_input(
                ui,
                p,
                &mut app.invite_input,
                "粘贴邀请码或含【邀请码】的消息…",
                340.0,
            );
            if widgets::primary_button(ui, p, "解析").clicked() {
                match bcl_core::invite::parse(&app.invite_input) {
                    Ok(code) => {
                        app.invite_result = Some(format!(
                            "端口 {} · 网络 {} · 节点 {} · v{}",
                            code.port, code.network_name, code.node_id, code.version
                        ));
                        bcl_core::util::copy_to_clipboard(&code.raw);
                        app.hint_success("邀请码有效，已复制规范化代码");
                    }
                    Err(e) => {
                        app.invite_result = Some(format!("✗ {e}"));
                        app.hint_error(e);
                    }
                }
            }
        });
        if let Some(r) = &app.invite_result {
            ui.label(RichText::new(r).size(11.5).color(if r.starts_with('✗') {
                p.danger
            } else {
                p.success
            }));
        }
        ui.label(
            RichText::new("EasyTier P2P 组网需要外部二进制，当前仅做邀请码校验与规范化")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    // 联机会话（EasyTier 进程编排）
    widgets::card_titled(ui, p, "联机会话", |ui| {
        if app.link.is_some() {
            ui.label(RichText::new(&app.link_status).size(12.5).color(p.success));
            if !app.link_code.is_empty() {
                ui.label(
                    RichText::new(format!("邀请码：{}", app.link_code))
                        .size(12.0)
                        .color(p.primary),
                );
            }
            if !app.link_game_address.is_empty() {
                ui.label(
                    RichText::new(format!("游戏地址：{}", app.link_game_address))
                        .size(11.5)
                        .color(p.text_dim),
                );
            }
            // 最近日志（PCL 的 LogHistory 也会在失败提示里给用户看）
            if let Some(proc) = &app.link {
                let recent = proc.recent_log(8);
                if !recent.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new("联机模块输出").size(11.5).color(p.text_dim));
                    for line in recent {
                        ui.label(RichText::new(line).size(10.5).color(p.text_faint));
                    }
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !app.link_code.is_empty() && widgets::ghost_button(ui, p, "复制邀请码").clicked()
                {
                    bcl_core::util::copy_to_clipboard(&format!(
                        "在 BCL 启动器中输入邀请码【{}】，即可加入联机房间！",
                        app.link_code
                    ));
                    app.hint("已复制");
                }
                if widgets::primary_button(ui, p, "进入游戏").clicked() {
                    app.launch_server = app.link_game_address.clone();
                    app.page = crate::app::Page::Launch;
                }
                if widgets::danger_button(ui, p, "关闭房间").clicked() {
                    app.stop_link();
                }
            });
        } else {
            ui.label(
                RichText::new("需要 EasyTier 联机模块；把二进制放到配置目录的 EasyTier/ 下")
                    .size(11.5)
                    .color(p.text_faint),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "房主：先在游戏里点「对局域网开放」，把聊天栏显示的端口号填到下面\
                     （不是 25565）。填错端口朋友会连不上。",
                )
                .size(11.5)
                .color(p.warning),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut port = app.settings.get_i64("LinkServerPort").clamp(1024, 65535);
                ui.label(RichText::new("房主端口").size(12.0).color(p.text_dim));
                if ui
                    .add(
                        egui::DragValue::new(&mut port)
                            .range(1024..=65535)
                            .speed(1.0),
                    )
                    .changed()
                {
                    app.settings.set("LinkServerPort", port);
                }
                if widgets::primary_button(ui, p, "创建房间").clicked() {
                    app.start_link_host();
                }
                if !app.invite_input.trim().is_empty()
                    && widgets::ghost_button(ui, p, "加入房间").clicked()
                {
                    let code = app.invite_input.clone();
                    app.join_link(&code);
                }
            });
            // 联机模块（EasyTier）来源
            let mut module_url = app.settings.get_string("LinkModuleUrl");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if widgets::text_input(
                    ui,
                    p,
                    &mut module_url,
                    "联机模块 zip 下载地址（可留空，手动放到 EasyTier/）",
                    300.0,
                )
                .changed()
                {
                    app.settings.set("LinkModuleUrl", module_url);
                }
                if widgets::ghost_button(ui, p, "下载模块").clicked() {
                    app.download_link_module();
                }
            });
            let mut et_path = app.settings.get_string("LinkEasyTierPath");
            ui.horizontal(|ui| {
                if widgets::text_input(ui, p, &mut et_path, "自定义模块目录（可留空）", 300.0)
                    .changed()
                {
                    app.settings.set("LinkEasyTierPath", et_path);
                }
                if widgets::ghost_button(ui, p, "打开目录").clicked() {
                    let dir = bcl_core::paths::PATHS.appdata.join("EasyTier");
                    std::fs::create_dir_all(&dir).ok();
                    let _ = bcl_core::util::open_folder(&dir);
                }
            });

            let mut peer = app.settings.get_string("LinkCustomPeer");
            ui.add_space(4.0);
            if widgets::text_input(
                ui,
                p,
                &mut peer,
                "自定义节点，如 tcp://1.2.3.4:11010",
                360.0,
            )
            .changed()
            {
                app.settings.set("LinkCustomPeer", peer);
            }
            let mut latency = app.settings.get_i64("LinkLatencyMode").clamp(0, 1);
            ui.horizontal(|ui| {
                ui.label(RichText::new("连接模式").size(11.5).color(p.text_faint));
                for (v, label) in [(0i64, "优先直连"), (1, "优先低延迟")] {
                    if ui
                        .radio_value(&mut latency, v, RichText::new(label).size(11.5))
                        .changed()
                    {
                        app.settings.set("LinkLatencyMode", latency);
                    }
                }
            });
        }
    });

    ui.add_space(12.0);

    // 添加表单
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            widgets::text_input(ui, p, &mut app.server_name_input, "备注名（可空）", 150.0);
            widgets::text_input(
                ui,
                p,
                &mut app.server_input,
                "地址，例如 mc.example.com:25565",
                300.0,
            );
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if widgets::primary_button(ui, p, "添加").clicked() || enter {
                app.add_server();
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("支持 host 或 host:port；Ping 走官方协议，不依赖外部程序")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    if app.servers.is_empty() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "还没有添加服务器");
        });
        return;
    }

    let total_h = ui.available_height();
    ui.horizontal_top(|ui| {
        // 左：列表
        ui.allocate_ui_with_layout(
            Vec2::new(300.0, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                egui::Frame::NONE
                    .fill(p.card)
                    .corner_radius(crate::theme::RADIUS_CARD)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut picked = None;
                                let mut removed = None;
                                for (idx, entry) in app.servers.iter().enumerate() {
                                    let key = entry.display_address();
                                    let status =
                                        app.server_states.get(&key).and_then(|s| s.as_ref());
                                    ui.horizontal(|ui| {
                                        let row_width = (ui.available_width() - 46.0).max(60.0);
                                        let resp = server_row(
                                            ui,
                                            p,
                                            entry,
                                            status,
                                            app.server_selected == idx,
                                            row_width,
                                        );
                                        if resp.clicked() {
                                            picked = Some(idx);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("移除")
                                                        .size(10.5)
                                                        .color(p.danger),
                                                )
                                                .fill(egui::Color32::TRANSPARENT)
                                                .corner_radius(crate::theme::RADIUS_SMALL),
                                            )
                                            .clicked()
                                        {
                                            removed = Some(idx);
                                        }
                                    });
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

        ui.add_space(12.0);

        // 右：详情
        ui.allocate_ui_with_layout(
            Vec2::new((ui.available_width() - 10.0).max(0.0), total_h),
            Layout::top_down(Align::Min),
            |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| detail(app, ui, p));
            },
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn server_row(
    ui: &mut egui::Ui,
    p: Palette,
    entry: &bcl_core::server::ServerEntry,
    status: Option<&bcl_core::server::ServerStatus>,
    selected: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 44.0), egui::Sense::click());

    let bg = if selected {
        p.primary_bg
    } else if resp.hovered() {
        p.card_hover
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, crate::theme::RADIUS_ITEM, bg);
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
    ui.painter()
        .circle_filled(egui::pos2(rect.right() - 12.0, rect.center().y), 3.5, dot);

    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y - 8.0),
        egui::Align2::LEFT_CENTER,
        util::truncate(&entry.name, 18),
        egui::FontId::proportional(13.0),
        if selected { p.primary } else { p.text },
    );
    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y + 9.0),
        egui::Align2::LEFT_CENTER,
        util::truncate(&sub, 30),
        egui::FontId::proportional(10.5),
        p.text_faint,
    );

    resp
}

fn detail(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let Some(entry) = app.servers.get(app.server_selected).cloned() else {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "左侧选择一个服务器");
        });
        return;
    };
    let key = entry.display_address();
    let status = app.server_states.get(&key).and_then(|s| s.clone());

    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(&entry.name).size(19.0).strong().color(p.text));
                ui.add_space(2.0);
                ui.label(
                    RichText::new(entry.display_address())
                        .size(12.5)
                        .color(p.text_dim),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if widgets::primary_button(ui, p, "加入服务器").clicked() {
                    app.join_server(app.server_selected);
                }
            });
        });

        ui.add_space(10.0);

        match &status {
            Some(s) => {
                ui.horizontal(|ui| {
                    widgets::chip(ui, p, &s.players_text(), p.success);
                    widgets::chip(ui, p, &format!("{} ms", s.latency_ms), p.primary);
                    widgets::chip(ui, p, &s.version_name, p.text_dim);
                });
                if let Some(srv) = &s.srv_target {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("SRV → {srv}"))
                            .size(11.5)
                            .color(p.text_faint),
                    );
                }
                ui.add_space(8.0);
                widgets::separator(ui, p);
                ui.add_space(8.0);
                if s.motd.is_empty() {
                    ui.label(RichText::new("（无 MOTD）").size(12.5).color(p.text_faint));
                } else {
                    for line in s.motd.lines().take(6) {
                        ui.label(RichText::new(line).size(13.0).color(p.text));
                    }
                }
            }
            None => {
                ui.label(
                    RichText::new("尚未获取状态。点右上角「刷新状态」试试。")
                        .size(12.5)
                        .color(p.text_faint),
                );
            }
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "说明", |ui| {
        for text in [
            "「加入服务器」会用 --server 参数直接启动游戏，登录后自动进入。",
            "需要先在「启动」页选好版本、并确认能正常启动。",
            "Ping 走的是官方 Server List Ping 协议（1.7+），不依赖任何外部程序。",
            "域名会自动解析 _minecraft._tcp SRV 记录（如 2b2t.org / hypixel.net），无需手填真实地址。",
        ] {
            ui.label(
                RichText::new(format!("· {text}"))
                    .size(12.0)
                    .color(p.text_dim),
            );
        }
    });
}
