//! 版本页 —— 对应 PCL 的 `PageInstanceLeft` / `PageInstanceOverall` / `PageInstanceMod`。

use crate::app::{App, DownloadSection, InstanceTab};
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::instance::InstanceState;
use bcl_kernel::resources::ResourceKind;
use bcl_kernel::util;
use egui::{Align, Layout, RichText, Vec2};

/// 输入框宽度：跟随内容区收缩，避免小窗下超出卡片右边缘。
fn input_w(ui: &egui::Ui, cap: f32) -> f32 {
    ui.available_width().min(cap).max(120.0)
}

pub fn state_text(state: InstanceState) -> &'static str {
    match state {
        InstanceState::Ready => "可启动",
        InstanceState::NeedDownload => "需补全",
        InstanceState::Error => "损坏",
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("版本管理")
                .size(theme::FONT_TITLE)
                .strong()
                .color(p.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "刷新").clicked() {
                app.refresh_instances();
            }
            if widgets::ghost_button(ui, p, "打开目录").clicked() {
                let _ = util::open_folder(&bcl_kernel::paths::PATHS.versions());
            }
            if widgets::ghost_button(ui, p, "导入整合包").clicked() {
                app.modpack_open = !app.modpack_open;
            }
        });
    });
    ui.add_space(theme::SPACE_4);
    ui.label(
        RichText::new(format!(
            "共 {} 个版本 · {}",
            app.instances.len(),
            bcl_kernel::paths::PATHS.versions().display()
        ))
        .size(theme::FONT_BODY)
        .color(p.text_dim),
    );
    // 整合包导入面板
    if app.modpack_open {
        widgets::v_gap(ui);
        widgets::card(ui, p, |ui| {
            ui.label(
                RichText::new("把 .zip 整合包拖进窗口即可导入，也可以直接填路径")
                    .size(theme::FONT_BODY)
                    .color(p.text_dim),
            );
            ui.add_space(theme::SPACE_8);
            ui.horizontal(|ui| {
                let resp = widgets::text_input(
                    ui,
                    p,
                    &mut app.modpack_path,
                    "/home/user/Downloads/整合包.zip",
                    (ui.available_width() - 90.0).clamp(160.0, 460.0),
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
            ui.add_space(theme::SPACE_4);
            ui.label(
                RichText::new("支持 CurseForge / Modrinth / MultiMC / 通用压缩包")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        });
    }

    widgets::v_gap(ui);

    let total_h = ui.available_height();
    // 小窗下把宽度让给右侧详情：列表固定 260 会把详情挤到需要横向滚动，
    // 按钮也会贴着卡片右边缘被裁掉。
    let left_w = (ui.available_width() * 0.32).clamp(190.0, 260.0);

    ui.horizontal_top(|ui| {
        // 两栏之间用显式间距，去掉默认 item_spacing
        ui.spacing_mut().item_spacing.x = 0.0;
        // ---- 左：版本列表 ----
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                // 父布局列间距为 0，子栏要恢复默认间距
                ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
                widgets::pane(ui, p, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("instance-list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if app.instances.is_empty() {
                                widgets::empty_state_icon(
                                    ui,
                                    p,
                                    theme::Icon::Layers,
                                    "还没有安装任何版本",
                                );
                            }
                            let mut picked = None;
                            let hidden = app.version_hidden.clone();
                            let show_hidden = app.temp_show_hidden_versions;
                            let favorites = app.version_favorites.clone();
                            // 收藏的排前面（PCL 收藏夹）
                            let mut order: Vec<usize> = (0..app.instances.len())
                                .filter(|&i| show_hidden || !hidden.contains(&app.instances[i].id))
                                .collect();
                            order.sort_by_key(|&i| {
                                (
                                    if favorites.contains(&app.instances[i].id) {
                                        0
                                    } else {
                                        1
                                    },
                                    i,
                                )
                            });
                            for idx in order {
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
                            }
                        });
                });
            },
        );

        ui.add_space(crate::theme::PAGE_GAP);

        // ---- 右：详情 ----
        // 和左侧一样是一块大圆角布局，滚动条在卡片内部而不是页面边缘，
        // 这样版本页看起来是「两个布局各自翻页」，而不是整页在滚。
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), total_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
                widgets::pane(ui, p, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("instance-detail")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            detail(app, ui, p);
                        });
                });
            },
        );
    });
}

fn instance_row(
    ui: &mut egui::Ui,
    p: Palette,
    inst: &bcl_kernel::instance::Instance,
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
        widgets::squircle(ui.painter(), rect, crate::theme::SQUIRCLE_ITEM, bg);
    }

    let text_color = if selected { p.primary } else { p.text };
    // 自绘文本按实际像素宽度截断，避免长中文名顶出卡片
    let name = widgets::truncated_galley(
        ui,
        &inst.display_name(),
        egui::FontId::proportional(theme::FONT_BODY),
        text_color,
        rect.width() - 54.0,
    );
    ui.painter().galley(
        egui::pos2(
            rect.left() + 10.0,
            rect.center().y - 7.0 - name.size().y / 2.0,
        ),
        name,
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
        egui::FontId::proportional(theme::FONT_CAPTION),
        if selected {
            p.primary.gamma_multiply(0.8)
        } else {
            p.text_faint
        },
    );

    // 收藏星标 + 状态小圆点
    if favorite {
        // 用矢量星标代替 "★"：Windows 上该字符经常缺字形变成方块
        theme::draw_icon(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.right() - 26.0, rect.center().y - 6.0),
                Vec2::splat(13.0),
            ),
            theme::Icon::Star,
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
        widgets::card_flat(ui, p, |ui| {
            ui.set_min_height((height - 30.0).max(0.0));
            widgets::empty_state_icon(ui, p, theme::Icon::Layers, "左侧选择一个版本");
        });
        return;
    };

    // 标题卡
    widgets::card_flat(ui, p, |ui| {
        ui.horizontal(|ui| {
            // 给右侧「启动」按钮预留宽度；标题强制单行省略，避免换行后压到按钮
            let info_w = (ui.available_width() - 76.0).max(120.0);
            ui.vertical(|ui| {
                ui.set_max_width(info_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(inst.display_name())
                            .size(theme::FONT_SECTION)
                            .strong()
                            .color(p.text),
                    )
                    .truncate(),
                );
                ui.add_space(theme::SPACE_4);
                ui.horizontal_wrapped(|ui| {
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

        if !inst.info.is_empty() {
            ui.add_space(theme::SPACE_8);
            ui.label(
                RichText::new(&inst.info)
                    .size(theme::FONT_BODY)
                    .color(p.warning),
            );
        }

        ui.add_space(theme::SPACE_12);
        // 按钮较多：窄窗口下换行，避免最后一个按钮被卡片裁掉。
        // 按钮之间保留统一的控件间隔，之前父布局把 item_spacing 设成 0，全部贴在一起。
        ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
        ui.horizontal_wrapped(|ui| {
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
        ui.add_space(theme::SPACE_8);
        widgets::card_flat(ui, p, |ui| {
            let label = match action {
                crate::app::InstanceAction::Rename(_) => "重命名为",
                crate::app::InstanceAction::Duplicate(_) => "复制为新版本，名字为",
            };
            ui.label(
                RichText::new(label)
                    .size(theme::FONT_BODY)
                    .color(p.text_dim),
            );
            ui.add_space(theme::SPACE_4);
            ui.horizontal(|ui| {
                let resp = widgets::text_input(
                    ui,
                    p,
                    &mut app.instance_action_text,
                    "新名字",
                    (ui.available_width() - 150.0).clamp(140.0, 320.0),
                );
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

    widgets::v_gap(ui);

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
            let resp = widgets::seg_button(ui, p, label, selected);
            if resp.clicked() && !selected {
                app.instance_tab = tab;
                if tab == InstanceTab::Mods {
                    app.refresh_mods();
                }
            }
        }
    });

    widgets::v_gap(ui);

    match app.instance_tab {
        InstanceTab::Overview => overview(app, ui, p, &inst),
        InstanceTab::Mods => mods_tab(app, ui, p, &inst),
        InstanceTab::Settings => settings_tab(app, ui, p, &inst),
        InstanceTab::Modify => modify_tab(app, ui, p, &inst),
        InstanceTab::Export => export_tab(app, ui, p, &inst),
    }
}

/// D3：版本设置子页（把原来概览里的独立设置搬过来，并补常用项）。
fn settings_tab(
    app: &mut App,
    ui: &mut egui::Ui,
    p: Palette,
    inst: &bcl_kernel::instance::Instance,
) {
    widgets::card_titled_flat(ui, p, "启动选项", |ui| {
        let mut settings = inst.load_settings();
        widgets::kv_row(ui, p, "版本 ID", &inst.id);
        widgets::kv_row(ui, p, "游戏版本", &inst.mc_version);
        widgets::kv_row(ui, p, "加载器", inst.loader.name());
        widgets::kv_row(ui, p, "所需 Java", &format!("Java {}", inst.java_major));
        ui.add_space(theme::SPACE_8);
        let mut ram = settings.get_i64("VersionRam", 0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("内存（MB，0=跟随全局）")
                    .size(theme::FONT_BODY)
                    .color(p.text_dim),
            );
            ui.add(egui::Slider::new(&mut ram, 0..=32768).clamping(egui::SliderClamping::Always));
        });
        let mut server = settings.get_string("VersionServerEnter");
        widgets::text_input(
            ui,
            p,
            &mut server,
            "启动后自动进入服务器",
            input_w(ui, 320.0),
        );
        let mut title = settings.get_string("VersionArgumentTitle");
        widgets::text_input(
            ui,
            p,
            &mut title,
            "窗口标题（支持 {version} 标记）",
            input_w(ui, 320.0),
        );
        let mut login = settings.get_i64("VersionServerLogin", 0).clamp(0, 4);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("登录方式")
                    .size(theme::FONT_BODY)
                    .color(p.text_dim),
            );
            widgets::combo(p, "settings-login")
                .selected_text(
                    RichText::new(match login {
                        1 => "仅正版",
                        2 => "仅离线",
                        3 => "统一通行证",
                        4 => "第三方认证",
                        _ => "正版或离线",
                    })
                    .size(theme::FONT_BODY),
                )
                .show_ui(ui, |ui| {
                    for (v, label) in [
                        (0i64, "正版或离线"),
                        (1, "仅正版"),
                        (2, "仅离线"),
                        (3, "统一通行证"),
                        (4, "第三方认证"),
                    ] {
                        if widgets::combo_item(ui, p, login == v, label).clicked() {
                            login = v;
                        }
                    }
                });
        });
        ui.add_space(theme::SPACE_8);
        if widgets::primary_button(ui, p, "保存设置").clicked() {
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
                .size(theme::FONT_CAPTION)
                .color(p.text_faint),
        );
    });
}

/// D3：版本修改子页（补全 / 重装 / 换加载器）。
fn modify_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_kernel::instance::Instance) {
    widgets::card_titled_flat(ui, p, "版本修改", |ui| {
        ui.label(
            RichText::new("这里的操作会改动本地文件，请先确认版本不再需要旧数据")
                .size(theme::FONT_BODY)
                .color(p.warning),
        );
        ui.add_space(theme::SPACE_8);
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
        ui.add_space(theme::SPACE_8);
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
fn export_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_kernel::instance::Instance) {
    widgets::card_titled_flat(ui, p, "导出整合包", |ui| {
        ui.label(
            RichText::new("按勾选规则打包，或直接导出完整版本目录")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        ui.add_space(theme::SPACE_8);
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
        ui.add_space(theme::SPACE_8);
        widgets::kv_row(ui, p, "占用", &bcl_kernel::util::format_bytes(inst.size));
        ui.label(
            RichText::new("导出配置保存在版本目录的 bcl-export.json")
                .size(theme::FONT_CAPTION)
                .color(p.text_faint),
        );
    });
}

fn overview(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_kernel::instance::Instance) {
    widgets::card_titled_flat(ui, p, "版本信息", |ui| {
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

    widgets::v_gap(ui);

    // 独立设置
    widgets::card_titled_flat(ui, p, "版本独立设置", |ui| {
        let mut settings = inst.load_settings();
        let mut ram = settings.get_i64("VersionRam", app.launch_ram as i64) as u32;
        let mut java = settings.get_string("LaunchArgumentJavaSelect");
        let mut jvm = settings.get_string("VersionAdvanceJvm");
        let mut game = settings.get_string("VersionAdvanceGame");
        let mut before = settings.get_string("VersionAdvanceRun");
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
            ui.label(
                RichText::new("内存")
                    .size(theme::FONT_BODY)
                    .color(p.text_dim),
            );
            ui.add(egui::Slider::new(&mut ram, 512..=32768).suffix(" MB"));
        });

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Java")
                    .size(theme::FONT_BODY)
                    .color(p.text_dim),
            );
            let current = if java.is_empty() {
                "（跟随全局）".to_string()
            } else {
                java.clone()
            };
            widgets::combo(p, "inst-java")
                .selected_text(RichText::new(current).size(theme::FONT_BODY))
                .width(input_w(ui, 320.0))
                .show_ui(ui, |ui| {
                    if widgets::combo_item(ui, p, java.is_empty(), "（跟随全局）").clicked() {
                        java.clear();
                    }
                    for j in &app.java_list {
                        let label = format!("{} — {}", j.display(), j.path.display());
                        if widgets::combo_item(ui, p, java == j.path.to_string_lossy(), label)
                            .clicked()
                        {
                            java = j.path.to_string_lossy().to_string();
                        }
                    }
                });
        });

        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("GC 调优")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        ui.horizontal(|ui| {
            for (value, label) in [(0i64, "跟随全局"), (1, "关闭"), (2, "开启")] {
                if ui
                    .add(egui::RadioButton::new(
                        gc == value,
                        RichText::new(label).size(theme::FONT_BODY).color(p.text),
                    ))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    gc = value;
                }
            }
        });

        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("额外 JVM 参数（追加在全局参数之后）")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut jvm, "-XX:+UseZGC …", input_w(ui, 460.0));
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("额外游戏参数（追加在全局参数之后）")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut game, "--demo …", input_w(ui, 460.0));
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("启动前命令（在全局命令之后执行）")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut before, "留空则不执行", input_w(ui, 460.0));
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("Java 版本范围（留空 = 按游戏版本自动判断）")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::text_input(
            ui,
            p,
            &mut java_range,
            "[21.0, ) 或 [17.0.1, 25.0)",
            input_w(ui, 320.0),
        );
        if !java_range.trim().is_empty() {
            match bcl_kernel::javarange::VersionRange::parse(&java_range) {
                Ok(r) => widgets::status_line(ui, p, true, &r.describe()),
                Err(e) => widgets::status_line(ui, p, false, &e.to_string()),
            };
        }
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("启动后自动进入服务器（IP:端口，留空跟随启动页）")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::text_input(
            ui,
            p,
            &mut server_enter,
            "mc.hypixel.net",
            input_w(ui, 320.0),
        );
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("游戏窗口标题（留空跟随全局）")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::text_input(ui, p, &mut title, "我的世界 {version}", input_w(ui, 320.0));
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("版本隔离")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        ui.horizontal(|ui| {
            for (v, label) in [(-1i64, "跟随全局"), (1, "隔离"), (0, "共享")] {
                if ui
                    .radio_value(&mut indie, v, RichText::new(label).size(theme::FONT_BODY))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .changed()
                {
                    // 值在保存时写入
                }
            }
        });
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("Java 选择模式")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::combo(p, "inst-java-mode")
            .selected_text(
                RichText::new(match java_mode {
                    1 => "按版本区间",
                    2 => "版本文件夹内 Java",
                    3 => "指定路径",
                    _ => "自动（跟随全局）",
                })
                .size(theme::FONT_BODY),
            )
            .width(input_w(ui, 260.0))
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "自动（跟随全局）"),
                    (1, "按版本区间"),
                    (2, "版本文件夹内 Java"),
                    (3, "指定路径"),
                ] {
                    if widgets::combo_item(ui, p, java_mode == v, label).clicked() {
                        java_mode = v;
                    }
                }
            });
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("登录方式限制")
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        widgets::combo(p, "inst-login-mode")
            .selected_text(
                RichText::new(match login_mode {
                    1 => "仅正版",
                    2 => "仅离线",
                    3 => "统一通行证",
                    4 => "第三方认证",
                    _ => "正版或离线",
                })
                .size(theme::FONT_BODY),
            )
            .width(input_w(ui, 260.0))
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "正版或离线"),
                    (1, "仅正版"),
                    (2, "仅离线"),
                    (3, "统一通行证"),
                    (4, "第三方认证"),
                ] {
                    if widgets::combo_item(ui, p, login_mode == v, label).clicked() {
                        login_mode = v;
                    }
                }
            });
        ui.add_space(theme::SPACE_8);
        ui.label(
            RichText::new("留空 = 跟随全局设置；这些设置只对本版本生效，支持 {version} 等标记")
                .size(theme::FONT_CAPTION)
                .color(p.text_faint),
        );

        ui.add_space(theme::SPACE_8);
        if widgets::primary_button(ui, p, "保存版本设置").clicked() {
            settings.set("VersionRam", ram as i64);
            settings.set("LaunchArgumentJavaSelect", java.clone());
            settings.set("VersionAdvanceJvm", jvm.clone());
            settings.set("VersionAdvanceGame", game.clone());
            settings.set("VersionAdvanceRun", before.clone());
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

fn mods_tab(app: &mut App, ui: &mut egui::Ui, p: Palette, inst: &bcl_kernel::instance::Instance) {
    if !inst.modable() {
        widgets::card_flat(ui, p, |ui| {
            widgets::empty_state(ui, p, "该版本不支持模组（原版 / OptiFine）");
        });
        return;
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} 个模组", app.mods.len()))
                .size(theme::FONT_BODY)
                .color(p.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "打开目录").clicked() {
                let dir = inst.mods_dir();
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
    widgets::v_gap(ui);

    // ---- 可更新的 Mod ----
    if !app.mod_updates.is_empty() {
        widgets::card_flat(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} 个 Mod 有更新", app.mod_updates.len()))
                        .size(theme::FONT_BODY)
                        .strong()
                        .color(p.warning),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::primary_button(ui, p, "全部更新").clicked() {
                        app.update_all_mods();
                    }
                });
            });
            ui.add_space(theme::SPACE_8);
            for u in app.mod_updates.iter().take(8) {
                ui.label(
                    RichText::new(format!(
                        "· {} · {}（{}）",
                        util::truncate(&u.old_file, 40),
                        u.new_version,
                        u.new_file
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
                );
            }
            if app.mod_updates.len() > 8 {
                ui.label(
                    RichText::new(format!("… 还有 {} 个", app.mod_updates.len() - 8))
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            }
        });
        ui.add_space(theme::SPACE_8);
    }

    // ---- 安装新模组：统一走下载页 ----
    widgets::card_flat(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("安装新模组")
                    .size(theme::FONT_BODY)
                    .color(p.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::primary_button(ui, p, "打开下载页").clicked() {
                    app.goto_download(DownloadSection::Resources(ResourceKind::Mod));
                }
            });
        });
        ui.add_space(theme::SPACE_4);
        ui.label(
            RichText::new("搜索、查看详情和安装都在「下载 · 模组」完成")
                .size(theme::FONT_CAPTION)
                .color(p.text_faint),
        );
    });

    widgets::v_gap(ui);

    if app.mods.is_empty() {
        widgets::card_flat(ui, p, |ui| {
            widgets::empty_state(ui, p, "mods 目录里还没有模组");
        });
    }

    // ---- 本地 Mod 搜索与批量操作（PCL Mod 管理页）----
    widgets::card_flat(ui, p, |ui| {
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
                        .size(theme::FONT_CAPTION)
                        .color(p.primary),
                );
            }
        });
        if !app.mod_selected.is_empty() {
            ui.add_space(theme::SPACE_8);
            ui.horizontal(|ui| {
                let picked: Vec<bcl_kernel::mods::ModInfo> = app
                    .mods
                    .iter()
                    .filter(|m| app.mod_selected.contains(&m.path))
                    .cloned()
                    .collect();
                let refs: Vec<&bcl_kernel::mods::ModInfo> = picked.iter().collect();
                if widgets::ghost_button(ui, p, "批量启用").clicked() {
                    let ok = bcl_kernel::mods::batch_set_enabled(&refs, true)
                        .iter()
                        .filter(|r| r.is_ok())
                        .count();
                    app.hint_success(format!("已启用 {ok} 个模组"));
                    app.mod_selected.clear();
                    app.refresh_mods();
                }
                if widgets::ghost_button(ui, p, "批量禁用").clicked() {
                    let ok = bcl_kernel::mods::batch_set_enabled(&refs, false)
                        .iter()
                        .filter(|r| r.is_ok())
                        .count();
                    app.hint_success(format!("已禁用 {ok} 个模组"));
                    app.mod_selected.clear();
                    app.refresh_mods();
                }
                if widgets::danger_button(ui, p, "批量删除").clicked() {
                    let ok = bcl_kernel::mods::batch_delete(&refs)
                        .iter()
                        .filter(|r| r.is_ok())
                        .count();
                    app.hint(format!("已删除 {ok} 个模组"));
                    app.mod_selected.clear();
                    app.refresh_mods();
                }
            });
        }
        ui.add_space(theme::SPACE_4);
        ui.label(
            RichText::new("也可把 .jar / .zip / .litemod 文件拖进窗口安装")
                .size(theme::FONT_CAPTION)
                .color(p.text_faint),
        );
    });

    widgets::v_gap(ui);

    // 加权模糊筛选（PCL 阈值 0.35）
    let visible: Vec<bcl_kernel::mods::ModInfo> =
        bcl_kernel::mods::fuzzy_filter(&app.mods, &app.mod_local_search, 0.35)
            .into_iter()
            .cloned()
            .collect();
    if visible.is_empty() {
        widgets::card_flat(ui, p, |ui| {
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
        .size(theme::FONT_CAPTION)
        .color(p.text_faint),
    );
    ui.add_space(theme::SPACE_8);

    let mut toggled: Option<(usize, bool)> = None;
    let mut deleted: Option<usize> = None;

    // 模组列表不再单独套 ScrollArea：外层（右侧详情列）已经负责滚动，
    // 嵌套滚动会让「翻动」变成两层同时动，手感很差。
    for (idx, m) in visible.iter().enumerate() {
        widgets::row(
            ui,
            theme::SQUIRCLE_ITEM,
            p.card,
            theme::hairline(&p),
            egui::Margin::symmetric(12, 10),
            |ui| {
                ui.horizontal(|ui| {
                    let mut selected = app.mod_selected.contains(&m.path);
                    if ui
                        .checkbox(&mut selected, "")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .changed()
                    {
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
                            bcl_kernel::resources::mod_display(&m.name, &m.file_name, style);
                        ui.label(
                            RichText::new(util::truncate(&title, 40))
                                .size(theme::FONT_BODY)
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
                            RichText::new(format!("{} · {}", util::truncate(&detail, 30), sub))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_faint),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::small_button(ui, p, "删除", p.danger, 24.0).clicked() {
                            deleted = Some(idx);
                        }
                        let label = if m.enabled { "禁用" } else { "启用" };
                        if widgets::small_button(ui, p, label, p.primary, 24.0).clicked() {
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
            },
        );
        ui.add_space(theme::SPACE_8);
    }

    if let Some((idx, enabled)) = toggled {
        if let Some(m) = visible.get(idx).cloned() {
            match bcl_kernel::mods::set_enabled(&m, enabled) {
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
            match bcl_kernel::mods::delete(&m) {
                Ok(()) => {
                    app.hint(format!("已删除 {}", m.name));
                    app.refresh_mods();
                }
                Err(e) => app.hint_error(format!("删除失败：{e}")),
            }
        }
    }
}
