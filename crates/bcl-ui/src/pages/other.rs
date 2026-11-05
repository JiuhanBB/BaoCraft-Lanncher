//! 其他页 —— 对应 PCL 的 `PageOtherLeft` / `PageOtherAbout`。

use crate::app::App;
use crate::theme::Palette;
use crate::widgets;
use bcl_core::util;
use egui::{Align, Layout, RichText};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(RichText::new("其他").size(24.0).strong().color(p.text));
    ui.add_space(2.0);
    ui.label(
        RichText::new("关于 BCL 与运行环境")
            .size(12.5)
            .color(p.text_dim),
    );
    ui.add_space(14.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            widgets::card_titled(ui, p, "关于", |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("BCL").size(28.0).strong().color(p.primary));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("BaoCraft Lanncher")
                                .size(13.0)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format!("版本 {}", bcl_core::VERSION))
                                .size(11.5)
                                .color(p.text_faint),
                        );
                    });
                });

                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "一个用 Rust 重写的跨平台 Minecraft 启动器，参考 PCL（Plain Craft Launcher）的\
                         设计与交互。核心库与界面分离，目标平台：Windows / Linux / macOS / Android / iOS。",
                    )
                    .size(12.5)
                    .color(p.text_dim),
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if widgets::ghost_button(ui, p, "PCL 项目").clicked() {
                        let _ = util::open_url("https://github.com/Meloong-Git/PCL");
                    }
                    if widgets::ghost_button(ui, p, "Minecraft 官网").clicked() {
                        let _ = util::open_url("https://www.minecraft.net/");
                    }
                });
            });

            ui.add_space(12.0);

            widgets::card_titled(ui, p, "运行环境", |ui| {
                widgets::kv_row(ui, p, "操作系统", &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));
                widgets::kv_row(ui, p, "Minecraft 平台", bcl_core::paths::os_name());
                widgets::kv_row(ui, p, "架构标识", bcl_core::paths::os_arch());
                widgets::kv_row(ui, p, "游戏目录", &bcl_core::paths::PATHS.game.to_string_lossy());
                widgets::kv_row(ui, p, "配置目录", &bcl_core::paths::PATHS.appdata.to_string_lossy());
            });

            ui.add_space(12.0);

            widgets::card_titled(ui, p, "已检测的 Java", |ui| {
                if app.java_list.is_empty() {
                    ui.label(
                        RichText::new("尚未检测到 Java，可在设置页重新扫描")
                            .size(12.5)
                            .color(p.text_faint),
                    );
                    if widgets::ghost_button(ui, p, "开始扫描").clicked() {
                        app.refresh_java();
                    }
                } else {
                    for j in &app.java_list {
                        ui.horizontal(|ui| {
                            widgets::chip(ui, p, &format!("Java {}", j.major), p.primary);
                            ui.label(RichText::new(j.display()).size(12.5).color(p.text));
                            ui.label(
                                RichText::new(util::truncate(&j.path.to_string_lossy(), 60))
                                    .size(11.0)
                                    .color(p.text_faint),
                            );
                        });
                    }
                    ui.add_space(6.0);
                    if widgets::ghost_button(ui, p, "重新扫描").clicked() {
                        app.refresh_java();
                    }
                }
            });

            ui.add_space(12.0);

            widgets::card_titled(ui, p, "路线图", |ui| {
                for (done, text) in [
                    (true, "Windows / Linux 桌面端"),
                    (true, "原版安装、启动、实例管理、Mod 管理、崩溃分析"),
                    (true, "多源并发下载与断点续传"),
                    (false, "macOS 构建与测试"),
                    (false, "Android（egui + NativeActivity）"),
                    (false, "iOS"),
                    (false, "Fabric / Forge / NeoForge 安装器"),
                    (false, "整合包导入（CurseForge / Modrinth / MultiMC）"),
                ] {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::hover());
                        let color = if done { p.success } else { p.text_faint };
                        if done {
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "✓",
                                egui::FontId::proportional(13.0),
                                color,
                            );
                        } else {
                            ui.painter().circle_stroke(
                                rect.center(),
                                4.0,
                                egui::Stroke::new(1.2, color),
                            );
                        }
                        ui.label(RichText::new(text).size(12.5).color(p.text_dim));
                    });
                }
            });

            ui.add_space(12.0);

            widgets::card_titled(ui, p, "快捷键与提示", |ui| {
                for text in [
                    "启动前请确认已在「设置 → 启动」里选好 Java",
                    "版本显示「需补全」时，点「补全文件」会自动补齐缺失的 jar / 依赖 / 资源",
                    "下载源选「自动」时会在官方与镜像之间竞速，谁快用谁",
                ] {
                    ui.label(RichText::new(format!("· {text}")).size(12.0).color(p.text_dim));
                }
            });

            ui.add_space(20.0);
        });
}

// 保持导入使用
#[allow(dead_code)]
fn _unused(_: Align, _: Layout) {}
