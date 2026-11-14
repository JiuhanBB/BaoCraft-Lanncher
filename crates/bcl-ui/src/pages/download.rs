//! 下载页 —— 对应 PCL 的 `PageDownloadLeft` / `PageDownloadInstall`。
//!
//! 两个子页：
//! * **游戏版本**：从官方/镜像拉版本清单，装原版；
//! * **模组加载器**：给已安装的原版版本装 Fabric / Quilt / Forge / NeoForge。

use crate::app::{App, DownloadTab, VersionFilter};
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_core::instance::LoaderKind;
use bcl_core::resources::ResourceKind;
use bcl_core::util;
use egui::{Align, Layout, RichText, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("下载").size(24.0).strong().color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if app.download_tab == DownloadTab::Game
                && widgets::ghost_button(ui, p, "刷新列表").clicked()
            {
                app.manifest = None;
                app.load_manifest();
            }
            if app.download_tab == DownloadTab::Mods
                && widgets::ghost_button(ui, p, "打开模组目录").clicked()
            {
                if let Some(inst) = app.current_instance() {
                    let mode = app.settings.get_i64("LaunchArgumentIndieV2");
                    let dir = inst.mods_dir_for(mode);
                    std::fs::create_dir_all(&dir).ok();
                    let _ = bcl_core::util::open_folder(&dir);
                }
            }
        });
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new(match app.download_tab {
            DownloadTab::Game => "从 Mojang 官方或镜像源安装原版游戏",
            DownloadTab::Loader => "给已安装的原版版本加装模组加载器",
            DownloadTab::Mods => "从 Modrinth 搜索并一键装到当前版本",
            DownloadTab::Resources => "五类社区资源：模组 / 整合包 / 数据包 / 资源包 / 光影",
        })
        .size(12.5)
        .color(p.text_dim),
    );
    ui.add_space(12.0);

    ui.horizontal(|ui| {
        for (tab, label) in [
            (DownloadTab::Game, "游戏版本"),
            (DownloadTab::Loader, "模组加载器"),
            (DownloadTab::Mods, "模组"),
            (DownloadTab::Resources, "社区资源"),
        ] {
            let selected = app.download_tab == tab;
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
                        .min_size(Vec2::new(84.0, 28.0)),
                )
                .clicked()
            {
                app.download_tab = tab;
            }
        }
    });
    ui.add_space(12.0);

    match app.download_tab {
        DownloadTab::Game => game_tab(app, ui, p),
        // 加载器 / 模组页内容会超出可视区，套一层滚动
        DownloadTab::Loader | DownloadTab::Mods | DownloadTab::Resources => {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match app.download_tab {
                    DownloadTab::Loader => loader_tab(app, ui, p),
                    DownloadTab::Mods => mods_tab(app, ui, p),
                    DownloadTab::Resources => resources_tab(app, ui, p),
                    DownloadTab::Game => {}
                });
        }
    }
}

/// 社区资源五类统一搜索页（PCL PageDownload/Resource/*）。
fn resources_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    // C4：详情页（多文件版本列表 / 依赖 / 复制标题+原名）
    if let Some((id, title)) = app.resource_detail.clone() {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "← 返回列表").clicked() {
                app.resource_detail = None;
            }
        });
        ui.add_space(8.0);
        widgets::card_titled(ui, p, &title, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("项目 ID：{id}"))
                        .size(12.0)
                        .color(p.text_dim),
                );
                if widgets::ghost_button(ui, p, "复制标题+ID").clicked() {
                    bcl_core::util::copy_to_clipboard(&format!("{title} · {id}"));
                    app.hint("已复制");
                }
            });
            ui.add_space(8.0);
            widgets::separator(ui, p);
            ui.add_space(8.0);
            ui.label(RichText::new("版本文件").size(13.0).strong().color(p.text));
            if app.resource_versions_loading {
                ui.spinner();
            }
            if app.resource_versions.is_empty() && !app.resource_versions_loading {
                ui.label(
                    RichText::new("当前游戏版本下没有可用的文件")
                        .size(12.0)
                        .color(p.text_faint),
                );
            }
            let versions = app.resource_versions.clone();
            for v in versions.iter().take(20) {
                ui.add_space(6.0);
                widgets::card(ui, p, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if v.name.is_empty() {
                                    &v.version_number
                                } else {
                                    &v.name
                                })
                                .size(12.5)
                                .color(p.text),
                            );
                            let kind_label = if v.is_preview() {
                                "测试版"
                            } else {
                                "正式版"
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    kind_label,
                                    if v.version_type.is_empty() {
                                        "未知"
                                    } else {
                                        &v.version_type
                                    }
                                ))
                                .size(10.5)
                                .color(if v.is_preview() {
                                    p.warning
                                } else {
                                    p.success
                                }),
                            );
                            let files: Vec<&str> =
                                v.files.iter().map(|f| f.filename.as_str()).collect();
                            ui.label(
                                RichText::new(util::truncate(&files.join(" / "), 60))
                                    .size(11.0)
                                    .color(p.text_faint),
                            );
                            let deps: Vec<String> = v
                                .dependencies
                                .iter()
                                .filter(|d| d.dependency_type == "required")
                                .filter_map(|d| d.project_id.clone())
                                .collect();
                            if !deps.is_empty() {
                                ui.label(
                                    RichText::new(format!("必需前置：{}", deps.join(", ")))
                                        .size(11.0)
                                        .color(p.warning),
                                );
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(v.date_published.get(..10).unwrap_or(""))
                                    .size(10.5)
                                    .color(p.text_faint),
                            );
                        });
                    });
                });
            }
        });
        return;
    }

    widgets::card(ui, p, |ui| {
        ui.label(RichText::new("资源类别").size(12.5).color(p.text_dim));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for kind in ResourceKind::ALL {
                let selected = app.resource_kind == kind;
                let btn =
                    egui::Button::new(RichText::new(kind.label()).size(12.5).color(if selected {
                        p.primary
                    } else {
                        p.text_dim
                    }))
                    .fill(if selected {
                        p.primary_bg
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .corner_radius(crate::theme::RADIUS_BUTTON)
                    .min_size(Vec2::new(0.0, 26.0));
                if ui.add(btn).clicked() {
                    app.resource_kind = kind;
                    app.resource_results.clear();
                }
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let resp = widgets::text_input(ui, p, &mut app.resource_query, "搜索资源名称…", 300.0);
            let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if widgets::primary_button(ui, p, "搜索").clicked() || submit {
                app.search_resources();
            }
            if app.resource_searching {
                ui.spinner();
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "来源：Modrinth（无需 key）+ CurseForge（设置 CURSEFORGE_API_KEY 环境变量后启用）",
            )
            .size(11.0)
            .color(p.text_faint),
        );
        if let Some(inst) = app.current_instance() {
            let dir = bcl_core::resources::install_dir(&inst.dir, app.resource_kind);
            ui.label(
                RichText::new(format!("安装到 {}", dir.display()))
                    .size(11.0)
                    .color(p.text_faint),
            );
        }
    });

    if !app.resource_results.is_empty() {
        ui.add_space(10.0);
        widgets::card(ui, p, |ui| {
            ui.label(
                RichText::new(format!("{} 个结果", app.resource_results.len()))
                    .size(12.5)
                    .color(p.text_dim),
            );
            ui.add_space(6.0);
            let results = app.resource_results.clone();
            let mut to_install: Option<(bcl_core::resources::ResourceSource, String, String)> =
                None;
            let mut to_detail: Option<(String, String)> = None;
            for hit in &results {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(util::truncate(&hit.title, 36))
                                .size(13.0)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {} 次下载",
                                hit.source.label(),
                                util::truncate(&hit.description, 52),
                                hit.downloads
                            ))
                            .size(11.0)
                            .color(p.text_faint),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if hit.source == bcl_core::resources::ResourceSource::Modrinth
                            && widgets::ghost_button(ui, p, "详情").clicked()
                        {
                            to_detail = Some((hit.id.clone(), hit.title.clone()));
                        }
                        // 五类资源 + 两个来源都可以装（整合包走导入流程，这里除外）
                        if app.resource_kind != ResourceKind::Modpack
                            && widgets::ghost_button(ui, p, "安装").clicked()
                        {
                            to_install = Some((hit.source, hit.id.clone(), hit.title.clone()));
                        }
                    });
                });
                ui.add_space(2.0);
                widgets::separator(ui, p);
            }
            if let Some((id, title)) = to_detail {
                app.open_resource_detail(id, title);
            }
            if let Some((source, id, title)) = to_install {
                let kind = app.resource_kind;
                app.install_resource(kind, source, id, title);
            }
        });
    }
}

fn version_badge(vtype: &str) -> &'static str {
    match vtype {
        "release" => "正式版",
        "snapshot" => "快照",
        "pre-release" | "release_candidate" => "预发布",
        "old_alpha" | "old_beta" => "远古版",
        _ => "其它",
    }
}

fn game_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal_wrapped(|ui| {
        widgets::text_input(ui, p, &mut app.search, "搜索版本号…", 200.0);
        ui.add_space(8.0);
        for filter in [
            VersionFilter::Release,
            VersionFilter::Snapshot,
            VersionFilter::Old,
            VersionFilter::All,
        ] {
            let selected = app.version_filter == filter;
            let btn =
                egui::Button::new(RichText::new(filter.label()).size(12.0).color(if selected {
                    p.primary
                } else {
                    p.text_dim
                }))
                .fill(if selected {
                    p.primary_bg
                } else {
                    egui::Color32::TRANSPARENT
                })
                .corner_radius(crate::theme::RADIUS_BUTTON)
                .min_size(Vec2::new(0.0, 26.0));
            if ui.add(btn).clicked() {
                app.version_filter = filter;
            }
        }
    });
    ui.add_space(10.0);

    if app.manifest.is_none() {
        widgets::card(ui, p, |ui| {
            if app.manifest_loading {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("正在获取版本列表…")
                            .size(13.0)
                            .color(p.text_dim),
                    );
                });
                ui.add_space(20.0);
            } else {
                widgets::empty_state(ui, p, "尚未加载版本列表");
                ui.vertical_centered(|ui| {
                    if widgets::primary_button(ui, p, "加载版本列表").clicked() {
                        app.load_manifest();
                    }
                });
                ui.add_space(20.0);
            }
        });
        return;
    }

    let manifest = app.manifest.as_ref().unwrap();
    let query = app.search.to_lowercase();
    let filter = app.version_filter;

    let versions: Vec<(String, String, String)> = manifest
        .versions
        .iter()
        .filter(|v| filter.matches(&v.id, &v.version_type))
        .filter(|v| query.is_empty() || v.id.to_lowercase().contains(&query))
        .take(400)
        .map(|v| {
            (
                v.id.clone(),
                v.version_type.clone(),
                v.release_time.get(..10).unwrap_or("").to_string(),
            )
        })
        .collect();

    ui.label(
        RichText::new(format!("{} 个版本", versions.len()))
            .size(12.0)
            .color(p.text_faint),
    );
    ui.add_space(6.0);

    let mut to_install: Option<String> = None;

    // C4：按大版本分组（1.21 / 1.20 / …），老版本归到「1.5 及更早」
    type Grouped = (String, Vec<(String, String, String)>);
    let mut groups: Vec<Grouped> = Vec::new();
    for v in versions {
        let g = bcl_core::resources::group_by_major(&v.0);
        if let Some((_, items)) = groups.iter_mut().find(|(name, _)| name == &g) {
            items.push(v);
        } else {
            groups.push((g, vec![v]));
        }
    }
    groups.sort_by(|a, b| {
        let num = |s: &str| -> i32 {
            s.trim_start_matches("1.")
                .split_whitespace()
                .next()
                .and_then(|x| x.parse().ok())
                .unwrap_or(0)
        };
        num(&b.0).cmp(&num(&a.0))
    });

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (group, items) in &groups {
                ui.label(RichText::new(group).size(12.5).strong().color(p.primary));
                ui.add_space(4.0);
                for (id, vtype, date) in items {
                    egui::Frame::NONE
                        .fill(p.card)
                        .corner_radius(crate::theme::RADIUS_ITEM)
                        .stroke(egui::Stroke::new(1.0, p.border))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(id).size(13.5).color(p.text));
                                widgets::chip(
                                    ui,
                                    p,
                                    version_badge(vtype),
                                    if vtype == "release" {
                                        p.success
                                    } else if vtype.starts_with("old_") {
                                        p.text_dim
                                    } else {
                                        p.warning
                                    },
                                );
                                ui.label(RichText::new(date).size(11.0).color(p.text_faint));

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let installed = app.instances.iter().any(|i| &i.id == id);
                                    if installed {
                                        ui.label(
                                            RichText::new("已安装").size(11.5).color(p.success),
                                        );
                                    } else if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("安装")
                                                    .size(12.0)
                                                    .color(egui::Color32::WHITE),
                                            )
                                            .fill(p.primary)
                                            .corner_radius(crate::theme::RADIUS_SMALL)
                                            .min_size(Vec2::new(52.0, 24.0)),
                                        )
                                        .clicked()
                                    {
                                        to_install = Some(id.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(5.0);
                }
                ui.add_space(8.0);
            }
        });

    if let Some(id) = to_install {
        app.hint(format!("开始安装 {id}"));
        app.install_version(id);
    }
}

fn loader_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    if app.instances.is_empty() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "还没有安装任何原版版本");
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("加载器要装在原版之上，先去「游戏版本」装一个吧")
                        .size(12.0)
                        .color(p.text_faint),
                );
            });
            ui.add_space(16.0);
        });
        return;
    }

    widgets::card_titled(ui, p, "选择", |ui| {
        ui.label(RichText::new("游戏版本").size(12.5).color(p.text_faint));
        ui.add_space(2.0);
        let current = if app.loader_mc.is_empty() {
            "（未选择）".to_string()
        } else {
            app.loader_mc.clone()
        };
        let mut picked_mc: Option<String> = None;
        egui::ComboBox::from_id_salt("loader-mc")
            .selected_text(RichText::new(current).size(13.0))
            .width(ui.available_width().min(420.0))
            .show_ui(ui, |ui| {
                for inst in &app.instances {
                    if inst.loader != LoaderKind::Vanilla {
                        continue;
                    }
                    if ui
                        .selectable_label(
                            app.loader_mc == inst.id,
                            RichText::new(&inst.id).size(13.0),
                        )
                        .clicked()
                    {
                        picked_mc = Some(inst.id.clone());
                    }
                }
            });
        if let Some(mc) = picked_mc {
            if app.loader_mc != mc {
                app.loader_mc = mc;
                app.loader_versions.clear();
                app.loader_pick = None;
            }
        }

        ui.add_space(10.0);

        ui.label(RichText::new("加载器").size(12.5).color(p.text_faint));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            for kind in LoaderKind::INSTALLABLE {
                let selected = app.loader_kind == kind;
                let color = if selected { p.primary } else { p.text_dim };
                if ui
                    .add(
                        egui::Button::new(RichText::new(kind.name()).size(13.0).color(color))
                            .fill(if selected {
                                p.primary_bg
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(egui::Stroke::new(
                                1.0,
                                if selected { p.primary_soft } else { p.border },
                            ))
                            .corner_radius(crate::theme::RADIUS_BUTTON)
                            .min_size(Vec2::new(78.0, 28.0)),
                    )
                    .clicked()
                    && !selected
                {
                    app.loader_kind = kind;
                    app.loader_versions.clear();
                    app.loader_pick = None;
                }
            }
        });

        if app.loader_kind.needs_installer() {
            ui.add_space(6.0);
            ui.label(
                RichText::new("Forge / NeoForge 需要运行官方 installer，耗时较长（1~3 分钟）")
                    .size(11.5)
                    .color(p.warning),
            );
        }
        if matches!(app.loader_kind, LoaderKind::OptiFine) {
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "OptiFine 仅支持 1.13 及以下自动安装；1.14+ 只有图形安装器，需手动安装",
                )
                .size(11.5)
                .color(p.warning),
            );
        }

        // C2：组合兼容检查 —— 检查目标版本已有的加载器与准备安装的是否冲突
        let parent = app
            .instances
            .iter()
            .find(|i| i.id == app.loader_mc)
            .cloned();
        let existing: Vec<bcl_core::loaders::Component> = parent
            .as_ref()
            .map(|i| match i.loader {
                LoaderKind::Fabric => vec![bcl_core::loaders::Component::Fabric],
                LoaderKind::Quilt => vec![bcl_core::loaders::Component::Quilt],
                LoaderKind::Forge => vec![bcl_core::loaders::Component::Forge],
                LoaderKind::NeoForge => vec![bcl_core::loaders::Component::NeoForge],
                LoaderKind::OptiFine => vec![bcl_core::loaders::Component::OptiFine],
                LoaderKind::LiteLoader => vec![bcl_core::loaders::Component::LiteLoader],
                _ => vec![],
            })
            .unwrap_or_default();
        let wanted: Vec<bcl_core::loaders::Component> = match app.loader_kind {
            LoaderKind::Fabric => vec![bcl_core::loaders::Component::Fabric],
            LoaderKind::Quilt => vec![bcl_core::loaders::Component::Quilt],
            LoaderKind::Forge => vec![bcl_core::loaders::Component::Forge],
            LoaderKind::NeoForge => vec![bcl_core::loaders::Component::NeoForge],
            LoaderKind::OptiFine => vec![bcl_core::loaders::Component::OptiFine],
            LoaderKind::LiteLoader => vec![bcl_core::loaders::Component::LiteLoader],
            _ => vec![],
        };
        let mut combo = existing.clone();
        combo.extend(wanted.iter().copied());
        combo.dedup();
        let mc = parent
            .as_ref()
            .map(|i| i.mc_version.clone())
            .unwrap_or_default();
        let conflicts = bcl_core::loaders::check_compatibility(&combo, &mc);
        if !conflicts.is_empty() {
            ui.add_space(6.0);
            for c in &conflicts {
                ui.label(RichText::new(format!("✗ {c}")).size(11.5).color(p.danger));
            }
        }

        ui.add_space(12.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("加载器版本").size(12.5).color(p.text_faint));
            if app.loader_versions_loading {
                ui.spinner();
            }
            if widgets::ghost_button(ui, p, "获取列表").clicked() {
                app.load_loader_versions();
            }
        });
        ui.add_space(2.0);

        if app.loader_versions.is_empty() {
            ui.label(
                RichText::new("点击「获取列表」拉取可用版本")
                    .size(12.0)
                    .color(p.text_faint),
            );
        } else {
            let current = app
                .loader_pick
                .clone()
                .unwrap_or_else(|| "（未选择）".to_string());
            let mut picked = None;
            egui::ComboBox::from_id_salt("loader-version")
                .selected_text(RichText::new(current).size(13.0))
                .width(ui.available_width().min(420.0))
                .show_ui(ui, |ui| {
                    for v in &app.loader_versions {
                        if ui
                            .selectable_label(
                                app.loader_pick.as_deref() == Some(v.version.as_str()),
                                RichText::new(v.display()).size(12.5),
                            )
                            .clicked()
                        {
                            picked = Some(v.version.clone());
                        }
                    }
                });
            if let Some(v) = picked {
                app.loader_pick = Some(v);
            }
        }

        ui.add_space(16.0);

        let ready = !app.loader_mc.is_empty()
            && app.loader_pick.is_some()
            && app.task.is_none()
            && conflicts.is_empty();
        if widgets::primary_button_enabled(
            ui,
            p,
            &format!("安装 {}", app.loader_kind.name()),
            ready,
        )
        .clicked()
        {
            app.install_loader();
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "说明", |ui| {
        for text in [
            "Fabric / Quilt：直接写入 profile JSON 并补齐依赖库，通常几秒完成。",
            "Forge / NeoForge：调用官方 installer，会自己下载几百 MB 依赖，慢是正常的。",
            "装完后新版本会出现在「版本」页，名字形如 1.16.5-fabric-0.20.1。",
            "同一个原版版本可以装多个加载器，互不影响。",
        ] {
            ui.label(
                RichText::new(format!("· {text}"))
                    .size(12.0)
                    .color(p.text_dim),
            );
        }
    });
}

// ---------------------------------------------------------------------------
// 模组（Modrinth）
// ---------------------------------------------------------------------------

fn mods_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let Some(inst) = app.current_instance().cloned() else {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "请先在「版本」页选择一个版本");
        });
        return;
    };

    if !inst.modable() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state(ui, p, "该版本不支持模组（原版 / OptiFine）");
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("先到「模组加载器」页装一个 Fabric / Forge 吧")
                        .size(12.0)
                        .color(p.text_faint),
                );
            });
            ui.add_space(16.0);
        });
        return;
    }

    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "装到 {}（{} / {}）",
                    inst.display_name(),
                    inst.mc_version,
                    inst.loader.name()
                ))
                .size(12.0)
                .color(p.text_dim),
            );
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let resp =
                widgets::text_input(ui, p, &mut app.mod_search, "搜索模组，例如 sodium…", 320.0);
            let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if widgets::primary_button(ui, p, "搜索").clicked() || submit {
                app.search_mods();
            }
            if app.mod_searching {
                ui.spinner();
            }
        });

        if !app.mod_results.is_empty() {
            ui.add_space(10.0);
            widgets::separator(ui, p);
            ui.add_space(8.0);

            let mut to_install: Option<(String, String)> = None;
            for hit in &app.mod_results {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(util::truncate(&hit.title, 36))
                                .size(13.5)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} · {} 次下载",
                                util::truncate(&hit.description, 60),
                                hit.downloads
                            ))
                            .size(11.0)
                            .color(p.text_faint),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::primary_button(ui, p, "安装").clicked() {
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
        } else if !app.mod_searching {
            ui.add_space(10.0);
            ui.label(
                RichText::new("输入关键词搜索 Modrinth，装完会自动刷新「版本 · 模组」列表")
                    .size(11.5)
                    .color(p.text_faint),
            );
            ui.add_space(10.0);
            ui.label(RichText::new("常用关键词").size(11.5).color(p.text_faint));
            ui.add_space(6.0);
            let mut pick: Option<&str> = None;
            ui.horizontal_wrapped(|ui| {
                for name in ["sodium", "lithium", "iris", "fabric-api", "jei", "modmenu"] {
                    let btn = egui::Button::new(RichText::new(name).size(11.5).color(p.primary))
                        .fill(p.primary_bg)
                        .corner_radius(theme::RADIUS_BUTTON)
                        .min_size(Vec2::new(0.0, 26.0));
                    if ui.add(btn).clicked() {
                        pick = Some(name);
                    }
                }
            });
            if let Some(q) = pick {
                app.mod_search = q.to_string();
                app.search_mods();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_badges_cover_all_types() {
        assert_eq!(version_badge("release"), "正式版");
        assert_eq!(version_badge("snapshot"), "快照");
        assert_eq!(version_badge("old_beta"), "远古版");
    }
}
