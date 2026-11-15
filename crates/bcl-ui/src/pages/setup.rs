//! 设置页 —— 对应 PCL 的 `PageSetupLeft` / `PageSetupLaunch` / `PageSetupUI` / `PageSetupSystem`。

use crate::app::{App, SetupTab};
use crate::theme::Palette;
use crate::widgets;
use bcl_core::util;
use egui::{RichText, Vec2};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.label(RichText::new("设置").size(24.0).strong().color(p.text));
    ui.add_space(2.0);
    ui.label(
        RichText::new(format!("配置文件：{}", app.settings.path().display()))
            .size(12.0)
            .color(p.text_dim),
    );
    ui.add_space(14.0);

    // 标签
    ui.horizontal(|ui| {
        for (tab, label) in [
            (SetupTab::Launch, "启动"),
            (SetupTab::Download, "下载"),
            (SetupTab::Interface, "界面"),
            (SetupTab::System, "系统"),
        ] {
            let selected = app.setup_tab == tab;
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
                        .min_size(Vec2::new(64.0, 28.0)),
                )
                .clicked()
            {
                app.setup_tab = tab;
            }
        }
    });
    ui.add_space(12.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match app.setup_tab {
            SetupTab::Launch => launch_tab(app, ui, p),
            SetupTab::Download => download_tab(app, ui, p),
            SetupTab::Interface => interface_tab(app, ui, p),
            SetupTab::System => system_tab(app, ui, p),
        });
}

/// PCL `ToolDownloadSpeed` 的非线性档位 → KB/s。
/// 0 不限；1~14 → 0.1~1.5 M/s；15~31 → 2~10 M/s；32~41 → 11~21 M/s；42 不限。
fn speed_draft_kb(draft: i64) -> i64 {
    match draft {
        0 | 42 => 0,
        1..=14 => 102 + (draft - 1) * 102,          // 0.1~1.4 M/s
        15..=31 => 2048 + (draft - 15) * 512,       // 2~10 M/s
        32..=41 => 11 * 1024 + (draft - 32) * 1024, // 11~20 M/s
        _ => 0,
    }
}

/// 把实际存储的 KB/s 反查到档位（UI 显示用）。
fn speed_kb_to_draft(kb: i64) -> i64 {
    if kb <= 0 {
        return 42;
    }
    for d in 1..=41 {
        if speed_draft_kb(d) == kb {
            return d;
        }
    }
    // 找不到精确档位就按 KB 就近取
    if kb <= 1428 {
        (kb * 10 / 102).clamp(1, 14)
    } else if kb <= 10 * 1024 {
        15 + (kb - 2048) / 512
    } else {
        (32 + (kb - 11 * 1024) / 1024).clamp(32, 41)
    }
}

// ---------------------------------------------------------------------------
// 启动
// ---------------------------------------------------------------------------

fn launch_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "Java", |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("已检测到").size(13.0).color(p.text_dim));
            ui.label(
                RichText::new(format!("{} 个", app.java_list.len()))
                    .size(13.0)
                    .color(p.text),
            );
            if app.java_scanning {
                ui.spinner();
            }
            if widgets::ghost_button(ui, p, "重新扫描").clicked() {
                app.refresh_java();
            }
        });

        ui.add_space(8.0);

        let mut selected_java = app.settings.get_string("LaunchArgumentJava");
        let current = if selected_java.is_empty() {
            "（自动选择）".to_string()
        } else {
            selected_java.clone()
        };
        egui::ComboBox::from_id_salt("global-java")
            .selected_text(RichText::new(current).size(12.5))
            .width(ui.available_width().min(460.0))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(selected_java.is_empty(), "（自动选择）")
                    .clicked()
                {
                    selected_java.clear();
                }
                for j in &app.java_list {
                    let label = format!("{} — {}", j.display(), j.path.display());
                    if ui
                        .selectable_label(selected_java == j.path.to_string_lossy(), label)
                        .clicked()
                    {
                        selected_java = j.path.to_string_lossy().to_string();
                    }
                }
            });
        app.settings.set("LaunchArgumentJava", selected_java);

        // N4：自动搜索开关（关闭后只用已持久化的列表，冷启动更快）
        let mut auto = app.settings.get_bool("SystemJavaAutoSearch");
        if widgets::toggle(ui, p, &mut auto, "启动时自动搜索 Java").changed() {
            app.settings.set("SystemJavaAutoSearch", auto);
            if !auto {
                app.hint("已关闭自动搜索：下次启动只检测当前列表里的 Java");
            }
        }

        if app.java_list.is_empty() {
            ui.add_space(6.0);
            ui.label(
                RichText::new("没有找到 Java。请安装 JDK，或在下方手动指定路径。")
                    .size(11.5)
                    .color(p.warning),
            );
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "微软登录", |ui| {
        ui.label(
            RichText::new(
                "微软登录需要一个 Azure 应用 ID（client_id）。在 Azure Portal 注册应用、\
                 平台选「移动和桌面应用」后填入下面的框即可。",
            )
            .size(12.0)
            .color(p.text_dim),
        );
        ui.add_space(6.0);
        let mut client = app.settings.get_string("LoginMsClientId");
        if widgets::text_input(ui, p, &mut client, "Azure 应用（客户端）ID", 360.0).changed()
        {
            app.settings.set("LoginMsClientId", client);
            let _ = app.settings.save();
        }
        let env_set = std::env::var("BCL_MS_CLIENT_ID").is_ok();
        ui.label(
            RichText::new(if env_set {
                "环境变量 BCL_MS_CLIENT_ID 已设置，它的优先级高于这里的值"
            } else if app.settings.get_string("LoginMsClientId").trim().is_empty() {
                "还没填：微软登录会提示需要 client_id"
            } else {
                "已配置，可以直接在启动页用微软账号登录"
            })
            .size(11.0)
            .color(p.text_faint),
        );
        if widgets::ghost_button(ui, p, "打开 Azure 应用注册页").clicked() {
            let _ = bcl_core::util::open_url(
                "https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade",
            );
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "CurseForge 搜索", |ui| {
        ui.label(
            RichText::new(
                "CurseForge 的模组/整合包搜索需要 API Key（PCL 开源版同样要求自行申请）。\
                 留空时会跳过 CurseForge 结果，Modrinth 不受影响。",
            )
            .size(12.0)
            .color(p.text_dim),
        );
        ui.add_space(6.0);
        let mut key = app.settings.get_string("CurseforgeApiKey");
        if widgets::text_input(ui, p, &mut key, "CurseForge API Key", 360.0).changed() {
            app.settings.set("CurseforgeApiKey", key);
            let _ = app.settings.save();
        }
        let env_set = std::env::var("CURSEFORGE_API_KEY").is_ok();
        ui.label(
            RichText::new(if env_set {
                "环境变量 CURSEFORGE_API_KEY 已设置，它的优先级高于这里的值"
            } else if app
                .settings
                .get_string("CurseforgeApiKey")
                .trim()
                .is_empty()
            {
                "还没填：CurseForge 结果不会出现在下载页"
            } else {
                "已配置，下载页会同时搜索 CurseForge 与 Modrinth"
            })
            .size(11.0)
            .color(p.text_faint),
        );
        if widgets::ghost_button(ui, p, "打开 CurseForge API 申请页").clicked() {
            let _ = bcl_core::util::open_url("https://console.curseforge.com/");
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "第三方登录", |ui| {
        ui.label(
            RichText::new("统一通行证（Nide8）/ Authlib-Injector（LittleSkin 等）")
                .size(12.0)
                .color(p.text_dim),
        );
        let mut kind = app.settings.get_string("LoginThirdKind");
        ui.horizontal(|ui| {
            for (v, label) in [("Nide", "统一通行证"), ("Auth", "Authlib-Injector")] {
                if ui
                    .radio_value(&mut kind, v.to_string(), RichText::new(label).size(12.0))
                    .changed()
                {
                    app.settings.set("LoginThirdKind", kind.clone());
                }
            }
        });
        ui.add_space(4.0);
        let mut server = app.settings.get_string("LoginThirdServer");
        ui.label(RichText::new("认证服务器地址").size(12.0).color(p.text_dim));
        if widgets::text_input(
            ui,
            p,
            &mut server,
            "https://littleskin.cn/api/yggdrasil",
            400.0,
        )
        .changed()
        {
            app.settings.set("LoginThirdServer", server);
        }
        ui.horizontal(|ui| {
            for (name, url) in bcl_core::yggdrasil::PRESETS {
                if widgets::text_button(ui, p, name).clicked() {
                    app.settings.set("LoginThirdKind", "Auth".to_string());
                    app.settings.set("LoginThirdServer", url.to_string());
                }
            }
        });
        ui.add_space(4.0);
        let mut name = app.settings.get_string("LoginThirdName");
        ui.label(RichText::new("账号").size(12.0).color(p.text_dim));
        if widgets::text_input(ui, p, &mut name, "邮箱 / 用户名", 260.0).changed() {
            app.settings.set("LoginThirdName", name);
        }
        let mut pass = app.settings.get_string("LoginThirdPass");
        ui.label(RichText::new("密码").size(12.0).color(p.text_dim));
        if widgets::text_input(ui, p, &mut pass, "密码", 260.0).changed() {
            app.settings.set("LoginThirdPass", pass);
        }
        ui.add_space(8.0);
        ui.add_space(10.0);
        let mut skin_name = app.settings.get_string("LaunchSkinName");
        ui.label(
            RichText::new("正版皮肤玩家名（皮肤模型选「正版皮肤」时使用）")
                .size(12.5)
                .color(p.text_dim),
        );
        if widgets::text_input(ui, p, &mut skin_name, "例如 Notch", 220.0).changed() {
            app.settings.set("LaunchSkinName", skin_name);
        }
        ui.label(RichText::new("离线皮肤模型").size(12.5).color(p.text_dim));
        let mut skin_type = app.settings.get_i64("LaunchSkinType").clamp(0, 2);
        ui.horizontal(|ui| {
            for (v, label) in [(0i64, "默认"), (1, "Steve"), (2, "Alex"), (3, "正版皮肤")] {
                if ui
                    .radio_value(&mut skin_type, v, RichText::new(label).size(12.0))
                    .changed()
                {
                    app.settings.set("LaunchSkinType", skin_type);
                    app.apply_skin_identity();
                }
            }
        });
        ui.add_space(8.0);
        // 离线账号的本地皮肤：拖入 PNG 或手填路径，由 skin_server 起本机
        // Yggdrasil 服务让游戏内也能显示导入的皮肤。
        ui.label(
            RichText::new("离线账号本地皮肤（64×64 / 128×128 PNG）")
                .size(12.5)
                .color(p.text_dim),
        );
        let mut local_skin = app.settings.get_string("LaunchLocalSkin");
        if widgets::text_input(
            ui,
            p,
            &mut local_skin,
            "皮肤 PNG 路径（或把 PNG 拖进窗口）",
            320.0,
        )
        .changed()
        {
            if local_skin.trim().is_empty() {
                app.settings.set("LaunchLocalSkin", String::new());
                let _ = app.settings.save();
            } else {
                app.set_local_skin(std::path::PathBuf::from(&local_skin));
            }
        }
        if !local_skin.is_empty() && widgets::ghost_button(ui, p, "清除本地皮肤").clicked() {
            app.settings.set("LaunchLocalSkin", String::new());
            let _ = app.settings.save();
            app.hint("已清除本地皮肤");
        }
        ui.label(
            RichText::new("首次使用会自动下载 authlib-injector 组件；与第三方登录互斥")
                .size(11.0)
                .color(p.text_faint),
        );
        ui.add_space(8.0);
        if widgets::primary_button(ui, p, "登录并切换账号").clicked() {
            app.login_third();
        }
        ui.label(
            RichText::new(
                "Authlib-Injector 需要把 authlib-injector.jar 放到配置目录；Nide8 需要 nide8auth.jar",
            )
            .size(11.0)
            .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "高级启动兼容选项", |ui| {
        for (key, label, hint) in [
            (
                "LaunchAdvanceDisableJLW",
                "禁用 Java Launch Wrapper",
                "修复 Java 18 及以下中文路径启动失败；使用自定义 javaagent 时自动禁用",
            ),
            (
                "LaunchAdvanceDisableLUA",
                "禁用 LWJGL Unsafe Agent",
                "修复 LWJGL 3.4.1 性能问题（需把 LwjglUnsafeAgent.jar 放到配置目录）",
            ),
            (
                "LaunchAdvanceGraphicCard",
                "自动设置高性能 GPU",
                "在 Windows 显卡设置里把启动器与 Java 设为高性能",
            ),
        ] {
            let mut v = app.settings.get_bool(key);
            if widgets::toggle(ui, p, &mut v, label).changed() {
                app.settings.set(key, v);
            }
            ui.label(RichText::new(hint).size(11.0).color(p.text_faint));
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "游戏目录", |ui| {
        ui.label(
            RichText::new("管理多个 .minecraft 文件夹；切换后需重启启动器生效")
                .size(12.0)
                .color(p.text_dim),
        );
        ui.add_space(6.0);
        let mut list = bcl_core::folders::FolderList::load(&bcl_core::paths::PATHS.appdata);
        let current = bcl_core::paths::PATHS.game.clone();
        let all = list.all(&current);
        let mut remove: Option<String> = None;
        let mut select: Option<std::path::PathBuf> = None;
        for folder in &all {
            let s = folder.to_string_lossy().to_string();
            let is_current = *folder == current;
            ui.horizontal(|ui| {
                let marker = if list.selected == s { "●" } else { "○" };
                ui.label(RichText::new(marker).size(12.0).color(p.primary));
                ui.label(
                    RichText::new(util::truncate(&s, 46))
                        .size(11.5)
                        .color(p.text),
                );
                if is_current {
                    ui.label(RichText::new("当前").size(10.5).color(p.success));
                } else if widgets::text_button(ui, p, "切换").clicked() {
                    select = Some(folder.clone());
                }
                if !is_current && widgets::text_button(ui, p, "移除").clicked() {
                    remove = Some(s.clone());
                }
            });
        }
        if let Some(path) = remove {
            list.remove(&path);
        }
        if let Some(path) = select {
            list.select(&path);
            app.hint("已切换游戏目录，重启启动器后生效");
        }
        if list.save(&bcl_core::paths::PATHS.appdata).is_err() {
            app.hint_error("保存目录列表失败");
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "添加当前路径的父目录").clicked() {
                if let Some(parent) = current.parent() {
                    if list.add(parent) {
                        app.hint("已添加目录");
                    }
                }
            }
            if widgets::ghost_button(ui, p, "打开游戏目录").clicked() {
                let _ = util::open_folder(&current);
            }
        });
        ui.label(
            RichText::new("也可直接编辑 game-folders.json 添加任意路径")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "版本隔离", |ui| {
        ui.label(
            RichText::new("决定存档 / Mod / 资源包放在版本目录还是共享游戏目录")
                .size(12.0)
                .color(p.text_dim),
        );
        let mut mode = app.settings.get_i64("LaunchArgumentIndieV2").clamp(0, 4);
        egui::ComboBox::from_id_salt("indie-mode")
            .selected_text(
                RichText::new(match mode {
                    0 => "关闭（全部共享）",
                    1 => "仅隔离可装 Mod 的版本",
                    2 => "仅隔离非正式版",
                    3 => "隔离非正式版与可装 Mod 的版本",
                    _ => "隔离所有版本（推荐）",
                })
                .size(12.5),
            )
            .width(320.0)
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "关闭（全部共享）"),
                    (1, "仅隔离可装 Mod 的版本"),
                    (2, "仅隔离非正式版"),
                    (3, "隔离非正式版与可装 Mod 的版本"),
                    (4, "隔离所有版本（推荐）"),
                ] {
                    if ui
                        .selectable_label(mode == v, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        mode = v;
                        app.settings.set("LaunchArgumentIndieV2", mode);
                    }
                }
            });
        ui.label(
            RichText::new("可在「版本 → 概览 → 版本独立设置」里对单个版本覆盖")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "窗口与进程", |ui| {
        let mut wtype = app.settings.get_i64("LaunchArgumentWindowType").clamp(0, 4);
        ui.label(RichText::new("窗口模式").size(12.5).color(p.text_dim));
        egui::ComboBox::from_id_salt("window-type")
            .selected_text(
                RichText::new(match wtype {
                    0 => "全屏",
                    2 => "与启动器一致",
                    3 => "自定义尺寸",
                    4 => "最大化",
                    _ => "默认",
                })
                .size(12.5),
            )
            .width(200.0)
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "全屏"),
                    (1, "默认"),
                    (2, "与启动器一致"),
                    (3, "自定义尺寸"),
                    (4, "最大化"),
                ] {
                    if ui
                        .selectable_label(wtype == v, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        wtype = v;
                        app.settings.set("LaunchArgumentWindowType", wtype);
                    }
                }
            });

        ui.add_space(6.0);
        let mut visible = app.settings.get_i64("LaunchArgumentVisible").clamp(0, 5);
        ui.label(RichText::new("启动游戏后").size(12.5).color(p.text_dim));
        egui::ComboBox::from_id_salt("launcher-visible")
            .selected_text(
                RichText::new(match visible {
                    0 => "立即关闭启动器",
                    2 => "隐藏，退出后关闭",
                    3 => "隐藏，退出后重开",
                    4 => "最小化",
                    _ => "保持不变",
                })
                .size(12.5),
            )
            .width(200.0)
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (0i64, "立即关闭启动器"),
                    (2, "隐藏，退出后关闭"),
                    (3, "隐藏，退出后重开"),
                    (4, "最小化"),
                    (5, "保持不变"),
                ] {
                    if ui
                        .selectable_label(visible == v, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        visible = v;
                        app.settings.set("LaunchArgumentVisible", visible);
                    }
                }
            });

        ui.add_space(6.0);
        let mut priority = app.settings.get_i64("LaunchArgumentPriority").clamp(0, 2);
        ui.horizontal(|ui| {
            ui.label(RichText::new("进程优先级").size(12.5).color(p.text_dim));
            for (v, label) in [(0i64, "高"), (1, "中"), (2, "低")] {
                if ui
                    .radio_value(&mut priority, v, RichText::new(label).size(12.0))
                    .changed()
                {
                    app.settings.set("LaunchArgumentPriority", priority);
                }
            }
        });

        ui.add_space(6.0);
        let mut title = app.settings.get_string("LaunchArgumentTitle");
        ui.label(RichText::new("游戏窗口标题").size(12.5).color(p.text_dim));
        if widgets::text_input(ui, p, &mut title, "留空则不修改", 320.0).changed() {
            app.settings.set("LaunchArgumentTitle", title);
        }
        // 启动前/后自定义命令（PCL LaunchAdvanceRun / RunAfter）
        let mut before = app.settings.get_string("LaunchArgumentRunCommand");
        ui.add_space(6.0);
        ui.label(
            RichText::new("启动前命令（在版本命令之前执行）")
                .size(12.5)
                .color(p.text_dim),
        );
        if widgets::text_input(ui, p, &mut before, "留空则不执行", 460.0).changed() {
            app.settings.set("LaunchArgumentRunCommand", before.clone());
        }
        let mut wait = app.settings.get_bool("LaunchAdvanceRunWait");
        if widgets::toggle(ui, p, &mut wait, "等待启动前命令执行完毕").changed() {
            app.settings.set("LaunchAdvanceRunWait", wait);
        }
        let mut after = app.settings.get_string("LaunchArgumentRunCommandAfter");
        ui.add_space(6.0);
        ui.label(RichText::new("启动后命令").size(12.5).color(p.text_dim));
        if widgets::text_input(ui, p, &mut after, "留空则不执行", 460.0).changed() {
            app.settings.set("LaunchArgumentRunCommandAfter", after);
        }

        let mut info = app.settings.get_string("LaunchArgumentInfo");
        ui.label(RichText::new("自定义信息").size(12.5).color(p.text_dim));
        if widgets::text_input(ui, p, &mut info, "支持 {version} 等标记", 320.0).changed() {
            app.settings.set("LaunchArgumentInfo", info);
        }
        ui.label(
            RichText::new("标题与信息支持 {version} {name} {java} {setup:KEY} 等 PCL 标记")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "启动参数", |ui| {
        let mut gc_enabled = app.settings.get_bool("LaunchArgumentEnableGC");
        if widgets::toggle(ui, p, &mut gc_enabled, "启用 GC 优化参数").changed() {
            app.settings.set("LaunchArgumentEnableGC", gc_enabled);
        }

        ui.add_space(6.0);
        ui.label(RichText::new("GC 策略").size(12.5).color(p.text_dim));
        let mut strategy = app.settings.get_i64("LaunchAdvanceGC").clamp(0, 4);
        egui::ComboBox::from_id_salt("gc-strategy")
            .selected_text(
                RichText::new(bcl_core::launch::GcStrategy::from_i64(strategy).label()).size(12.5),
            )
            .width(240.0)
            .show_ui(ui, |ui| {
                for value in 0..=4i64 {
                    let label = bcl_core::launch::GcStrategy::from_i64(value).label();
                    if ui
                        .selectable_label(strategy == value, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        strategy = value;
                        app.settings.set("LaunchAdvanceGC", strategy);
                    }
                }
            });
        ui.label(
            RichText::new("ZGC 需 Java 15+，分代 ZGC 需 Java 21+；老版本会自动降级到调优 G1GC")
                .size(11.0)
                .color(p.text_faint),
        );

        ui.add_space(8.0);
        ui.label(
            RichText::new("自定义 JVM 参数")
                .size(12.5)
                .color(p.text_faint),
        );
        let mut jvm = app.settings.get_string("LaunchArgumentJvm");
        if widgets::text_input(ui, p, &mut jvm, "-XX:+UseZGC …", 460.0).changed() {
            app.settings.set("LaunchArgumentJvm", jvm);
        }

        ui.add_space(8.0);
        ui.label(
            RichText::new("自定义游戏参数")
                .size(12.5)
                .color(p.text_faint),
        );
        let mut game = app.settings.get_string("LaunchArgumentGame");
        if widgets::text_input(ui, p, &mut game, "--fullscreen …", 460.0).changed() {
            app.settings.set("LaunchArgumentGame", game);
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "登录", |ui| {
        let mut name = app.settings.get_string("LoginLegacyName");
        ui.label(RichText::new("离线用户名").size(12.5).color(p.text_faint));
        if widgets::text_input(ui, p, &mut name, "Steve", 220.0).changed() {
            app.settings.set("LoginLegacyName", name.clone());
            app.login_name = name;
        }

        ui.add_space(8.0);
        let client_id = std::env::var("BCL_MS_CLIENT_ID").unwrap_or_default();
        if client_id.is_empty() {
            ui.label(
                RichText::new(
                    "微软登录需要 Azure 应用 Client ID：设置环境变量 BCL_MS_CLIENT_ID 后重启。",
                )
                .size(11.5)
                .color(p.warning),
            );
        } else {
            ui.label(
                RichText::new("已配置 Client ID，可在启动页切换微软账号。")
                    .size(11.5)
                    .color(p.success),
            );
        }
    });
}

// ---------------------------------------------------------------------------
// 下载
// ---------------------------------------------------------------------------

fn download_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "下载源", |ui| {
        let mut source = app.settings.get_string("DownloadSource");
        ui.horizontal(|ui| {
            for (value, label) in [
                ("auto", "自动（官方 + 镜像）"),
                ("official", "仅官方"),
                ("mirror", "仅镜像"),
            ] {
                if ui
                    .radio_value(
                        &mut source,
                        value.to_string(),
                        RichText::new(label).size(13.0),
                    )
                    .changed()
                {
                    app.settings.set("DownloadSource", source.clone());
                }
            }
        });

        ui.add_space(10.0);
        ui.label(RichText::new("版本列表源").size(12.5).color(p.text_dim));
        let mut manifest_source = app.settings.get_i64("ToolDownloadVersion").clamp(0, 2);
        ui.horizontal(|ui| {
            for (value, label) in [(0i64, "镜像优先"), (1, "官方优先（自动）"), (2, "仅官方")]
            {
                if ui
                    .radio_value(&mut manifest_source, value, RichText::new(label).size(12.5))
                    .changed()
                {
                    app.settings.set("ToolDownloadVersion", manifest_source);
                }
            }
        });
        ui.label(
            RichText::new("镜像站常缺刚发布的版本，新版本装不上时改成「仅官方」")
                .size(11.0)
                .color(p.text_faint),
        );

        ui.add_space(8.0);
        ui.label(RichText::new("镜像地址").size(12.5).color(p.text_faint));
        let mut mirror = app.settings.get_string("DownloadSourceMirror");
        if widgets::text_input(ui, p, &mut mirror, "bmclapi", 320.0).changed() {
            app.settings.set("DownloadSourceMirror", mirror);
        }
    });

    ui.add_space(12.0);

    // 多游戏目录（PCL 的 LaunchFolders）：其它 .minecraft 只作为复用来源，
    // 命中相同相对路径 + SHA1 的文件时直接复制，不再重复下载。
    widgets::card_titled(ui, p, "复用目录", |ui| {
        ui.label(
            RichText::new("其它 .minecraft 目录（用于复用已下载的库与资源）")
                .size(12.5)
                .color(p.text_dim),
        );
        let mut folders: Vec<String> = app
            .settings
            .get("LaunchFolders")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut remove: Option<usize> = None;
        for (i, folder) in folders.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(folder).size(11.5).color(p.text_faint));
                if widgets::text_button(ui, p, "移除").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            folders.remove(i);
            app.settings.set("LaunchFolders", folders.clone());
        }
        if widgets::ghost_button(ui, p, "添加当前目录的父级").clicked() {
            if let Some(parent) = bcl_core::paths::PATHS.game.parent() {
                let p = parent.to_string_lossy().to_string();
                if !folders.contains(&p) {
                    folders.push(p);
                    app.settings.set("LaunchFolders", folders.clone());
                }
            }
        }
        ui.add_space(4.0);
        // C6：文件名译名格式 / Mod 显示样式
        let mut name_style = app.settings.get_i64("ToolDownloadTranslateV2").clamp(0, 4);
        ui.label(RichText::new("资源文件名格式").size(12.5).color(p.text_dim));
        egui::ComboBox::from_id_salt("resource-name-style")
            .selected_text(
                RichText::new(bcl_core::resources::format_resource_name(
                    "原名", "译名", name_style,
                ))
                .size(12.5),
            )
            .width(220.0)
            .show_ui(ui, |ui| {
                for v in 0..=4i64 {
                    let label = bcl_core::resources::format_resource_name("原名", "译名", v);
                    if ui
                        .selectable_label(name_style == v, RichText::new(label).size(12.5))
                        .clicked()
                    {
                        name_style = v;
                        app.settings.set("ToolDownloadTranslateV2", name_style);
                    }
                }
            });
        ui.add_space(6.0);
        let mut mod_style = app.settings.get_i64("ToolModLocalNameStyle").clamp(0, 1);
        ui.label(RichText::new("Mod 显示样式").size(12.5).color(p.text_dim));
        ui.horizontal(|ui| {
            for (v, label) in [(0i64, "译名优先"), (1, "文件名优先")] {
                if ui
                    .radio_value(&mut mod_style, v, RichText::new(label).size(12.0))
                    .changed()
                {
                    app.settings.set("ToolModLocalNameStyle", mod_style);
                }
            }
        });
        ui.add_space(6.0);
        let mut cert = app.settings.get_bool("ToolDownloadCert");
        if widgets::toggle(ui, p, &mut cert, "验证 SSL 证书（正版登录）").changed() {
            app.settings.set("ToolDownloadCert", cert);
        }
        ui.label(
            RichText::new("默认关闭以规避部分网络环境的证书问题；关闭后请自行确认来源可信")
                .size(11.0)
                .color(p.text_faint),
        );
        ui.add_space(6.0);
        let mut reuse = app.settings.get_bool("DownloadReuseFiles");
        if widgets::toggle(ui, p, &mut reuse, "启用跨目录复用").changed() {
            app.settings.set("DownloadReuseFiles", reuse);
        }
        ui.label(
            RichText::new("提示：也可直接编辑设置文件里的 LaunchFolders 数组添加任意路径")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "并发与重试", |ui| {
        let mut threads = app.settings.get_i64("DownloadThread");
        ui.horizontal(|ui| {
            ui.label(RichText::new("最大并发文件数").size(13.0).color(p.text_dim));
            if ui
                .add(
                    egui::Slider::new(&mut threads, 1..=128).clamping(egui::SliderClamping::Always),
                )
                .changed()
            {
                app.settings.set("DownloadThread", threads);
            }
        });

        let mut per_file = app.settings.get_i64("DownloadThreadPerFile");
        ui.horizontal(|ui| {
            ui.label(RichText::new("单文件分片数").size(13.0).color(p.text_dim));
            if ui
                .add(
                    egui::Slider::new(&mut per_file, 1..=16).clamping(egui::SliderClamping::Always),
                )
                .changed()
            {
                app.settings.set("DownloadThreadPerFile", per_file);
            }
        });

        let mut retry = app.settings.get_i64("DownloadRetry");
        ui.horizontal(|ui| {
            ui.label(RichText::new("失败重试次数").size(13.0).color(p.text_dim));
            if ui
                .add(egui::Slider::new(&mut retry, 1..=10).clamping(egui::SliderClamping::Always))
                .changed()
            {
                app.settings.set("DownloadRetry", retry);
            }
        });

        ui.add_space(8.0);
        // 限速：和 PCL 的 ToolDownloadSpeed 一样用非线性档位，
        // 低档细、高档粗，最后 1 档 = 不限速。
        let mut speed_draft = speed_kb_to_draft(app.settings.get_i64("DownloadSpeedLimit"));
        let speed_label = if speed_draft_kb(speed_draft) == 0 {
            "不限速".to_string()
        } else {
            format!(
                "{} / s",
                bcl_core::util::format_bytes((speed_draft_kb(speed_draft).max(0) as u64) * 1024)
            )
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("下载限速").size(13.0).color(p.text_dim));
            ui.label(RichText::new(&speed_label).size(12.5).color(p.primary));
        });
        if ui
            .add(egui::Slider::new(&mut speed_draft, 0..=42).clamping(egui::SliderClamping::Always))
            .changed()
        {
            // 存实际 KB/s，DownloadOptions::from_settings 直接消费
            app.settings
                .set("DownloadSpeedLimit", speed_draft_kb(speed_draft));
        }
        ui.label(
            RichText::new("0 = 不限速；所有并发连接共享这一总额度")
                .size(11.0)
                .color(p.text_faint),
        );
        ui.add_space(6.0);

        let mut verify = app.settings.get_bool("DownloadCheckFile");
        if widgets::toggle(ui, p, &mut verify, "下载后校验 SHA1").changed() {
            app.settings.set("DownloadCheckFile", verify);
        }

        let mut reuse = app.settings.get_bool("DownloadReuseFiles");
        if widgets::toggle(ui, p, &mut reuse, "复用本机已有的相同文件").changed() {
            app.settings.set("DownloadReuseFiles", reuse);
        }
    });
}

// ---------------------------------------------------------------------------
// 界面
// ---------------------------------------------------------------------------

fn interface_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "自定义主页", |ui| {
        let mut htype = app.settings.get_i64("UiCustomType").clamp(0, 3);
        ui.label(RichText::new("主页类型").size(12.5).color(p.text_dim));
        ui.horizontal(|ui| {
            for (v, label) in [(0i64, "仪表盘"), (1, "本地 JSON"), (2, "联网"), (3, "预设")]
            {
                if ui
                    .radio_value(&mut htype, v, RichText::new(label).size(12.0))
                    .changed()
                {
                    app.settings.set("UiCustomType", htype);
                    app.home_page = match htype {
                        1 => bcl_core::homepage::HomePage::load_local(
                            &bcl_core::paths::PATHS.appdata,
                        ),
                        3 => Some(bcl_core::homepage::HomePage::preset(&app.home_preset)),
                        _ => None,
                    };
                }
            }
        });
        if htype == 3 {
            ui.add_space(4.0);
            let mut preset = app.home_preset.clone();
            egui::ComboBox::from_id_salt("home-preset")
                .selected_text(RichText::new(&preset).size(12.5))
                .width(200.0)
                .show_ui(ui, |ui| {
                    for (id, name) in bcl_core::homepage::HomePage::PRESETS {
                        if ui
                            .selectable_label(preset == *id, RichText::new(*name).size(12.5))
                            .clicked()
                        {
                            preset = id.to_string();
                        }
                    }
                });
            if preset != app.home_preset {
                app.home_preset = preset.clone();
                app.settings.set("UiCustomPreset", preset.clone());
                app.home_page = Some(bcl_core::homepage::HomePage::preset(&preset));
            }
        }
        if htype == 1 {
            ui.label(
                RichText::new(format!(
                    "编辑 {} 后点刷新；支持卡片、按钮与事件",
                    bcl_core::homepage::HomePage::path(&bcl_core::paths::PATHS.appdata).display()
                ))
                .size(11.0)
                .color(p.text_faint),
            );
            if widgets::ghost_button(ui, p, "打开主页目录").clicked() {
                let _ = bcl_core::util::open_folder(&bcl_core::paths::PATHS.appdata);
            }
        }
        if htype == 2 {
            let mut url = app.settings.get_string("UiCustomNet");
            if widgets::text_input(ui, p, &mut url, "联网主页 JSON 地址", 360.0).changed() {
                app.settings.set("UiCustomNet", url);
            }
        }
        let mut exempt = app.settings.get_bool("HintCustomCommand");
        if widgets::toggle(ui, p, &mut exempt, "危险事件不再确认").changed() {
            app.settings.set("HintCustomCommand", exempt);
            app.home_confirm_exempt = exempt;
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "背景音乐", |ui| {
        let mut enabled = app.settings.get_bool("UiMusic");
        if widgets::toggle(ui, p, &mut enabled, "启用背景音乐").changed() {
            app.settings.set("UiMusic", enabled);
            if !enabled {
                app.music.stop();
            }
        }
        ui.add_space(4.0);
        let mut auto = app.settings.get_bool("UiMusicAuto");
        if widgets::toggle(ui, p, &mut auto, "打开启动器自动播放").changed() {
            app.settings.set("UiMusicAuto", auto);
        }
        let mut random = app.settings.get_bool("UiMusicRandom");
        if widgets::toggle(ui, p, &mut random, "随机播放").changed() {
            app.settings.set("UiMusicRandom", random);
            app.music.shuffle = random;
        }
        let mut start = app.settings.get_bool("UiMusicStart");
        if widgets::toggle(ui, p, &mut start, "游戏启动后播放、退出后暂停").changed() {
            app.settings.set("UiMusicStart", start);
            if start {
                app.settings.set("UiMusicStop", false);
            }
        }
        let mut stop = app.settings.get_bool("UiMusicStop");
        if widgets::toggle(ui, p, &mut stop, "游戏启动后暂停、退出后播放").changed() {
            app.settings.set("UiMusicStop", stop);
            if stop {
                app.settings.set("UiMusicStart", false);
            }
        }
        app.music.start_with_game = app.settings.get_bool("UiMusicStart");
        app.music.stop_with_game = app.settings.get_bool("UiMusicStop");
        ui.add_space(6.0);
        let mut vol = app.settings.get_i64("UiMusicVolume").clamp(0, 1000);
        if ui
            .add(egui::Slider::new(&mut vol, 0..=1000).clamping(egui::SliderClamping::Always))
            .changed()
        {
            app.settings.set("UiMusicVolume", vol);
            app.music.volume = (vol / 10) as u8;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "刷新列表").clicked() {
                app.music.reload(&bcl_core::paths::PATHS.appdata);
                app.hint(format!("找到 {} 首曲目", app.music.all.len()));
            }
            if widgets::ghost_button(ui, p, "打开音乐目录").clicked() {
                let dir = bcl_core::paths::PATHS.appdata.join("Musics");
                std::fs::create_dir_all(&dir).ok();
                let _ = bcl_core::util::open_folder(&dir);
            }
            if widgets::ghost_button(ui, p, "下一曲").clicked() {
                app.music.play_next();
            }
        });
        ui.label(
            RichText::new(format!(
                "把 wav/mp3/flac/ogg/m4a 放到 Musics/ 目录；调用系统播放器（{}）",
                bcl_core::music::available_player()
                    .map(|(p, _)| p)
                    .unwrap_or("未找到")
            ))
            .size(11.0)
            .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "标题栏与窗口", |ui| {
        let mut logo_type = app.settings.get_i64("UiLogoType").clamp(0, 3);
        ui.label(RichText::new("标题栏样式").size(12.5).color(p.text_dim));
        ui.horizontal(|ui| {
            for (v, label) in [(0i64, "无"), (1, "默认"), (2, "文本"), (3, "图片")] {
                if ui
                    .radio_value(&mut logo_type, v, RichText::new(label).size(12.0))
                    .changed()
                {
                    app.settings.set("UiLogoType", logo_type);
                }
            }
        });
        if logo_type == 2 {
            let mut text = app.settings.get_string("UiLogoText");
            if widgets::text_input(ui, p, &mut text, "标题栏文本（最长 100 字）", 320.0).changed()
            {
                text.truncate(100);
                app.settings.set("UiLogoText", text);
            }
        }
        if logo_type == 3 {
            ui.label(
                RichText::new(format!(
                    "把图片放到 {}，重启后生效",
                    bcl_core::paths::PATHS.appdata.join("Logo.png").display()
                ))
                .size(11.0)
                .color(p.text_faint),
            );
        }
        let mut left = app.settings.get_bool("UiLogoLeft");
        if widgets::toggle(ui, p, &mut left, "标题栏居左").changed() {
            app.settings.set("UiLogoLeft", left);
        }
        ui.add_space(6.0);
        let mut opacity = app
            .settings
            .get_i64("UiLauncherTransparent")
            .clamp(400, 1000);
        ui.horizontal(|ui| {
            ui.label(RichText::new("窗口不透明度").size(12.5).color(p.text_dim));
            ui.add(
                egui::Slider::new(&mut opacity, 400..=1000).clamping(egui::SliderClamping::Always),
            );
        });
        if ui
            .add(egui::Slider::new(&mut opacity, 400..=1000).clamping(egui::SliderClamping::Always))
            .changed()
        {
            app.settings.set("UiLauncherTransparent", opacity);
        }
        let mut colorful = app.settings.get_bool("UiBackgroundColorful");
        if widgets::toggle(ui, p, &mut colorful, "彩色渐变背景").changed() {
            app.settings.set("UiBackgroundColorful", colorful);
        }
        ui.add_space(6.0);
        let mut bg_opacity = app.settings.get_i64("UiBackgroundOpacity").clamp(0, 1000);
        if ui
            .add(
                egui::Slider::new(&mut bg_opacity, 0..=1000).clamping(egui::SliderClamping::Always),
            )
            .changed()
        {
            app.settings.set("UiBackgroundOpacity", bg_opacity);
        }
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "打开图片目录").clicked() {
                let dir = bcl_core::paths::PATHS.appdata.join("Pictures");
                std::fs::create_dir_all(&dir).ok();
                let _ = bcl_core::util::open_folder(&dir);
            }
            if widgets::ghost_button(ui, p, "清除背景").clicked() {
                app.background_texture = None;
                app.hint("背景图已清除（重启后不再自动加载）");
            }
        });
        ui.label(
            RichText::new("把 png/jpg/webp 放到 Pictures/，每次启动随机选一张，重启生效")
                .size(11.0)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "功能隐藏", |ui| {
        ui.label(
            RichText::new("隐藏不用的页面；按 F12 可临时全部显示")
                .size(12.0)
                .color(p.text_dim),
        );
        for (key, label) in [
            ("UiHiddenPageDownload", "下载页"),
            ("UiHiddenPageLink", "服务器页"),
            ("UiHiddenPageSetup", "设置页"),
            ("UiHiddenPageOther", "更多页"),
            ("UiHiddenFunctionSelect", "版本选择入口"),
        ] {
            let mut hidden = app.settings.get_bool(key);
            if widgets::toggle(ui, p, &mut hidden, label).changed() {
                app.settings.set(key, hidden);
            }
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "外观", |ui| {
        let mut dark = app.dark;
        if widgets::toggle(ui, p, &mut dark, "深色模式").changed() {
            app.dark = dark;
            app.settings.set("UiDarkMode", dark);
            crate::theme::install(ui.ctx(), dark);
        }

        ui.add_space(10.0);
        ui.label(RichText::new("主题色").size(13.0).color(p.text_dim));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let current = crate::theme::seed();
            for (name, hex) in crate::theme::SEEDS {
                let seed_color = crate::theme::parse_hex(hex).unwrap_or(p.primary);
                let selected = current.eq_ignore_ascii_case(hex);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(30.0, 30.0), egui::Sense::click());
                if selected {
                    widgets::squircle(ui.painter(), rect, 15.0, p.text);
                    widgets::squircle(ui.painter(), rect.shrink(2.5), 12.5, seed_color);
                } else {
                    widgets::squircle(ui.painter(), rect.shrink(1.0), 14.0, seed_color);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && !selected {
                    crate::theme::set_seed(hex);
                    app.settings.set("UiSeed", hex.to_string());
                    crate::theme::install(ui.ctx(), app.dark);
                }
                resp.on_hover_text(*name);
                ui.add_space(2.0);
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new("由种子色生成整套 Material You 色板（深浅色各一套）")
                .size(11.5)
                .color(p.text_faint),
        );
    });

    ui.add_space(12.0);

    widgets::card_titled(
        ui,
        p,
        "关于字体",
        |ui| match crate::theme::load_cjk_font() {
            Some((path, _)) => {
                ui.label(
                    RichText::new(format!("中文字体：{path}"))
                        .size(12.0)
                        .color(p.text_dim),
                );
            }
            None => {
                ui.label(
                    RichText::new(
                        "未找到中文字体，界面可能显示方块。可设置 BCL_FONT 指向字体文件。",
                    )
                    .size(12.0)
                    .color(p.warning),
                );
            }
        },
    );
}

// ---------------------------------------------------------------------------
// 系统
// ---------------------------------------------------------------------------

fn system_tab(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::card_titled(ui, p, "目录", |ui| {
        for (label, path) in [
            ("游戏目录", bcl_core::paths::PATHS.game.clone()),
            ("配置目录", bcl_core::paths::PATHS.appdata.clone()),
            ("临时目录", bcl_core::paths::PATHS.temp.clone()),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(13.0).color(p.text_dim));
                ui.label(
                    RichText::new(util::truncate(&path.to_string_lossy(), 60))
                        .size(12.0)
                        .color(p.text),
                );
                if ui
                    .add(
                        egui::Button::new(RichText::new("打开").size(11.5).color(p.primary))
                            .fill(p.primary_bg)
                            .corner_radius(crate::theme::RADIUS_SMALL),
                    )
                    .clicked()
                {
                    let _ = util::open_folder(&path);
                }
            });
        }
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "调试", |ui| {
        let mut debug = app.settings.get_bool("SystemDebugMode");
        if widgets::toggle(ui, p, &mut debug, "调试模式").changed() {
            app.settings.set("SystemDebugMode", debug);
        }
        let mut slow = app.settings.get_bool("SystemDebugDelay");
        if widgets::toggle(ui, p, &mut slow, "模拟加载延迟（复现慢环境时序问题）").changed()
        {
            app.settings.set("SystemDebugDelay", slow);
        }
        ui.label(
            RichText::new("开启后，下载 / 安装 / 启动阶段各插入 0.1~2 秒随机延迟")
                .size(11.0)
                .color(p.text_faint),
        );

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "保存设置").clicked() {
                match app.settings.save() {
                    Ok(()) => app.hint_success("设置已保存"),
                    Err(e) => app.hint_error(format!("保存失败：{e}")),
                }
            }
            if widgets::danger_button(ui, p, "恢复默认").clicked() {
                app.settings.reset_all();
                let _ = app.settings.save();
                app.hint("已恢复默认设置");
            }
        });
    });

    ui.add_space(12.0);

    widgets::card_titled(ui, p, "环境", |ui| {
        widgets::kv_row(
            ui,
            p,
            "系统",
            &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        );
        widgets::kv_row(ui, p, "Minecraft 平台名", bcl_core::paths::os_name());
        widgets::kv_row(ui, p, "BCL 版本", bcl_core::VERSION);
        widgets::kv_row(
            ui,
            p,
            "程序目录",
            &bcl_core::paths::PATHS.base.to_string_lossy(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_mapping_is_monotonic_and_ends_unlimited() {
        assert_eq!(speed_draft_kb(0), 0);
        assert_eq!(speed_draft_kb(42), 0);
        let mut prev = 0;
        for d in 1..=41 {
            let kb = speed_draft_kb(d);
            assert!(kb > prev, "档位 {d} 不是递增：{kb} <= {prev}");
            prev = kb;
        }
        assert!(speed_draft_kb(1) >= 100);
        assert!(speed_draft_kb(41) >= 20 * 1024);
    }

    #[test]
    fn speed_draft_round_trips() {
        for d in 1..=41 {
            assert_eq!(speed_kb_to_draft(speed_draft_kb(d)), d);
        }
        assert_eq!(speed_kb_to_draft(0), 42);
    }
}
