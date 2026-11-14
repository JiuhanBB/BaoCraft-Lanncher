//! 版本页 —— 对应 PCL 的 `PageInstanceLeft` / `PageInstanceOverall` / `PageInstanceMod`。

use crate::app::{App, InstanceTab};
use crate::theme::Palette;
use crate::widgets;
use bcl_core::instance::InstanceState;
use bcl_core::util;
use egui::{Align, Layout, RichText, Vec2};

pub fn state_text(state: InstanceState) -> &'static str {
    match state {
        InstanceState::Ready => "可启动",
        InstanceState::NeedDownload => "需补全",
        InstanceState::Error => "损坏",
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("版本管理").size(24.0).strong().color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "刷新").clicked() {
                app.refresh_instances();
            }
            if widgets::ghost_button(ui, p, "打开目录").clicked() {
                let _ = util::open_folder(&bcl_core::paths::PATHS.versions());
            }
            if widgets::ghost_button(ui, p, "导入整合包").clicked() {
                app.modpack_open = !app.modpack_open;
            }
        });
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new(format!(
            "共 {} 个版本 · {}",
            app.instances.len(),
            bcl_core::paths::PATHS.versions().display()
        ))
        .size(12.5)
        .color(p.text_dim),
    );
    // 整合包导入面板
    if app.modpack_open {
        ui.add_space(10.0);
        widgets::card(ui, p, |ui| {
            ui.label(
                RichText::new("把 .zip 整合包拖进窗口即可导入，也可以直接填路径")
                    .size(12.5)
                    .color(p.text_dim),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let resp = widgets::text_input(
                    ui,
                    p,
                    &mut app.modpack_path,
                    "/home/user/Downloads/整合包.zip 或 .mrpack",
                    460.0,
                );
                let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if widgets::primary_button(ui, p, "导入").clicked() || submit {
                    let path = std::path::PathBuf::from(app.modpack_path.trim());
                    if path.as_os_str().is_empty() {
                        app.hint_error("请填写整合包路径");
                    } else {
                        app.import_modpack(path);
                        app.modpack_open = false;
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "支持 CurseForge / Modrinth(.mrpack) / HMCL / MCBBS / MultiMC / 通用压缩包",
                )
                .size(11.0)
                .color(p.text_faint),
            );
        });
    }

    ui.add_space(14.0);

    let total_h = ui.available_height();
    let left_w = 260.0;

    ui.horizontal_top(|ui| {
        // ---- 左：版本列表 ----
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                egui::Frame::NONE
                    .fill(p.card)
                    .corner_radius(crate::theme::RADIUS_CARD)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        // N8：排序 / 筛选（PCL VersionSort / VersionFilter）
                        let mut sort = app.settings.get_string("VersionSort");
                        if sort.is_empty() {
                            sort = "name".into();
                        }
                        let mut filter = app.settings.get_string("VersionFilter");
                        if filter.is_empty() {
                            filter = "all".into();
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("排序").size(11.0).color(p.text_faint));
                            for (v, label) in [("name", "名称"), ("time", "时间")] {
                                if ui
                                    .selectable_label(sort == v, RichText::new(label).size(11.0))
                                    .clicked()
                                {
                                    sort = v.to_string();
                                    app.settings.set("VersionSort", sort.clone());
                                    let _ = app.settings.save();
                                }
                            }
                            ui.add_space(6.0);
                            ui.label(RichText::new("筛选").size(11.0).color(p.text_faint));
                            for (v, label) in [("all", "全部"), ("favorite", "收藏")] {
                                if ui
                                    .selectable_label(filter == v, RichText::new(label).size(11.0))
                                    .clicked()
                                {
                                    filter = v.to_string();
                                    app.settings.set("VersionFilter", filter.clone());
                                    let _ = app.settings.save();
                                }
                            }
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if app.instances.is_empty() {
                                    widgets::empty_state(ui, p, "还没有安装任何版本");
                                }
                                let mut picked = None;
                                let hidden = app.version_hidden.clone();
                                let show_hidden = app.temp_show_hidden_versions;
                                let favorites = app.version_favorites.clone();
                                // 收藏的排前面（PCL 收藏夹）
                                let mut order: Vec<usize> = (0..app.instances.len())
                                    .filter(|&i| {
                                        show_hidden || !hidden.contains(&app.instances[i].id)
                                    })
                                    .filter(|&i| {
                                        filter != "favorite"
                                            || favorites.contains(&app.instances[i].id)
                                    })
                                    .collect();
                                // 收藏永远置顶；再按所选方式排序
                                match sort.as_str() {
                                    // 按版本发布时间倒序（没有 releaseTime 的排后面）
                                    "time" => order.sort_by_key(|&i| {
                                        let inst = &app.instances[i];
                                        let when = inst
                                            .json
                                            .as_ref()
                                            .and_then(|j| j.release_time.clone())
                                            .unwrap_or_default();
                                        (
                                            if favorites.contains(&inst.id) { 0 } else { 1 },
                                            std::cmp::Reverse(when),
                                        )
                                    }),
                                    _ => order.sort_by_key(|&i| {
                                        (
                                            if favorites.contains(&app.instances[i].id) {
                                                0
                                            } else {
                                                1
                                            },
                                            app.instances[i].id.to_lowercase(),
                                        )
                                    }),
                                }
                                for &idx in &order {
                                    let inst = &app.instances[idx];
                                    let selected = app.selected == idx;
                                    let resp = instance_row(
                                        ui,
                                        p,
                                        inst,
                                        selected,
                                        favorites.contains(&inst.id),
                                    );
                                    if resp.clicked() {
                                        picked = Some(idx);
                                    }
                                }
                                if let Some(idx) = picked {
                                    app.selected = idx;
                                    app.refresh_mods();
                                } else if let Some(idx) =
                                    clamp_visible_selection(&order, app.selected)
                                {
                                    // 当前选中的版本被「收藏」筛选或隐藏掉了：
                                    // 跳到第一个可见项，避免右侧显示一个列表里没有的版本
                                    app.selected = idx;
                                    app.refresh_mods();
                                }
                            });
                    });
            },
        );

        ui.add_space(12.0);

        // ---- 右：详情 ----
        // 减去一点宽度，给滚动条留位置，避免卡片右边框被裁掉
        ui.allocate_ui_with_layout(
            Vec2::new((ui.available_width() - 10.0).max(0.0), total_h),
            Layout::top_down(Align::Min),
            |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        detail(app, ui, p);
                    });
            },
        );
    });
}

fn instance_row(
    ui: &mut egui::Ui,
    p: Palette,
    inst: &bcl_core::instance::Instance,
    selected: bool,
    favorite: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 46.0), egui::Sense::click());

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

    let text_color = if selected { p.primary } else { p.text };
    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y - 7.0),
        egui::Align2::LEFT_CENTER,
        util::truncate(&inst.display_name(), 22),
        egui::FontId::proportional(13.0),
        text_color,
    );

    let state_color = match inst.state {
        InstanceState::Ready => p.success,
        InstanceState::NeedDownload => p.warning,
        InstanceState::Error => p.danger,
    };
    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y + 9.0),
        egui::Align2::LEFT_CENTER,
        format!(
            "{} · {}",
            state_text(inst.state),
            util::format_bytes(inst.size)
        ),
        egui::FontId::proportional(11.0),
        if selected {
            p.primary.gamma_multiply(0.8)
        } else {
            p.text_faint
        },
    );

    // 收藏星标 + 状态小圆点
    if favorite {
        ui.painter().text(
            egui::pos2(rect.right() - 26.0, rect.center().y - 7.0),
            egui::Align2::CENTER_CENTER,
            "★",
            egui::FontId::proportional(12.0),
            p.warning,
        );
    }
    ui.painter().circle_filled(
        egui::pos2(rect.right() - 12.0, rect.center().y),
        3.5,
        state_color,
    );

    resp
}

fn detail(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let Some(inst) = app.current_instance().cloned() else {
        let height = ui.available_height();
        widgets::card(ui, p, |ui| {
            ui.set_min_height((height - 30.0).max(0.0));
            widgets::empty_state(ui, p, "左侧选择一个版本");
        });
        return;
    };

    // 标题卡
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(inst.display_name())
                        .size(19.0)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    widgets::chip(ui, p, inst.loader.name(), p.primary);
                    widgets::chip(
                        ui,
                        p,
                        state_text(inst.state),
                        match inst.state {
                            InstanceState::Ready => p.success,
                            InstanceState::NeedDownload => p.warning,
                            InstanceState::Error => p.danger,
                        },
                    );
                    widgets::chip(ui, p, &format!("Java {}", inst.java_major), p.text_dim);
                });
            });

            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if widgets::primary_button(ui, p, "启动").clicked() {
                    app.selected = app
                        .instances
                        .iter()
                        .position(|i| i.id == inst.id)
                        .unwrap_or(app.selected);
                    app.launch_game();
                }
            });
        });

        // 版本描述（若有）
        let desc = app
            .settings
            .get("VersionDescription")
            .as_object()
            .and_then(|m| m.get(&inst.id))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !desc.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(desc).size(12.0).color(p.text_dim));
        }

        if !inst.info.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(&inst.info).size(12.0).color(p.warning));
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "补全文件").clicked() {
                app.selected = app
                    .instances
                    .iter()
                    .position(|i| i.id == inst.id)
                    .unwrap_or(app.selected);
                app.repair_instance();
            }
            if widgets::ghost_button(ui, p, "重装").clicked() {
                app.reinstall_instance(&inst.id);
            }
            if widgets::ghost_button(ui, p, "换加载器").clicked() {
                app.change_loader(&inst.id);
            }
            if widgets::ghost_button(ui, p, "打开目录").clicked() {
                let _ = util::open_folder(&inst.dir);
            }
            // 收藏 / 隐藏（PCL 收藏夹与 F11）
            let is_fav = app.version_favorites.contains(&inst.id);
            if widgets::ghost_button(ui, p, if is_fav { "取消收藏" } else { "收藏" }).clicked()
            {
                if is_fav {
                    app.version_favorites.retain(|x| x != &inst.id);
                } else {
                    app.version_favorites.push(inst.id.clone());
                }
                app.settings
                    .set("VersionFavorites", app.version_favorites.clone());
                let _ = app.settings.save();
            }
            let is_hidden = app.version_hidden.contains(&inst.id);
            if widgets::ghost_button(ui, p, if is_hidden { "显示" } else { "隐藏" }).clicked() {
                if is_hidden {
                    app.version_hidden.retain(|x| x != &inst.id);
                } else {
                    app.version_hidden.push(inst.id.clone());
                }
                app.settings
                    .set("VersionHidden", app.version_hidden.clone());
                let _ = app.settings.save();
            }
            if widgets::ghost_button(ui, p, "复制").clicked() {
                app.instance_action = Some(crate::app::InstanceAction::Duplicate(inst.id.clone()));
                app.instance_action_text = format!("{}-副本", inst.id);
            }
            if widgets::ghost_button(ui, p, "重命名").clicked() {
                app.instance_action = Some(crate::app::InstanceAction::Rename(inst.id.clone()));
                app.instance_action_text = inst.id.clone();
            }
            if widgets::ghost_button(ui, p, "导出").clicked() {
                app.open_export_config();
            }
            if widgets::ghost_button(ui, p, "快速导出").clicked() {
                app.export_instance();
            }
            if widgets::ghost_button(ui, p, "启动脚本").clicked() {
                app.export_launch_script(&inst);
            }
            if widgets::danger_button(ui, p, "删除").clicked() {
                app.confirm_delete_instance(inst.id.clone());
            }
        });
    });

    // 重命名 / 复制 的输入框
    if let Some(action) = app.instance_action.clone() {
        ui.add_space(8.0);
        widgets::card(ui, p, |ui| {
            let label = match action {
                crate::app::InstanceAction::Rename(_) => "重命名为",
                crate::app::InstanceAction::Duplicate(_) => "复制为新版本，名字为",
            };
            ui.label(RichText::new(label).size(12.5).color(p.text_dim));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let resp =
                    widgets::text_input(ui, p, &mut app.instance_action_text, "新名字", 320.0);
                let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if widgets::primary_button(ui, p, "确定").clicked() || submit {
                    app.run_instance_action();
                }
                if widgets::ghost_button(ui, p, "取消").clicked() {
                    app.instance_action = None;
                    app.instance_action_text.clear();
                }
            });
        });
    }

    ui.add_space(12.0);

    // 标签切换（D3：PCL 版本设置 6 子页里的 5 个）
    ui.horizontal_wrapped(|ui| {
        for (tab, label) in [
            (InstanceTab::Overview, "概览"),
            (InstanceTab::Mods, "模组"),
            (InstanceTab::Settings, "设置"),
            (InstanceTab::Modify, "修改"),
            (InstanceTab::Export, "导出"),
        ] {
            let selected = app.instance_tab == tab;
            let color = if selected { p.primary } else { p.text_dim };
            let resp = ui.add(
                egui::Button::new(RichText::new(label).size(13.5).color(color))
                    .fill(if selected {
                        p.primary_bg
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .corner_radius(crate::theme::RADIUS_BUTTON)
                    .min_size(Vec2::new(64.0, 28.0)),
            );
            if resp.clicked() && !selected {
                app.instance_tab = tab;
                if tab == InstanceTab::Mods {
                    app.refresh_mods();
                }
            }
        }
    });

    ui.add_space(8.0);

    match app.instance_tab {
        InstanceTab::Overview => overview(app, ui, p, &inst),
        InstanceTab::Mods => mods_tab(app, ui, p, &inst),
        InstanceTab::Settings => settings_tab(app, ui, p, &inst),
        InstanceTab::Modify => modify_tab(app, ui, p, &inst),
        InstanceTab::Export => export_tab(app, ui, p, &inst),
    }
}

/// D3：版本设置子页（把原来概览里的独立设置搬过来，并补常用项）。
fn settings_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_core::instance::Instance) {
    widgets::card_titled(ui, p, "启动选项", |ui| {
        let mut settings = inst.load_settings();
        widgets::kv_row(ui, p, "版本 ID", &inst.id);
        widgets::kv_row(ui, p, "游戏版本", &inst.mc_version);
        widgets::kv_row(ui, p, "加载器", inst.loader.name());
        widgets::kv_row(ui, p, "所需 Java", &format!("Java {}", inst.java_major));
        ui.add_space(8.0);
        let mut ram = settings.get_i64("VersionRam", 0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("内存（MB，0=跟随全局）")
                    .size(12.5)
                    .color(p.text_dim),
            );
            ui.add(egui::Slider::new(&mut ram, 0..=32768).clamping(egui::SliderClamping::Always));
        });
        let mut server = settings.get_string("VersionServerEnter");
        widgets::text_input(ui, p, &mut server, "启动后自动进入服务器", 320.0);
        let mut title = settings.get_string("VersionArgumentTitle");
        // 版本描述存在全局设置里（id → 文本），PCL 的 VersionDescription
        let mut descriptions: std::collections::HashMap<String, String> = app
            .settings
            .get("VersionDescription")
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let mut desc = descriptions.get(&inst.id).cloned().unwrap_or_default();
        widgets::text_input(ui, p, &mut title, "窗口标题（支持 {version} 标记）", 320.0);
        let mut login = settings.get_i64("VersionServerLogin", 0).clamp(0, 4);
        ui.horizontal(|ui| {
            ui.label(RichText::new("登录方式").size(12.5).color(p.text_dim));
            egui::ComboBox::from_id_salt("settings-login")
                .selected_text(
                    RichText::new(match login {
                        1 => "仅正版",
                        2 => "仅离线",
                        3 => "统一通行证",
                        4 => "第三方认证",
                        _ => "正版或离线",
                    })
                    .size(12.5),
                )
                .show_ui(ui, |ui| {
                    for (v, label) in [
                        (0i64, "正版或离线"),
                        (1, "仅正版"),
                        (2, "仅离线"),
                        (3, "统一通行证"),
                        (4, "第三方认证"),
                    ] {
                        ui.selectable_value(&mut login, v, label);
                    }
                });
        });
        ui.add_space(10.0);
        let mut demo = settings.get_bool("VersionLaunchDemo", false);
        if widgets::toggle(ui, p, &mut demo, "以试玩模式启动（--demo）").changed() {
            settings.set("VersionLaunchDemo", demo);
        }
        ui.add_space(6.0);
        ui.label(RichText::new("版本描述").size(12.5).color(p.text_dim));
        widgets::text_input(ui, p, &mut desc, "给这个版本写一句备注", 400.0);
        if widgets::primary_button(ui, p, "保存设置").clicked() {
            if desc.trim().is_empty() {
                descriptions.remove(&inst.id);
            } else {
                descriptions.insert(inst.id.clone(), desc.clone());
            }
            app.settings.set(
                "VersionDescription",
                serde_json::to_value(&descriptions).unwrap_or_default(),
            );
            let _ = app.settings.save();
            settings.set("VersionRam", ram);
            settings.set("VersionServerEnter", server);
            settings.set("VersionArgumentTitle", title);
            settings.set("VersionServerLogin", login);
            match inst.save_settings(&settings) {
                Ok(()) => app.hint_success("已保存版本设置"),
                Err(e) => app.hint_error(format!("保存失败：{e}")),
            }
        }
        ui.label(
            RichText::new("更完整的 Java 区间 / GC / JVM 参数 / 版本隔离在「概览」页")
                .size(11.0)
                .color(p.text_faint),
        );
    });
}

/// D3：版本修改子页（补全 / 重装 / 换加载器）。
fn modify_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_core::instance::Instance) {
    widgets::card_titled(ui, p, "版本修改", |ui| {
        ui.label(
            RichText::new("这里的操作会改动本地文件，请先确认版本不再需要旧数据")
                .size(12.0)
                .color(p.warning),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, p, "补全文件").clicked() {
                app.repair_instance();
            }
            if widgets::ghost_button(ui, p, "重装客户端 jar").clicked() {
                app.reinstall_instance(&inst.id);
            }
            if widgets::ghost_button(ui, p, "更换加载器").clicked() {
                app.change_loader(&inst.id);
            }
        });
        ui.add_space(10.0);
        widgets::kv_row(
            ui,
            p,
            "主类",
            inst.json
                .as_ref()
                .and_then(|j| j.main_class.as_deref())
                .unwrap_or("—"),
        );
        widgets::kv_row(
            ui,
            p,
            "依赖库",
            &format!(
                "{} 个",
                inst.json.as_ref().map(|j| j.libraries.len()).unwrap_or(0)
            ),
        );
        widgets::kv_row(ui, p, "目录", &inst.dir.to_string_lossy());
    });
}

/// D3：导出子页。
fn export_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_core::instance::Instance) {
    widgets::card_titled(ui, p, "导出整合包", |ui| {
        ui.label(
            RichText::new("按勾选规则打包，或直接导出完整版本目录")
                .size(12.0)
                .color(p.text_dim),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, p, "配置并导出").clicked() {
                app.open_export_config();
            }
            if widgets::ghost_button(ui, p, "快速导出（全部）").clicked() {
                app.export_instance();
            }
            if widgets::ghost_button(ui, p, "导出启动脚本").clicked() {
                app.export_launch_script(inst);
            }
        });
        ui.add_space(8.0);
        widgets::kv_row(ui, p, "占用", &bcl_core::util::format_bytes(inst.size));
        ui.label(
            RichText::new("导出配置保存在版本目录的 bcl-export.json")
                .size(11.0)
                .color(p.text_faint),
        );
    });
}

/// 选中的下标不在可见集合里时，返回应该改选的下标（第一个可见项）。
///
/// 用在「收藏」筛选或隐藏版本之后：否则右侧详情会显示一个列表里看不到的版本。
pub fn clamp_visible_selection(order: &[usize], selected: usize) -> Option<usize> {
    if order.contains(&selected) {
        return None;
    }
    order.first().copied()
}

fn overview(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_core::instance::Instance) {
    widgets::card_titled(ui, p, "版本信息", |ui| {
        widgets::kv_row(ui, p, "ID", &inst.id);
        widgets::kv_row(ui, p, "游戏版本", &inst.mc_version);
        widgets::kv_row(ui, p, "加载器", inst.loader.name());
        widgets::kv_row(ui, p, "目录", &inst.dir.to_string_lossy());
        widgets::kv_row(ui, p, "占用空间", &util::format_bytes(inst.size));
        widgets::kv_row(ui, p, "所需 Java", &format!("Java {}", inst.java_major));

        if let Some(json) = &inst.json {
            if let Some(main) = &json.main_class {
                widgets::kv_row(ui, p, "主类", main);
            }
            widgets::kv_row(ui, p, "依赖库", &format!("{} 个", json.libraries.len()));
        }
    });

    ui.add_space(12.0);

    // 独立设置
    widgets::card_titled(ui, p, "版本独立设置", |ui| {
        let mut settings = inst.load_settings();
        let mut ram = settings.get_i64("VersionRam", app.launch_ram as i64) as u32;
        let mut java = settings.get_string("LaunchArgumentJavaSelect");
        let mut jvm = settings.get_string("VersionAdvanceJvm");
        let mut game = settings.get_string("VersionAdvanceGame");
        let mut before = settings.get_string("VersionAdvanceRun");
        let mut before_wait = settings.get_bool("VersionAdvanceRunWait", true);
        let mut gc = settings.get_i64("VersionAdvanceGC", 0);
        let mut java_range = settings.get_string("VersionArgumentJavaRange");
        let mut server_enter = settings.get_string("VersionServerEnter");
        let mut title = settings.get_string("VersionArgumentTitle");
        let mut indie = if settings.has("VersionArgumentIndieV2") {
            settings.get_i64("VersionArgumentIndieV2", 1)
        } else {
            -1
        };
        let mut java_mode = settings.get_i64("VersionArgumentJavaV2", 0).clamp(0, 3);
        let mut login_mode = settings.get_i64("VersionServerLogin", 0).clamp(0, 4);

        ui.horizontal(|ui| {
            ui.label(RichText::new("内存").size(13.0).color(p.text_dim));
            ui.add(egui::Slider::new(&mut ram, 512..=32768).suffix(" MB"));
        });

        ui.horizontal(|ui| {
            ui.label(RichText::new("Java").size(13.0).color(p.text_dim));
            let current = if java.is_empty() {
                "（跟随全局）".to_string()
            } else {
                java.clone()
            };
            egui::ComboBox::from_id_salt("inst-java")
                .selected_text(RichText::new(current).size(12.5))
                .width(320.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(java.is_empty(), "（跟随全局）")
                        .clicked()
                    {
                        java.clear();
                    }
                    for j in &app.java_list {
                        let label = format!("{} — {}", j.display(), j.path.display());
                        if ui
                            .selectable_label(java == j.path.to_string_lossy(), label)
                            .clicked()
                        {
                            java = j.path.to_string_lossy().to_string();
                        }
                    }
                });
        });

        ui.add_space(10.0);
        ui.label(RichText::new("GC 调优").size(12.5).color(p.text_dim));
        ui.horizontal(|ui| {
            for (value, label) in [(0i64, "跟随全局"), (1, "关闭"), (2, "开启")] {
                if ui
                    .add(egui::RadioButton::new(
                        gc == value,
                        RichText::new(label).size(12.0).color(p.text),
                    ))
                    .clicked()
                {
                    gc = value;
                }
            }
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new("额外 JVM 参数（追加在全局参数之后）")
                .size(12.5)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut jvm, "-XX:+UseZGC …", 460.0);
        ui.add_space(6.0);
        ui.label(
            RichText::new("额外游戏参数（追加在全局参数之后）")
                .size(12.5)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut game, "--demo …", 460.0);
        ui.add_space(6.0);
        ui.label(
            RichText::new("启动前命令（在全局命令之后执行）")
                .size(12.5)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut before, "留空则不执行", 460.0);
        if widgets::toggle(ui, p, &mut before_wait, "等待本版本的启动前命令执行完毕").changed()
        {
            // 立即写回，避免用户忘了点「保存版本设置」
            settings.set("VersionAdvanceRunWait", before_wait);
            let _ = inst.save_settings(&settings);
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("Java 版本范围（留空 = 按游戏版本自动判断）")
                .size(12.5)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut java_range, "[21.0, ) 或 [17.0.1, 25.0)", 320.0);
        if !java_range.trim().is_empty() {
            match bcl_core::javarange::VersionRange::parse(&java_range) {
                Ok(r) => ui.label(
                    RichText::new(format!("✓ {}", r.describe()))
                        .size(11.0)
                        .color(p.success),
                ),
                Err(e) => ui.label(RichText::new(format!("✗ {e}")).size(11.0).color(p.danger)),
            };
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("启动后自动进入服务器（IP:端口，留空跟随启动页）")
                .size(12.5)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut server_enter, "mc.hypixel.net", 320.0);
        ui.add_space(6.0);
        ui.label(
            RichText::new("游戏窗口标题（留空跟随全局）")
                .size(12.5)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut title, "我的世界 {version}", 320.0);
        ui.add_space(6.0);
        ui.label(RichText::new("版本隔离").size(12.5).color(p.text_dim));
        ui.horizontal(|ui| {
            for (v, label) in [(-1i64, "跟随全局"), (1, "隔离"), (0, "共享")] {
                if ui
                    .radio_value(&mut indie, v, RichText::new(label).size(12.0))
                    .changed()
                {
                    // 值在保存时写入
                }
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Java 选择模式").size(12.5).color(p.text_dim));
        egui::ComboBox::from_id_salt("inst-java-mode")
            .selected_text(
                RichText::new(match java_mode {
                    1 => "按版本区间",
                    2 => "版本文件夹内 Java",
                    3 => "指定路径",
                    _ => "自动（跟随全局）",
                })
                .size(12.5),
            )
            .width(260.0)
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "自动（跟随全局）"),
                    (1, "按版本区间"),
                    (2, "版本文件夹内 Java"),
                    (3, "指定路径"),
                ] {
                    if ui
                        .selectable_label(java_mode == v, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        java_mode = v;
                    }
                }
            });
        ui.add_space(6.0);
        ui.label(RichText::new("登录方式限制").size(12.5).color(p.text_dim));
        egui::ComboBox::from_id_salt("inst-login-mode")
            .selected_text(
                RichText::new(match login_mode {
                    1 => "仅正版",
                    2 => "仅离线",
                    3 => "统一通行证",
                    4 => "第三方认证",
                    _ => "正版或离线",
                })
                .size(12.5),
            )
            .width(260.0)
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "正版或离线"),
                    (1, "仅正版"),
                    (2, "仅离线"),
                    (3, "统一通行证"),
                    (4, "第三方认证"),
                ] {
                    if ui
                        .selectable_label(login_mode == v, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        login_mode = v;
                    }
                }
            });
        ui.add_space(6.0);
        ui.label(
            RichText::new("留空 = 跟随全局设置；这些设置只对本版本生效，支持 {version} 等标记")
                .size(11.0)
                .color(p.text_faint),
        );

        ui.add_space(10.0);
        if widgets::primary_button(ui, p, "保存版本设置").clicked() {
            settings.set("VersionRam", ram as i64);
            settings.set("LaunchArgumentJavaSelect", java.clone());
            settings.set("VersionAdvanceJvm", jvm.clone());
            settings.set("VersionAdvanceGame", game.clone());
            settings.set("VersionAdvanceRun", before.clone());
            settings.set("VersionAdvanceRunWait", before_wait);
            settings.set("VersionAdvanceGC", gc);
            settings.set("VersionArgumentJavaRange", java_range.clone());
            settings.set("VersionServerEnter", server_enter.clone());
            settings.set("VersionArgumentTitle", title.clone());
            settings.set("VersionArgumentJavaV2", java_mode);
            settings.set("VersionServerLogin", login_mode);
            if indie >= 0 {
                settings.set("VersionArgumentIndieV2", indie != 0);
            } else {
                settings.remove("VersionArgumentIndieV2");
            }
            match inst.save_settings(&settings) {
                Ok(()) => {
                    app.launch_ram = ram;
                    app.hint_success("已保存版本设置");
                }
                Err(e) => app.hint_error(format!("保存失败：{e}")),
            }
        }
    });
}

fn mods_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_core::instance::Instance) {
    if !inst.modable() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "该版本不支持模组（原版 / OptiFine）");
        });
        return;
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} 个模组", app.mods.len()))
                .size(13.0)
                .color(p.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "打开目录").clicked() {
                let mode = app.settings.get_i64("LaunchArgumentIndieV2");
                let dir = inst.mods_dir_for(mode);
                std::fs::create_dir_all(&dir).ok();
                let _ = util::open_folder(&dir);
            }
            if widgets::ghost_button(ui, p, "刷新").clicked() {
                app.refresh_mods();
            }
            if widgets::ghost_button(ui, p, "检查更新").clicked() {
                app.check_mod_updates();
            }
            if app.mod_updating {
                ui.spinner();
            }
        });
    });
    ui.add_space(8.0);

    // ---- 可更新的 Mod ----
    if !app.mod_updates.is_empty() {
        widgets::card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} 个 Mod 有更新", app.mod_updates.len()))
                        .size(13.5)
                        .strong()
                        .color(p.warning),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::primary_button(ui, p, "全部更新").clicked() {
                        app.update_all_mods();
                    }
                });
            });
            ui.add_space(6.0);
            for u in app.mod_updates.iter().take(8) {
                ui.label(
                    RichText::new(format!(
                        "· {} · {}（{}）",
                        util::truncate(&u.old_file, 40),
                        u.new_version,
                        u.new_file
                    ))
                    .size(11.5)
                    .color(p.text_dim),
                );
            }
            if app.mod_updates.len() > 8 {
                ui.label(
                    RichText::new(format!("… 还有 {} 个", app.mod_updates.len() - 8))
                        .size(11.5)
                        .color(p.text_faint),
                );
            }
        });
        ui.add_space(10.0);
    }

    // ---- Modrinth 搜索 ----
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            let resp = widgets::text_input(ui, p, &mut app.mod_search, "在 Modrinth 搜索…", 300.0);
            let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if widgets::primary_button(ui, p, "搜索").clicked() || submit {
                app.search_mods();
            }
            if app.mod_searching {
                ui.spinner();
            }
            if !app.mod_results.is_empty()
                && ui
                    .add(
                        egui::Button::new(RichText::new("清空结果").size(11.5).color(p.text_dim))
                            .fill(egui::Color32::TRANSPARENT)
                            .corner_radius(crate::theme::RADIUS_SMALL),
                    )
                    .clicked()
            {
                app.mod_results.clear();
            }
        });

        if !app.mod_results.is_empty() {
            ui.add_space(8.0);
            widgets::separator(ui, p);
            ui.add_space(6.0);

            let mut to_install: Option<(String, String)> = None;
            for hit in &app.mod_results {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(util::truncate(&hit.title, 34))
                                .size(13.0)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} · {} 次下载",
                                util::truncate(&hit.description, 56),
                                hit.downloads
                            ))
                            .size(11.0)
                            .color(p.text_faint),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("安装").size(11.5).color(egui::Color32::WHITE),
                                )
                                .fill(p.primary)
                                .corner_radius(crate::theme::RADIUS_SMALL)
                                .min_size(Vec2::new(52.0, 24.0)),
                            )
                            .clicked()
                        {
                            to_install = Some((hit.project_id.clone(), hit.title.clone()));
                        }
                    });
                });
                ui.add_space(2.0);
            }
            if let Some((id, title)) = to_install {
                app.hint(format!("开始安装 {title}"));
                app.install_mod(id);
            }
        }
    });

    ui.add_space(10.0);

    if app.mods.is_empty() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "mods 目录里还没有模组");
        });
    }

    // ---- 本地 Mod 搜索与批量操作（PCL Mod 管理页）----
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            widgets::text_input(ui, p, &mut app.mod_local_search, "模糊搜索本地模组…", 260.0);
            if widgets::ghost_button(ui, p, "全选").clicked() {
                app.mod_selected = app.mods.iter().map(|m| m.path.clone()).collect();
            }
            if widgets::ghost_button(ui, p, "取消选择").clicked() {
                app.mod_selected.clear();
            }
            if !app.mod_selected.is_empty() {
                ui.label(
                    RichText::new(format!("已选 {}", app.mod_selected.len()))
                        .size(11.5)
                        .color(p.primary),
                );
            }
        });
        if !app.mod_selected.is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let picked: Vec<bcl_core::mods::ModInfo> = app
                    .mods
                    .iter()
                    .filter(|m| app.mod_selected.contains(&m.path))
                    .cloned()
                    .collect();
                let refs: Vec<&bcl_core::mods::ModInfo> = picked.iter().collect();
                if widgets::ghost_button(ui, p, "批量启用").clicked() {
                    let ok = bcl_core::mods::batch_set_enabled(&refs, true)
                        .iter()
                        .filter(|r| r.is_ok())
                        .count();
                    app.hint_success(format!("已启用 {ok} 个模组"));
                    app.mod_selected.clear();
                    app.refresh_mods();
                }
                if widgets::ghost_button(ui, p, "批量禁用").clicked() {
                    let ok = bcl_core::mods::batch_set_enabled(&refs, false)
                        .iter()
                        .filter(|r| r.is_ok())
                        .count();
                    app.hint_success(format!("已禁用 {ok} 个模组"));
                    app.mod_selected.clear();
                    app.refresh_mods();
                }
                if widgets::danger_button(ui, p, "批量删除").clicked() {
                    let ok = bcl_core::mods::batch_delete(&refs)
                        .iter()
                        .filter(|r| r.is_ok())
                        .count();
                    app.hint(format!("已删除 {ok} 个模组"));
                    app.mod_selected.clear();
                    app.refresh_mods();
                }
            });
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new("也可把 .jar / .zip / .litemod 文件拖进窗口安装")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(10.0);

    // 加权模糊筛选（PCL 阈值 0.35）
    let visible: Vec<bcl_core::mods::ModInfo> =
        bcl_core::mods::fuzzy_filter(&app.mods, &app.mod_local_search, 0.35)
            .into_iter()
            .cloned()
            .collect();
    if visible.is_empty() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "没有匹配的模组");
        });
        return;
    }
    ui.label(
        RichText::new(format!(
            "显示 {} / {} 个模组",
            visible.len(),
            app.mods.len()
        ))
        .size(11.5)
        .color(p.text_faint),
    );
    ui.add_space(6.0);

    let mut toggled: Option<(usize, bool)> = None;
    let mut deleted: Option<usize> = None;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (idx, m) in visible.iter().enumerate() {
                egui::Frame::NONE
                    .fill(p.card)
                    .corner_radius(crate::theme::RADIUS_ITEM)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let mut selected = app.mod_selected.contains(&m.path);
                            if ui.checkbox(&mut selected, "").changed() {
                                if selected {
                                    app.mod_selected.insert(m.path.clone());
                                } else {
                                    app.mod_selected.remove(&m.path);
                                }
                            }
                            ui.vertical(|ui| {
                                // C6：PCL ToolModLocalNameStyle（译名优先 / 文件名优先）
                                let style = app.settings.get_i64("ToolModLocalNameStyle");
                                let (title, detail) =
                                    bcl_core::resources::mod_display(&m.name, &m.file_name, style);
                                ui.label(
                                    RichText::new(util::truncate(&title, 40))
                                        .size(13.5)
                                        .color(if m.enabled { p.text } else { p.text_faint }),
                                );
                                let sub = if m.version.is_empty() {
                                    format!("{} · {}", m.source, util::format_bytes(m.size))
                                } else {
                                    format!(
                                        "{} · {} · {}",
                                        m.version,
                                        m.source,
                                        util::format_bytes(m.size)
                                    )
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        util::truncate(&detail, 30),
                                        sub
                                    ))
                                    .size(11.0)
                                    .color(p.text_faint),
                                );
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("删除").size(11.5).color(p.danger),
                                        )
                                        .fill(egui::Color32::TRANSPARENT)
                                        .corner_radius(crate::theme::RADIUS_SMALL),
                                    )
                                    .clicked()
                                {
                                    deleted = Some(idx);
                                }
                                let label = if m.enabled { "禁用" } else { "启用" };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(label).size(11.5).color(p.primary),
                                        )
                                        .fill(p.primary_bg)
                                        .corner_radius(crate::theme::RADIUS_SMALL),
                                    )
                                    .clicked()
                                {
                                    toggled = Some((idx, !m.enabled));
                                }
                                widgets::chip(
                                    ui,
                                    p,
                                    if m.enabled { "已启用" } else { "已禁用" },
                                    if m.enabled { p.success } else { p.text_faint },
                                );
                            });
                        });
                    });
                ui.add_space(6.0);
            }
        });

    if let Some((idx, enabled)) = toggled {
        if let Some(m) = visible.get(idx).cloned() {
            match bcl_core::mods::set_enabled(&m, enabled) {
                Ok(_) => {
                    app.hint(format!(
                        "{} 已{}",
                        m.name,
                        if enabled { "启用" } else { "禁用" }
                    ));
                    app.refresh_mods();
                }
                Err(e) => app.hint_error(format!("操作失败：{e}")),
            }
        }
    }

    if let Some(idx) = deleted {
        if let Some(m) = visible.get(idx).cloned() {
            match bcl_core::mods::delete(&m) {
                Ok(()) => {
                    app.hint(format!("已删除 {}", m.name));
                    app.refresh_mods();
                }
                Err(e) => app.hint_error(format!("删除失败：{e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_picks_first_visible_when_selected_hidden() {
        // 选中项在可见集合里 → 不改
        assert_eq!(clamp_visible_selection(&[2, 0, 5], 0), None);
        // 选中项被筛掉 → 跳到第一个可见项
        assert_eq!(clamp_visible_selection(&[2, 0, 5], 3), Some(2));
        // 列表为空 → 不改（调用方保持原下标）
        assert_eq!(clamp_visible_selection(&[], 1), None);
    }
}
