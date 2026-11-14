//! 其他页 —— 对应 PCL 的 `PageOtherLeft` / `PageOtherAbout`。

use crate::app::{App, OtherTab};
use crate::theme::Palette;
use crate::widgets;
use bcl_core::util;
use egui::{Align, Layout, RichText};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(RichText::new("其他").size(24.0).strong().color(p.text));
    ui.add_space(2.0);
    ui.label(
        RichText::new("关于、帮助与运行环境")
            .size(12.5)
            .color(p.text_dim),
    );
    ui.add_space(12.0);

    ui.horizontal(|ui| {
        for (tab, label) in [(OtherTab::About, "关于"), (OtherTab::Help, "帮助")] {
            let selected = app.other_tab == tab;
            let btn = egui::Button::new(RichText::new(label).size(13.5).color(if selected {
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
            .min_size(egui::Vec2::new(72.0, 28.0));
            if ui.add(btn).clicked() {
                app.other_tab = tab;
                if tab == OtherTab::Help && app.help_entries.is_empty() {
                    app.help_entries =
                        bcl_core::help::all_entries(&bcl_core::paths::PATHS.appdata, true);
                }
            }
        }
    });
    ui.add_space(12.0);

    match app.other_tab {
        OtherTab::Help => help_tab(app, ui, p),
        OtherTab::About => about_tab(app, ui, p),
    }
}

/// 帮助页（PCL PageOtherHelp：分类卡片 + 加权模糊搜索 + 详情页）。
fn help_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    if app.help_entries.is_empty() {
        app.help_entries = bcl_core::help::all_entries(&bcl_core::paths::PATHS.appdata, true);
    }
    if let Some(entry) = app.help_open.clone() {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "← 返回列表").clicked() {
                app.help_open = None;
            }
        });
        ui.add_space(8.0);
        widgets::card_titled(ui, p, &entry.title, |ui| {
            ui.label(
                RichText::new(&entry.description)
                    .size(12.5)
                    .color(p.text_dim),
            );
            ui.add_space(8.0);
            widgets::separator(ui, p);
            ui.add_space(8.0);
            for line in entry.content.lines() {
                ui.label(RichText::new(line).size(12.5).color(p.text));
            }
        });
        return;
    }

    ui.horizontal(|ui| {
        widgets::text_input(
            ui,
            p,
            &mut app.help_query,
            "搜索帮助（标题 / 关键词 / 正文）…",
            320.0,
        );
        if widgets::ghost_button(ui, p, "刷新帮助").clicked() {
            app.help_entries = bcl_core::help::all_entries(&bcl_core::paths::PATHS.appdata, true);
            app.hint("已重新加载帮助");
        }
        if widgets::ghost_button(ui, p, "打开帮助目录").clicked() {
            let dir = bcl_core::help::help_dir(&bcl_core::paths::PATHS.appdata);
            std::fs::create_dir_all(&dir).ok();
            let _ = util::open_folder(&dir);
        }
    });
    ui.label(
        RichText::new("可在「帮助目录」放 .json 自定义条目，.helpignore 可按标题忽略")
            .size(11.0)
            .color(p.text_faint),
    );
    ui.add_space(10.0);

    let query = app.help_query.clone();
    let hits: Vec<bcl_core::help::HelpEntry> = if query.trim().is_empty() {
        app.help_entries.clone()
    } else {
        bcl_core::help::search(&app.help_entries, &query, 0.08, 20)
            .into_iter()
            .cloned()
            .collect()
    };

    let mut to_open: Option<bcl_core::help::HelpEntry> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if hits.is_empty() {
                widgets::card(ui, p, |ui| {
                    widgets::empty_state(ui, p, "没有匹配的帮助条目");
                });
                return;
            }
            let cats = bcl_core::help::categories(&hits);
            for cat in cats {
                widgets::card_titled(ui, p, &cat, |ui| {
                    let in_cat: Vec<&bcl_core::help::HelpEntry> = hits
                        .iter()
                        .filter(|e| e.categories.contains(&cat))
                        .collect();
                    for e in in_cat {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&e.title).size(13.0).color(p.text));
                                ui.label(
                                    RichText::new(util::truncate(&e.description, 70))
                                        .size(11.0)
                                        .color(p.text_faint),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::ghost_button(ui, p, "查看").clicked() {
                                    to_open = Some(e.clone());
                                }
                            });
                        });
                        ui.add_space(2.0);
                    }
                });
                ui.add_space(8.0);
            }
        });
    if let Some(e) = to_open {
        app.help_open = Some(e);
    }
}

fn about_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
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

            widgets::card_titled(ui, p, "反馈", |ui| {
                ui.label(
                    RichText::new("提交问题前请附上日志，并先搜索是否已有相同 Issue")
                        .size(12.0)
                        .color(p.text_dim),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::ghost_button(ui, p, "GitHub Issues").clicked() {
                        let _ = util::open_url(
                            "https://github.com/JiuhanBB/BaoCraft-Lanncher/issues",
                        );
                    }
                    if widgets::ghost_button(ui, p, "打开日志目录").clicked() {
                        let _ = util::open_folder(&bcl_core::paths::PATHS.logs);
                    }
                    if widgets::ghost_button(ui, p, "复制系统诊断").clicked() {
                        let info = bcl_core::util::system_diagnostics().join("\n");
                        bcl_core::util::copy_to_clipboard(&info);
                        app.log("已输出系统诊断信息到日志");
                        for line in bcl_core::util::system_diagnostics() {
                            app.log(line);
                        }
                        app.hint_success("系统诊断已复制到剪贴板");
                    }
                });
                ui.label(
                    RichText::new("提示：上传 bcl-YYYY-MM-DD.log 而不是截图")
                        .size(11.0)
                        .color(p.text_faint),
                );
            });

            ui.add_space(12.0);

            widgets::card_titled(ui, p, "路线图", |ui| {
                for (done, text) in [
                    (true, "Linux 桌面端（真机验证）"),
                    (false, "Windows 完整构建与真机运行（缺 mingw 工具链）"),
                    (true, "原版安装、启动、实例管理、Mod 管理、崩溃分析"),
                    (true, "多源并发下载与断点续传"),
                    (false, "macOS 编译与运行（需 macOS 机器）"),
                    (false, "Android 编译（需 NDK）"),
                    (false, "iOS（App Store 政策限制，计划中）"),
                    (true, "自定义主页 / 背景音乐 / 帮助系统 / 崩溃报告 zip"),
                    (true, "DNS SRV / 第三方登录 / 多游戏目录 / 版本独立设置"),
                    (true, "Fabric / Forge / NeoForge 安装器"),
                    (true, "整合包导入（CurseForge / Modrinth / MultiMC）"),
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
                    "启动前请确认已在「设置 · 启动」里选好 Java",
                    "版本显示「需补全」时，点「补全文件」会自动补齐缺失的 jar / 依赖 / 资源",
                    "下载源选「自动」时会在官方与镜像之间竞速，谁快用谁",
                ] {
                    ui.label(RichText::new(format!("· {text}")).size(12.0).color(p.text_dim));
                }
            });

            ui.add_space(20.0);
        });
}
