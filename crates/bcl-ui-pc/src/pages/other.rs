//! 其他页 —— 对应 PCL 的 `PageOtherLeft` / `PageOtherAbout`。

use crate::app::{App, OtherTab};
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::util;
use egui::{Align, Layout, RichText};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(
        RichText::new("其他")
            .size(theme::FONT_TITLE)
            .strong()
            .color(p.text),
    );
    ui.add_space(theme::SPACE_4);
    ui.label(
        RichText::new("关于、帮助与运行环境")
            .size(theme::FONT_CAPTION)
            .color(p.text_dim),
    );
    widgets::v_gap(ui);

    ui.horizontal(|ui| {
        for (tab, label) in [(OtherTab::About, "关于"), (OtherTab::Help, "帮助")] {
            if widgets::seg_button(ui, p, label, app.other_tab == tab).clicked() {
                app.other_tab = tab;
                if tab == OtherTab::Help && app.help_entries.is_empty() {
                    app.help_entries =
                        bcl_kernel::help::all_entries(&bcl_kernel::paths::PATHS.appdata, true);
                }
            }
        }
    });
    widgets::v_gap(ui);

    match app.other_tab {
        OtherTab::Help => help_tab(app, ui, p),
        OtherTab::About => about_tab(app, ui, p),
    }
}

/// 帮助页（PCL PageOtherHelp：分类卡片 + 加权模糊搜索 + 详情页）。
fn help_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    if app.help_entries.is_empty() {
        app.help_entries = bcl_kernel::help::all_entries(&bcl_kernel::paths::PATHS.appdata, true);
    }
    if let Some(entry) = app.help_open.clone() {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "返回列表").clicked() {
                app.help_open = None;
            }
        });
        ui.add_space(theme::SPACE_8);
        // 帮助正文可能很长，放进滚动区（边缘渐隐按卡片底色淡出）
        let page_bg = app.page_bg(p);
        widgets::page_scroll(ui, page_bg, |ui| {
            let enter = widgets::motion_value(
                ui,
                ui.scope_id().with(("other-tab-enter", "help-detail")),
                true,
                false,
            );
            ui.add_space(theme::SPACE_12 * (1.0 - enter));
            widgets::card_titled(ui, p, &entry.title, |ui| {
                ui.label(
                    RichText::new(&entry.description)
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
                ui.add_space(theme::SPACE_8);
                widgets::separator(ui, p);
                ui.add_space(theme::SPACE_8);
                for line in entry.content.lines() {
                    ui.label(RichText::new(line).size(theme::FONT_CAPTION).color(p.text));
                }
            });
        });
        return;
    }

    // 工具栏：输入框宽度按剩余空间收缩，和按钮保持 16px 间隔；
    // 窗口极窄时按钮会自动换行，不会压到输入框上。
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_16;
        let buttons_w = 250.0;
        let input_w = (ui.available_width() - buttons_w).clamp(180.0, 320.0);
        widgets::text_input(
            ui,
            p,
            &mut app.help_query,
            "搜索帮助（标题 / 关键词 / 正文）…",
            input_w,
        );
        // 与 36px 的输入框等高，顶部/底部严格对齐
        if widgets::ghost_button_h(ui, p, "刷新帮助", 36.0).clicked() {
            app.help_entries =
                bcl_kernel::help::all_entries(&bcl_kernel::paths::PATHS.appdata, true);
            app.hint("已重新加载帮助");
        }
        if widgets::ghost_button_h(ui, p, "打开帮助目录", 36.0).clicked() {
            let dir = bcl_kernel::help::help_dir(&bcl_kernel::paths::PATHS.appdata);
            std::fs::create_dir_all(&dir).ok();
            let _ = util::open_folder(&dir);
        }
    });
    ui.label(
        RichText::new("可在「帮助目录」放 .json 自定义条目，.helpignore 可按标题忽略")
            .size(theme::FONT_CAPTION)
            .color(p.text_faint),
    );
    widgets::v_gap(ui);

    let query = app.help_query.clone();
    let hits: Vec<bcl_kernel::help::HelpEntry> = if query.trim().is_empty() {
        app.help_entries.clone()
    } else {
        bcl_kernel::help::search(&app.help_entries, &query, 0.08, 20)
            .into_iter()
            .cloned()
            .collect()
    };

    let mut to_open: Option<bcl_kernel::help::HelpEntry> = None;
    let page_bg = app.page_bg(p);
    widgets::page_scroll(ui, page_bg, |ui| {
        // 子标签切换：内容从 12px 留白处收拢入场，与下载页的页面转场同一手感。
        let enter = widgets::motion_value(
            ui,
            ui.scope_id().with(("other-tab-enter", "help-list")),
            true,
            false,
        );
        ui.add_space(theme::SPACE_12 * (1.0 - enter));
        if hits.is_empty() {
            widgets::card(ui, p, |ui| {
                widgets::empty_state(ui, p, "没有匹配的帮助条目");
            });
            return;
        }
        let cats = bcl_kernel::help::categories(&hits);
        for cat in cats {
            widgets::card_titled(ui, p, &cat, |ui| {
                let in_cat: Vec<&bcl_kernel::help::HelpEntry> = hits
                    .iter()
                    .filter(|e| e.categories.contains(&cat))
                    .collect();
                for e in in_cat {
                    ui.horizontal(|ui| {
                        // 左侧文字必须先限宽，否则长标题/描述会伸到右侧按钮下面
                        let text_w = (ui.available_width() - 84.0).max(60.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(text_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&e.title)
                                        .size(theme::FONT_CAPTION)
                                        .color(p.text),
                                )
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(util::truncate(&e.description, 70))
                                        .size(theme::FONT_CAPTION)
                                        .color(p.text_faint),
                                )
                                .truncate(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::ghost_button(ui, p, "查看").clicked() {
                                to_open = Some(e.clone());
                            }
                        });
                    });
                    ui.add_space(theme::SPACE_4);
                }
            });
            ui.add_space(theme::SPACE_8);
        }
    });
    if let Some(e) = to_open {
        app.help_open = Some(e);
    }
}

fn about_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let page_bg = app.page_bg(p);
    widgets::page_scroll(ui, page_bg, |ui| {
        let enter = widgets::motion_value(
            ui,
            ui.scope_id().with(("other-tab-enter", "about")),
            true,
            false,
        );
        ui.add_space(theme::SPACE_12 * (1.0 - enter));
        widgets::card_titled(ui, p, "关于", |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("BCL")
                        .size(theme::FONT_DISPLAY)
                        .strong()
                        .color(p.primary),
                );
                ui.add_space(theme::SPACE_4);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("BaoCraft Lanncher")
                            .size(theme::FONT_CAPTION)
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(format!("版本 {}", bcl_kernel::VERSION))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_faint),
                    );
                });
            });

            ui.add_space(theme::SPACE_8);
            ui.label(
                    RichText::new(
                        "一个用 Rust 重写的跨平台 Minecraft 启动器，参考 PCL（Plain Craft Launcher）的\
                         设计与交互。核心库与界面分离，目标平台：Windows / Linux / macOS / Android / iOS。",
                    )
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
                );

            ui.add_space(theme::SPACE_8);
            ui.horizontal(|ui| {
                if widgets::ghost_button(ui, p, "PCL 项目").clicked() {
                    let _ = util::open_url("https://github.com/Meloong-Git/PCL");
                }
                if widgets::ghost_button(ui, p, "Minecraft 官网").clicked() {
                    let _ = util::open_url("https://www.minecraft.net/");
                }
            });
        });

        widgets::v_gap(ui);

        widgets::card_titled(ui, p, "运行环境", |ui| {
            widgets::kv_row(
                ui,
                p,
                "操作系统",
                &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            );
            widgets::kv_row(ui, p, "Minecraft 平台", bcl_kernel::paths::os_name());
            widgets::kv_row(ui, p, "架构标识", bcl_kernel::paths::os_arch());
            widgets::kv_row(
                ui,
                p,
                "游戏目录",
                &bcl_kernel::paths::PATHS.game.to_string_lossy(),
            );
            widgets::kv_row(
                ui,
                p,
                "配置目录",
                &bcl_kernel::paths::PATHS.appdata.to_string_lossy(),
            );
        });

        widgets::v_gap(ui);

        widgets::card_titled(ui, p, "已检测的 Java", |ui| {
            if app.java_list.is_empty() {
                ui.label(
                    RichText::new("尚未检测到 Java，可在设置页重新扫描")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
                if widgets::ghost_button(ui, p, "开始扫描").clicked() {
                    app.refresh_java();
                }
            } else {
                for j in &app.java_list {
                    ui.horizontal(|ui| {
                        widgets::chip(ui, p, &format!("Java {}", j.major), p.primary);
                        ui.label(
                            RichText::new(j.display())
                                .size(theme::FONT_CAPTION)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(util::truncate(&j.path.to_string_lossy(), 60))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_faint),
                        );
                    });
                }
                ui.add_space(theme::SPACE_8);
                if widgets::ghost_button(ui, p, "重新扫描").clicked() {
                    app.refresh_java();
                }
            }
        });

        widgets::v_gap(ui);

        widgets::card_titled(ui, p, "反馈", |ui| {
            ui.label(
                RichText::new("提交问题前请附上日志，并先搜索是否已有相同 Issue")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
            );
            ui.add_space(theme::SPACE_8);
            ui.horizontal(|ui| {
                if widgets::ghost_button(ui, p, "GitHub Issues").clicked() {
                    let _ = util::open_url("https://github.com/JiuhanBB/BaoCraft-Lanncher/issues");
                }
                if widgets::ghost_button(ui, p, "打开日志目录").clicked() {
                    let _ = util::open_folder(&bcl_kernel::paths::PATHS.logs);
                }
                if widgets::ghost_button(ui, p, "复制系统诊断").clicked() {
                    let info = bcl_kernel::util::system_diagnostics().join("\n");
                    bcl_kernel::util::copy_to_clipboard(&info);
                    app.log("已输出系统诊断信息到日志");
                    for line in bcl_kernel::util::system_diagnostics() {
                        app.log(line);
                    }
                    app.hint_success("系统诊断已复制到剪贴板");
                }
            });
            ui.label(
                RichText::new("提示：上传 bcl-YYYY-MM-DD.log 而不是截图")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        });

        widgets::v_gap(ui);

        widgets::card_titled(ui, p, "路线图", |ui| {
            for (done, text) in [
                (true, "Windows / Linux 桌面端"),
                (true, "原版安装、启动、实例管理、Mod 管理、崩溃分析"),
                (true, "多源并发下载与断点续传"),
                (true, "macOS 双架构 CI 编译（aarch64 + x86_64）"),
                (true, "Android 核心库 CI 编译（aarch64）"),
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
                        // 用矢量对勾代替 "✓"：Windows 上该字符可能缺字形
                        theme::draw_icon(ui.painter(), rect, theme::Icon::Check, color);
                    } else {
                        ui.painter().circle_stroke(
                            rect.center(),
                            4.0,
                            egui::Stroke::new(1.2, color),
                        );
                    }
                    ui.label(
                        RichText::new(text)
                            .size(theme::FONT_CAPTION)
                            .color(p.text_dim),
                    );
                });
            }
        });

        widgets::v_gap(ui);

        widgets::card_titled(ui, p, "快捷键与提示", |ui| {
            for text in [
                "启动前请确认已在「设置 · 启动」里选好 Java",
                "版本显示「需补全」时，点「补全文件」会自动补齐缺失的 jar / 依赖 / 资源",
                "下载源选「自动」时会在官方与镜像之间竞速，谁快用谁",
            ] {
                ui.label(
                    RichText::new(format!("· {text}"))
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
            }
        });

        ui.add_space(theme::SPACE_24);
    });
}
