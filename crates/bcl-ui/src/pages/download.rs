//! 下载页 —— 对应 PCL 的 `PageDownloadLeft` / `PageDownloadInstall`。

use crate::app::App;
use crate::theme::Palette;
use crate::widgets;
use egui::{Align, Layout, RichText, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("下载版本").size(24.0).strong().color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, p, "刷新列表").clicked() {
                app.manifest = None;
                app.load_manifest();
            }
        });
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new("从 Mojang 官方或镜像源安装原版游戏")
            .size(12.5)
            .color(p.text_dim),
    );
    ui.add_space(14.0);

    // 搜索 + 筛选
    ui.horizontal(|ui| {
        widgets::text_input(ui, p, &mut app.search, "搜索版本号…", 220.0);
        ui.add_space(8.0);
        let mut snapshots = app.show_snapshots;
        if ui
            .checkbox(
                &mut snapshots,
                RichText::new("显示快照").size(12.5).color(p.text_dim),
            )
            .changed()
        {
            app.show_snapshots = snapshots;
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
    let show_snapshots = app.show_snapshots;

    let versions: Vec<(String, String, String)> = manifest
        .versions
        .iter()
        .filter(|v| show_snapshots || v.version_type == "release")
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

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (id, vtype, date) in &versions {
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
                                if vtype == "release" {
                                    "正式版"
                                } else {
                                    "快照"
                                },
                                if vtype == "release" {
                                    p.success
                                } else {
                                    p.warning
                                },
                            );
                            ui.label(RichText::new(date).size(11.0).color(p.text_faint));

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let installed = app.instances.iter().any(|i| &i.id == id);
                                if installed {
                                    ui.label(RichText::new("已安装").size(11.5).color(p.success));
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
        });

    if let Some(id) = to_install {
        app.hint(format!("开始安装 {id}"));
        app.install_version(id);
    }
}
