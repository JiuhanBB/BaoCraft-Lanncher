//! 下载页 —— 顶部横向栏目切换：游戏下载 / 资源下载。
//!
//! * 游戏下载：最新版本卡 + 正式/预览/远古分组的「40px 标题栏 + 42px 版本行」。
//!   点击版本进入组件配置；配置页是 40px 标题栏的加载器卡 + 底部居中开始按钮。
//! * 资源下载：顶部小圆点/胶囊切换五类资源；两行筛选网格 + 按钮行；
//!   结果卡内 64px 行 + 50px 图标 + 对齐信息列。

use crate::app::{App, DownloadSection, InstallStep, VersionFilter};
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::instance::LoaderKind;
use bcl_kernel::resources::ResourceKind;
use bcl_kernel::util;
use egui::{Align, Color32, Layout, Rect, RichText, Vec2};

const ROW_H: f32 = 56.0;
const RESOURCE_ROW_H: f32 = 72.0;
const ICON_SIZE: f32 = 48.0;
const VERSION_DRAWER_ROW_H: f32 = 40.0;

const RESOURCE_VERSION_ID: &str = "bcl-resource-download-version";

/// 资源页版本候选项：一个候选项 = 一个已安装实例（PCL 风格）。
///
/// 优先顺序：当前选中实例 → 其它已安装实例 → 清单里的原版版本（作为可手输基线）。
/// 显示成 `版本（加载器）`，让 UI 能据此显示 loader 徽标，
/// 并让搜索/重置按版本+加载器一致行为。
/// 把候选显示文本解析成版本 + 加载器名（纯函数，不做实例查找）。
fn parse_version_choice(text: &str) -> Option<(String, Option<String>)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    // 展示格式："mc_version（Loader）" 或 "mc_version"（手输时可能只有版本）。
    let (mc, loader) = match text.split_once('（') {
        Some((v, rest)) => (
            v.trim().to_string(),
            rest.trim_end_matches('）').trim().to_string(),
        ),
        None => (text.to_string(), String::new()),
    };
    if mc.is_empty() {
        return None;
    }
    let loader = if loader.is_empty() || loader == "原版" {
        None
    } else {
        Some(loader)
    };
    Some((mc, loader))
}

/// 在 App 的实例表里按 mc_version + loader 精确查找，返回实例下标（只读辅助，不触碰 app.rs）。
///
/// 返回下标而不是引用，搜索时可临时把 `app.selected` 指向它，让 app 自带的
/// `search_resources()` 用该实例的 mc_version + loader 作为原生筛选条件。
fn app_find_instance_index(app: &App, mc: &str, loader: Option<&str>) -> Option<usize> {
    let matches_version =
        |i: &bcl_kernel::instance::Instance| i.mc_version.trim().eq_ignore_ascii_case(mc.trim());
    let loader_matches = |i: &bcl_kernel::instance::Instance| match loader {
        None => i.loader == LoaderKind::Vanilla,
        Some(name) => i.loader.name().eq_ignore_ascii_case(name),
    };
    app.instances
        .iter()
        .position(|i| matches_version(i) && loader_matches(i))
        .or_else(|| {
            // 只有一个匹配版本时，即使手输没带 loader 也能锁定它。
            let mut matches = app
                .instances
                .iter()
                .enumerate()
                .filter(|(_, i)| matches_version(i));
            let (idx, _) = matches.next()?;
            matches.next().is_none().then_some(idx)
        })
}

fn resource_version_suggestions(app: &App) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |display: String| {
        if !display.trim().is_empty() && !out.contains(&display) {
            out.push(display);
        }
    };
    // 1) 当前选中实例排最前。
    if let Some(inst) = app.current_instance() {
        push(instance_version_label(inst));
    }
    // 2) 其余已安装实例（含 loader）。
    for inst in &app.instances {
        push(instance_version_label(inst));
    }
    // 3) 清单版本兜底：尚未安装任何实例时仍能看到/手输版本号。
    if let Some(manifest) = &app.manifest {
        for v in manifest.versions.iter().take(200) {
            push(v.id.clone());
        }
    }
    out
}

fn instance_version_label(inst: &bcl_kernel::instance::Instance) -> String {
    let v = inst.mc_version.trim();
    if inst.loader == LoaderKind::Vanilla {
        v.to_string()
    } else {
        format!("{}（{}）", v, inst.loader.name())
    }
}

/// 资源页临时版本值的稳定全局 id（不随调用点 scope 变化）。
fn resource_version_id() -> egui::Id {
    egui::Id::NULL.with(RESOURCE_VERSION_ID)
}

/// 读取资源页临时版本；没有选择时用当前实例的版本作为显示占位。
fn resource_version_value(app: &App, ui: &egui::Ui) -> String {
    let id = resource_version_id();
    ui.data(|d| d.get_temp::<String>(id))
        .filter(|v| !v.trim().is_empty())
        .or_else(|| app.current_instance().map(instance_version_label))
        .unwrap_or_default()
}

fn set_resource_version_value(ui: &egui::Ui, value: String) {
    let id = resource_version_id();
    ui.data_mut(|d| d.insert_temp(id, value));
}

/// 候选切换动效的当前权重：类别、顶部页签、行选中共用这一组令牌。
fn toggle_fade(ui: &egui::Ui, id: egui::Id, active: bool, fast: bool) -> f32 {
    widgets::motion_value(ui, id, active, fast)
}

/// 页面切换 / 分组展开的淡入强度（0~1）。
fn enter_animation(ui: &mut egui::Ui, id: &str) -> f32 {
    widgets::motion_value(ui, ui.scope_id().with(id), true, false)
}

/// 勾选徽标与选中描边的组合，供行卡片 / 卡片统一使用。
fn selected_marker(ui: &mut egui::Ui, p: Palette, center: egui::Pos2, radius: f32) {
    widgets::check_badge(ui, center, radius, p);
}

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    if let DownloadSection::Resources(kind) = app.download_section {
        app.resource_kind = kind;
    }

    // 不再在内容区画第二条竖栏：下载二级导航由 App 左侧主导航栏整体替换。
    ui.vertical(|ui| {
        let section_key = match app.download_section {
            DownloadSection::Install => match app.install_step {
                InstallStep::VersionList => "install-list",
                InstallStep::ComponentConfig => "install-config",
            },
            DownloadSection::Resources(kind) => {
                if app.resource_detail.is_some() {
                    "resource-detail"
                } else {
                    match kind {
                        ResourceKind::Mod => "resources-mod",
                        ResourceKind::Modpack => "resources-modpack",
                        ResourceKind::DataPack => "resources-datapack",
                        ResourceKind::ResourcePack => "resources-resourcepack",
                        ResourceKind::Shader => "resources-shader",
                    }
                }
            }
        };
        let page_fade = enter_animation(ui, section_key);
        // 切页动画通过强调线/留白可见；egui 0.37 的 multiply_opacity 不是 RAII guard，
        // 这里不包裹整块内容，避免误把透明度泄漏到后续页面。
        // 内容区上方留白随淡入收拢，产生一次很轻的"下滑入场"。
        ui.add_space(theme::SPACE_16 * (1.0 - page_fade));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("下载")
                    .size(theme::FONT_TITLE)
                    .strong()
                    .color(p.text),
            );
            ui.add_space(theme::SPACE_24);
            // 顶部横向栏目：游戏下载 / 资源下载（不再有任何下载专用竖栏）。
            let install_selected = app.download_section == DownloadSection::Install;
            // 顶部页签切换走 MOTION_FAST：选中条宽度随进度变化。
            let tab_size = Vec2::new(96.0, 30.0);
            let install_glow = toggle_fade(
                ui,
                ui.scope_id().with("tab-install"),
                install_selected,
                true,
            );
            let install_rect = egui::Rect::from_min_size(ui.cursor().min, tab_size);
            if widgets::tab_button(
                ui,
                p,
                "游戏下载",
                install_selected,
                tab_size,
                theme::FONT_BODY,
                Color32::TRANSPARENT,
            )
            .clicked()
                && !install_selected
            {
                app.set_download_section(DownloadSection::Install);
                ui.ctx().request_repaint();
            }
            // 记录每个页签的矩形，稍后画随动画延展的选中条。
            let resources_selected = !install_selected;
            let resources_glow = toggle_fade(
                ui,
                ui.scope_id().with("tab-resources"),
                resources_selected,
                true,
            );
            let resources_rect = egui::Rect::from_min_size(ui.cursor().min, tab_size);
            if widgets::tab_button(
                ui,
                p,
                "资源下载",
                resources_selected,
                tab_size,
                theme::FONT_BODY,
                Color32::TRANSPARENT,
            )
            .clicked()
                && install_selected
            {
                app.set_download_section(DownloadSection::Resources(app.resource_kind));
                ui.ctx().request_repaint();
            }
            // 选中条：沿页签底边由 MOTION_FAST 进度控制宽度，切换时平滑滑动而不是硬跳。
            for (rect, glow) in [
                (install_rect, install_glow),
                (resources_rect, resources_glow),
            ] {
                if glow > 0.01 {
                    let bar = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + 12.0, rect.bottom()),
                        Vec2::new((rect.width() - 24.0) * glow, 2.0),
                    );
                    ui.painter().rect_filled(
                        bar,
                        egui::CornerRadius::same(1),
                        p.primary.gamma_multiply(0.85 * glow),
                    );
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match app.download_section {
                    DownloadSection::Install if app.install_step == InstallStep::VersionList => {
                        if widgets::ghost_button(ui, p, "刷新").clicked() {
                            app.manifest = None;
                            app.load_manifest();
                        }
                    }
                    DownloadSection::Resources(_) => {
                        let clicked = widgets::ghost_button(ui, p, "打开模组目录").clicked();
                        if clicked {
                            open_mods_dir(app);
                        }
                    }
                    _ => {}
                }
            });
        });
        // 顶部薄强调线跟随页面淡入，给切页一个可见但不喧宾夺主的过渡。
        let accent = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), 2.0), egui::Sense::hover())
            .0;
        ui.painter().rect_filled(
            egui::Rect::from_min_size(accent.min, Vec2::new(accent.width() * page_fade, 2.0)),
            egui::CornerRadius::same(1),
            p.primary.gamma_multiply(0.6),
        );

        // 资源下载内部的五类切换：横向小圆点，不是竖栏。
        if let DownloadSection::Resources(kind) = app.download_section {
            ui.add_space(theme::SPACE_8);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("资源类别")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
                ui.add_space(theme::SPACE_12);
                let mut picked = None;
                for k in ResourceKind::ALL {
                    let selected = kind == k;
                    // 类别切换用 MOTION_FAST 过渡：圆点填充、外环与文字色平滑变化。
                    let tint = toggle_fade(
                        ui,
                        ui.scope_id().with(("resource-category", k as u8)),
                        selected,
                        true,
                    );
                    let text_color = if tint > 0.5 {
                        if selected {
                            p.primary
                        } else {
                            p.text_dim
                        }
                    } else {
                        p.text_dim
                    };
                    let galley = ui.painter().layout_no_wrap(
                        k.label().to_string(),
                        egui::FontId::proportional(theme::FONT_BODY),
                        text_color,
                    );
                    let item_w = theme::SPACE_16 + galley.size().x + theme::SPACE_16;
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(item_w, theme::SPACE_32 + theme::SPACE_8),
                        egui::Sense::click(),
                    );
                    let (hover, press) = widgets::hover_press(ui, &resp);
                    widgets::squircle(
                        ui.painter(),
                        rect.shrink(press),
                        theme::SQUIRCLE_BUTTON,
                        if tint > 0.01 {
                            p.primary.gamma_multiply(0.10 * tint)
                        } else {
                            p.card_hover.gamma_multiply(hover)
                        },
                    );
                    let c = egui::pos2(rect.left() + theme::SPACE_12, rect.center().y);
                    // 选中类别用实心主色圆点 + 外环；未选中用空心描边圆点。
                    // 颜色之外还有实心/空心语义差异，避免只靠颜色传达状态。
                    ui.painter().circle_stroke(
                        c,
                        5.0 + 0.5 * tint,
                        egui::Stroke::new(1.5, p.text_faint.gamma_multiply(1.0 - tint)),
                    );
                    if tint > 0.01 {
                        ui.painter().circle_filled(c, 3.0 + tint, p.primary);
                        ui.painter().circle_stroke(
                            c,
                            5.5 + 0.5 * tint,
                            egui::Stroke::new(1.0, p.primary_light.gamma_multiply(tint)),
                        );
                    }
                    ui.painter().galley(
                        egui::pos2(
                            rect.left() + theme::SPACE_12 + theme::SPACE_8,
                            rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        text_color,
                    );
                    if resp.clicked() {
                        picked = Some(k);
                        ui.ctx().request_repaint();
                    }
                }
                if let Some(k) = picked {
                    app.set_download_section(DownloadSection::Resources(k));
                    app.resource_kind = k;
                }
            });
        }
        ui.add_space(theme::SPACE_16);

        let total_h = ui.available_height();
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), total_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_16);
                match app.download_section {
                    DownloadSection::Install => match app.install_step {
                        InstallStep::VersionList => version_list(app, ui, p),
                        InstallStep::ComponentConfig => component_config(app, ui, p),
                    },
                    DownloadSection::Resources(kind) => {
                        app.resource_kind = kind;
                        if app.resource_detail.is_some() {
                            widgets::page_scroll(ui, app.page_bg(p), |ui| {
                                resource_detail_page(app, ui, p);
                            });
                        } else {
                            let offset = app.resource_scroll_offset;
                            let out = egui::ScrollArea::vertical()
                                .id_salt("download-resources-list")
                                .auto_shrink([false, false])
                                .vertical_scroll_offset(offset)
                                .show(ui, |ui| resources_panel(app, ui, p));
                            app.resource_scroll_offset = out.state.clamped_offset().y;
                        }
                    }
                }
            },
        );
    });
}

/// 打开当前实例的 mods 目录（没有实例时静默）。
fn open_mods_dir(app: &App) {
    if let Some(inst) = app.current_instance() {
        let dir = inst.mods_dir();
        std::fs::create_dir_all(&dir).ok();
        let _ = bcl_kernel::util::open_folder(&dir);
    }
}

// ---------------------------------------------------------------------------
// 安装：状态 A —— PCL ShowMinecraftVersionList
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct VersionEntry {
    id: String,
    vtype: String,
    date: String,
}

fn version_list(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    if app.manifest.is_none() {
        widgets::card_spacious(ui, p, |ui| {
            if app.manifest_loading {
                ui.vertical_centered(|ui| {
                    ui.add_space(theme::SPACE_24);
                    ui.spinner();
                    ui.label(
                        RichText::new("正在获取版本列表…")
                            .size(theme::FONT_CAPTION)
                            .color(p.text_dim),
                    );
                    ui.add_space(theme::SPACE_24);
                });
            } else {
                widgets::empty_state(ui, p, "尚未加载版本列表");
                ui.vertical_centered(|ui| {
                    if widgets::primary_button(ui, p, "加载版本列表").clicked() {
                        app.load_manifest();
                    }
                });
            }
        });
        return;
    }

    let manifest = app.manifest.as_ref().unwrap();
    let latest_release = manifest.latest.release.clone();
    let latest_snapshot = manifest.latest.snapshot.clone();
    let query = app.search.trim().to_lowercase();
    let filter = app.version_filter;

    // PCL 的四类分桶：正式版 / 预览版 / 远古版 / 愚人节版。
    let mut release: Vec<VersionEntry> = Vec::new();
    let mut preview: Vec<VersionEntry> = Vec::new();
    let mut old: Vec<VersionEntry> = Vec::new();
    let mut fool: Vec<VersionEntry> = Vec::new();

    for v in &manifest.versions {
        if !filter.matches(&v.id, &v.version_type) {
            continue;
        }
        if !query.is_empty() && !v.id.to_lowercase().contains(&query) {
            continue;
        }
        let entry = VersionEntry {
            id: v.id.clone(),
            vtype: v.version_type.clone(),
            date: v.release_time.get(..10).unwrap_or("").to_string(),
        };
        if is_fool(&entry.id, &entry.vtype) {
            fool.push(entry);
        } else {
            match entry.vtype.as_str() {
                "release" => release.push(entry),
                "snapshot" | "pre-release" | "release_candidate" => preview.push(entry),
                _ => old.push(entry),
            }
        }
    }
    let sort = |v: &mut Vec<VersionEntry>| v.sort_by(|a, b| b.id.cmp(&a.id));
    sort(&mut release);
    sort(&mut preview);
    sort(&mut old);
    sort(&mut fool);
    let _ = manifest;

    // PCL PageResource 顶部筛选条：一行搜索 + 版本类别。
    widgets::card_spacious(ui, p, |ui| {
        ui.horizontal(|ui| {
            widgets::text_input(ui, p, &mut app.search, "搜索版本，例如 1.21.4", 240.0);
            ui.add_space(theme::SPACE_16);
            for f in [
                VersionFilter::Release,
                VersionFilter::Snapshot,
                VersionFilter::Old,
                VersionFilter::All,
            ] {
                if widgets::tab_button(
                    ui,
                    p,
                    f.label(),
                    app.version_filter == f,
                    Vec2::new(64.0, 28.0),
                    theme::FONT_CAPTION,
                    Color32::TRANSPARENT,
                )
                .clicked()
                {
                    app.version_filter = f;
                    ui.ctx().request_repaint();
                }
            }
        });
    });

    let mut selected: Option<String> = None;

    // 最新版本卡：PCL 里置顶且默认展开。
    widgets::card_titled_spacious(ui, p, "最新版本", |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
        let mut pinned: Vec<VersionEntry> = Vec::new();
        if let Some(e) = release.iter().find(|e| e.id == latest_release).cloned() {
            pinned.push(e);
        }
        if !latest_snapshot.is_empty() && latest_snapshot != latest_release {
            if let Some(e) = preview.iter().find(|e| e.id == latest_snapshot).cloned() {
                pinned.push(e);
            }
        }
        if pinned.is_empty() {
            ui.label(
                RichText::new("没有可显示的最新版本")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        }
        for e in pinned {
            if version_row(app, ui, p, &e, "最新版本") {
                selected = Some(e.id.clone());
            }
        }
    });

    // 其余版本：PCL 用可折叠 MyCard，标题栏 40px；BCL 用同高度标题行。
    for (title, mut entries, default_open) in [
        ("正式版", release, false),
        ("预览版", preview, false),
        ("远古版", old, false),
        ("愚人节版", fool, false),
    ] {
        if entries.is_empty() {
            continue;
        }
        let open = version_group_card(ui, p, title, &mut entries, default_open, &mut selected, app);
        let _ = open;
    }

    if let Some(id) = selected {
        // 只进入组件配置，不下载、不排队。
        app.begin_install_selection(id);
    }
}

fn is_fool(id: &str, vtype: &str) -> bool {
    vtype == "special"
        || id.eq_ignore_ascii_case("20w14infinite")
        || id.eq_ignore_ascii_case("2.0")
        || id.contains("oneblockatatime")
        || id.contains("potato")
        || id.contains("craftmine")
}

/// PCL `MyCard` 可折叠分组：40px 标题栏 + 版本行。
///
/// 展开/收起走 MOTION_BASE：标题下出现一条随进度延展的强调线 +
/// 随进度展开的间隔，给出可见但克制的过渡。
fn version_group_card(
    ui: &mut egui::Ui,
    p: Palette,
    title: &str,
    entries: &mut [VersionEntry],
    default_open: bool,
    selected: &mut Option<String>,
    app: &mut App,
) -> bool {
    let id = ui.scope_id().with(("download-version-group", title));
    let mut open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(id).unwrap_or(default_open));
    let expand = widgets::motion_value(ui, id.with("expand"), open, false);
    widgets::card_spacious(ui, p, |ui| {
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), theme::SPACE_24 + theme::SPACE_16),
            egui::Sense::click(),
        );
        let (hover, press) = widgets::hover_press(ui, &resp);
        let _ = press;
        if hover > 0.01 {
            widgets::squircle(
                ui.painter(),
                rect,
                theme::SQUIRCLE_SMALL,
                p.card_hover.gamma_multiply(hover),
            );
        }
        ui.painter().text(
            egui::pos2(rect.left() + theme::SPACE_4, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(theme::FONT_SECTION),
            if open { p.primary } else { p.text },
        );
        ui.painter().text(
            egui::pos2(rect.right() - theme::SPACE_4, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            if open {
                "收起".to_string()
            } else {
                format!("{} 个", entries.len())
            },
            egui::FontId::proportional(theme::FONT_CAPTION),
            p.text_dim,
        );
        // 展开进度条：展开时由左向右延展，收起时回退。
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.bottom() - 2.0),
            Vec2::new(rect.width() * expand, 2.0),
        );
        widgets::squircle(
            ui.painter(),
            bar,
            1.0,
            p.primary.gamma_multiply(0.5 * expand),
        );
        if resp.clicked() {
            open = !open;
        }
        if expand > 0.01 {
            // 用随进度变化的间隔替代硬切换，产生轻微的"展开"动感。
            ui.add_space(theme::SPACE_4 * expand);
            ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
            if open || expand > 0.95 {
                for e in entries.iter() {
                    if version_row(app, ui, p, e, title) {
                        *selected = Some(e.id.clone());
                    }
                }
            }
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, open));
    open
}

/// PCL `McDownloadListItem`：整行可点，图标 + 版本标题 + 日期 + 安装按钮。
///
/// 单击任意位置进入组件配置；"安装/配置"按钮只是快捷入口。
/// 悬停/按下时给出主色填充 + 描边 + 矢量勾，提示这是可点行。
fn version_row(
    app: &mut App,
    ui: &mut egui::Ui,
    p: Palette,
    e: &VersionEntry,
    title: &str,
) -> bool {
    let icon_key = match e.vtype.as_str() {
        "release" => "version-release",
        "snapshot" | "pre-release" | "release_candidate" => "version-snapshot",
        "special" => "version-special",
        _ => "version-old",
    };
    let icon_tex = app
        .download_icon(ui.ctx(), icon_key)
        .map(|t| (t.id(), t.size_vec2()));
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), egui::Sense::click());
    let hover = widgets::motion_value(ui, resp.id.with("rowhov"), resp.hovered(), true);
    let installed = app.instances.iter().any(|i| i.id == e.id);
    widgets::selected_row_frame(ui, rect, installed, hover > 0.01, p);
    if installed {
        selected_marker(
            ui,
            p,
            egui::pos2(rect.left() + theme::SPACE_12, rect.center().y),
            7.0,
        );
    }

    let icon = Rect::from_center_size(
        egui::pos2(
            rect.left() + theme::SPACE_16 + theme::SPACE_16,
            rect.center().y,
        ),
        Vec2::splat(18.0),
    )
    .expand(2.0);
    if let Some((id, _)) = icon_tex {
        ui.painter().image(
            id,
            icon,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE.gamma_multiply(0.95),
        );
    } else {
        let block = version_block_color(&e.vtype, p);
        widgets::squircle(ui.painter(), icon, 4.0, block);
    }

    ui.painter().text(
        egui::pos2(
            rect.left() + theme::SPACE_24 + theme::SPACE_24,
            rect.center().y,
        ),
        egui::Align2::LEFT_CENTER,
        &e.id,
        egui::FontId::proportional(theme::FONT_BODY),
        p.text,
    );
    ui.painter().text(
        egui::pos2(rect.right() - 92.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        &e.date,
        egui::FontId::proportional(theme::FONT_CAPTION),
        p.text_faint,
    );

    let btn_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 64.0, rect.center().y - 13.0),
        Vec2::new(56.0, 26.0),
    );
    // 同一版本同时出现在「最新版本」和分组卡里，id 必须带分组名，避免 egui 重复 ID 红字。
    let btn = ui.interact(
        btn_rect,
        ui.scope_id().with(("install", title, &e.id)),
        egui::Sense::click(),
    );
    let (btn_hover, _) = widgets::hover_press(ui, &btn);
    let btn_bg = if btn_hover > 0.01 {
        p.primary_light
    } else {
        p.primary
    };
    widgets::squircle(ui.painter(), btn_rect, theme::SQUIRCLE_SMALL, btn_bg);
    ui.painter().text(
        btn_rect.center(),
        egui::Align2::CENTER_CENTER,
        if installed { "配置" } else { "安装" },
        egui::FontId::proportional(theme::FONT_CAPTION),
        p.on_primary,
    );
    // 整行点击或按钮点击都进入组件配置。
    resp.clicked() || btn.clicked()
}

fn version_block_color(vtype: &str, p: Palette) -> Color32 {
    match vtype {
        "release" => p.success,
        "snapshot" | "pre-release" | "release_candidate" => p.warning,
        "special" => p.primary_light,
        _ => p.text_dim,
    }
}

// ---------------------------------------------------------------------------
// 安装：状态 B —— PCL PanSelect（40px 卡片 + 底部开始下载）
// ---------------------------------------------------------------------------

fn component_config(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    let total_h = ui.available_height();
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "返回版本列表").clicked() {
                app.install_step = InstallStep::VersionList;
                ui.ctx().request_repaint();
            }
        });
        ui.add_space(theme::SPACE_8);

        // 为底部粘性操作条预留固定高度；在 620px 高的窗口里，
        // 列表仍可获得足够空间，按钮始终可见且离底边有安全留白。
        let chrome_h = theme::STICKY_ACTION_H
            + theme::STICKY_ACTION_BOTTOM_GAP
            + theme::SPACE_24; // 返回行 + 间距
        let list_h = (total_h - chrome_h).max(160.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), list_h),
            Layout::top_down(Align::Min),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("download-components")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_16);

                        widgets::card_spacious(ui, p, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("实例名称")
                                        .size(theme::FONT_BODY)
                                        .color(p.text_dim),
                                );
                                ui.add_space(theme::SPACE_8);
                                let resp = widgets::text_input(
                                    ui,
                                    p,
                                    &mut app.flow_name,
                                    "给这个实例起个名字",
                                    ui.available_width().min(420.0),
                                );
                                if resp.changed() {
                                    app.validate_flow_name();
                                }
                            });
                            if let Some(err) = &app.flow_name_error {
                                ui.label(
                                    RichText::new(err)
                                        .size(theme::FONT_CAPTION)
                                        .color(p.danger),
                                );
                            }
                        });

                        component_card(app, ui, p, None, "仅原版", "只安装 Minecraft 本体");
                        for (kind, desc) in [
                            (LoaderKind::Fabric, "轻量、更新快"),
                            (LoaderKind::Quilt, "Fabric 的社区分支"),
                            (LoaderKind::Forge, "生态最大，需官方 installer"),
                            (LoaderKind::NeoForge, "Forge 的现代分支"),
                        ] {
                            component_card(app, ui, p, Some(kind), kind.name(), desc);
                        }

                        if let Some((_, kind)) = &app.flow_loader_versions_for {
                            if kind.needs_installer() {
                                ui.label(
                                    RichText::new("Forge / NeoForge 需要运行官方 installer，耗时较长（1~3 分钟）")
                                        .size(theme::FONT_CAPTION)
                                        .color(p.warning),
                                );
                            }
                        }
                    });
            },
        );

        // 底部粘性操作条：按钮固定在可视区底部，不随列表滚动被裁掉。
        widgets::sticky_action_bar(ui, p, |ui| {
            let valid = app.flow_name_error.is_none()
                && (app.flow_loader_kind.is_none() || app.flow_loader_pick.is_some());
            if widgets::primary_button_large(ui, p, "开始下载", valid).clicked() {
                app.start_flow_install();
                ui.ctx().request_repaint();
            }
        });
    });
}

/// PCL PanSelect 的组件卡：整卡单击选中；加载器一旦选中，版本抽屉**立即**展开，
/// 不等 API 数据——先显示动画骨架/spinner，数据到达后平滑替换为版本列表。
///
/// 选中态用主色淡底 + 强调描边 + 矢量勾选，颜色之外还有形状语义。
/// 抽屉用 MOTION_BASE 动画展开/收起，内部 ScrollArea 上限约 280px，全部版本可滚动查看。
fn component_card(
    app: &mut App,
    ui: &mut egui::Ui,
    p: Palette,
    kind: Option<LoaderKind>,
    title: &str,
    desc: &str,
) {
    let selected = app.flow_loader_kind == kind;
    // 每个加载器卡片记住自己的抽屉开合；未选中时不参与。
    let expanded_id = ui.scope_id().with(("loader-drawer-expanded", title));
    let expanded = selected && ui.data(|d| d.get_temp::<bool>(expanded_id).unwrap_or(true));
    // 抽屉打开条件：已选中 + 用户未手动收起，与版本数据是否到达无关。
    let drawer_open = selected && kind.is_some() && expanded;
    let icon_key = match kind {
        Some(LoaderKind::Fabric) => Some("loader-fabric"),
        Some(LoaderKind::Quilt) => Some("loader-quilt"),
        Some(LoaderKind::Forge) => Some("loader-forge"),
        Some(LoaderKind::NeoForge) => Some("loader-neoforge"),
        _ => None,
    };
    let icon_tex = icon_key
        .and_then(|k| app.download_icon(ui.ctx(), k))
        .map(|t| t.id());

    let drawer = widgets::motion_value(
        ui,
        ui.scope_id().with(("loader-drawer", title)),
        drawer_open,
        false,
    );
    let header_h = theme::SPACE_32 + theme::SPACE_32; // 64
                                                      // 展开高度：加载/空态用固定骨架高度，有数据时按抽屉上限展开，内部 ScrollArea 负责滚动。
    let loading = app.flow_loader_versions_loading || app.flow_loader_versions.is_empty();
    let skeleton_h =
        theme::SKELETON_ROWS as f32 * (VERSION_DRAWER_ROW_H + theme::SPACE_8) + theme::SPACE_16;
    // 收起时 drawer 仍 >0，body_h 必须保持上一帧的目标高度，
    // 否则 h 会立刻变成纯 header，看到的就是“瞬间消失”而不是动画收起。
    let body_target_h = if loading {
        skeleton_h
    } else {
        theme::LOADER_DRAWER_MAX_H + theme::SPACE_16
    };
    let body_h = if drawer_open || drawer > 0.01 {
        body_target_h
    } else {
        0.0
    };
    let h = header_h + body_h * drawer;
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), h), egui::Sense::click());
    let (hover, press) = widgets::hover_press(ui, &resp);
    let draw = rect.shrink(press);

    if selected {
        widgets::squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_CARD,
            theme::selected_fill(&p),
        );
        widgets::squircle_stroke(
            ui.painter(),
            draw.shrink(1.0),
            theme::SQUIRCLE_CARD - 1.0,
            2.0,
            theme::selected_stroke(&p),
        );
    } else if hover > 0.01 {
        widgets::squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_CARD,
            p.card_hover.gamma_multiply(hover),
        );
        widgets::outline(ui, draw, theme::SQUIRCLE_CARD, theme::hairline(&p));
    } else {
        widgets::squircle(ui.painter(), draw, theme::SQUIRCLE_CARD, p.card);
        widgets::outline(ui, draw, theme::SQUIRCLE_CARD, theme::hairline(&p));
    }

    let header = egui::Rect::from_min_size(draw.min, Vec2::new(draw.width(), header_h));
    let marker = egui::pos2(header.left() + theme::SPACE_24, header.center().y);
    if selected {
        selected_marker(ui, p, marker, 9.0);
    } else {
        ui.painter()
            .circle_stroke(marker, 6.0, egui::Stroke::new(1.5, p.text_faint));
    }
    let text_x = header.left() + theme::SPACE_24 + theme::SPACE_24;
    if let Some(id) = icon_tex {
        let ir = Rect::from_center_size(
            egui::pos2(text_x + 10.0, header.center().y),
            Vec2::splat(20.0),
        )
        .expand(2.0);
        ui.painter().image(
            id,
            ir,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let title_x = if icon_tex.is_some() {
        text_x + 26.0
    } else {
        text_x
    };
    ui.painter().text(
        egui::pos2(title_x, header.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(theme::FONT_SECTION),
        if selected { p.primary } else { p.text },
    );
    ui.painter().text(
        egui::pos2(title_x + 88.0, header.center().y),
        egui::Align2::LEFT_CENTER,
        desc,
        egui::FontId::proportional(theme::FONT_CAPTION),
        p.text_dim,
    );

    // 整卡单击即可选中；已选中的加载器再次点击则收起/展开抽屉，选中态保持不变。
    if resp.clicked() {
        if !selected {
            app.set_flow_loader(kind);
            ui.data_mut(|d| d.insert_temp(expanded_id, true));
        } else if kind.is_some() {
            let next = !expanded;
            ui.data_mut(|d| d.insert_temp(expanded_id, next));
            if next {
                app.prefetch_flow_loader_versions();
            }
        }
        ui.ctx().request_repaint();
    }

    if drawer > 0.01 {
        // 展开和收起都渲染内容；收起时由 list_rect 高度 + clip 做平滑裁切。
        let list_top = draw.top() + header_h;
        let list_rect = egui::Rect::from_min_size(
            egui::pos2(draw.left() + theme::SPACE_16, list_top + theme::SPACE_8),
            Vec2::new(
                (draw.width() - theme::SPACE_16 * 2.0).max(0.0),
                (body_h * drawer - theme::SPACE_16).max(0.0),
            ),
        );
        // 抽屉内容区：用 scope_builder 把子 UI 精确定位在卡片内的 list_rect，
        // 再嵌 ScrollArea。这样卡片外形仍是一次性手绘，滚动只发生在版本列表内部。
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(list_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
                ui.set_clip_rect(list_rect);
                if loading {
                    // 数据未到达：三点脉冲 + 骨架行，说明"正在加载版本"而不是空白。
                    ui.horizontal(|ui| {
                        widgets::loading_dots(ui, p, "正在获取版本列表…");
                    });
                    for (i, ratio) in [0.72_f32, 0.55, 0.64, 0.48].iter().enumerate() {
                        widgets::skeleton_row(ui, p, *ratio);
                        let _ = i;
                    }
                } else {
                    // 数据已到达：滚动区展示全部版本（不再 min(6) 截断）。
                    let versions = app.flow_loader_versions.clone();
                    let picks = app.flow_loader_pick.clone();
                    egui::ScrollArea::vertical()
                        .id_salt(("loader-drawer-scroll", title))
                        .max_height(theme::LOADER_DRAWER_MAX_H)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
                            for v in &versions {
                                let (row_rect, row_resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), VERSION_DRAWER_ROW_H),
                                    egui::Sense::click(),
                                );
                                let picked = picks.as_deref() == Some(v.version.as_str());
                                let pick_fade = toggle_fade(
                                    ui,
                                    ui.scope_id()
                                        .with(("loader-version-pick", title, &v.version)),
                                    picked,
                                    true,
                                );
                                widgets::selected_row_frame(
                                    ui,
                                    row_rect,
                                    pick_fade > 0.01,
                                    row_resp.hovered(),
                                    p,
                                );
                                if pick_fade > 0.5 {
                                    selected_marker(
                                        ui,
                                        p,
                                        egui::pos2(
                                            row_rect.left() + theme::SPACE_16,
                                            row_rect.center().y,
                                        ),
                                        7.0,
                                    );
                                }
                                ui.painter().text(
                                    egui::pos2(
                                        row_rect.left() + theme::SPACE_24 + theme::SPACE_8,
                                        row_rect.center().y,
                                    ),
                                    egui::Align2::LEFT_CENTER,
                                    v.display(),
                                    egui::FontId::proportional(theme::FONT_BODY),
                                    if pick_fade > 0.5 { p.primary } else { p.text },
                                );
                                if row_resp.clicked() {
                                    app.flow_loader_pick = Some(v.version.clone());
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    // loading -> ready 过渡：列表出现时轻微淡入，不硬切。
                    let _ = toggle_fade(
                        ui,
                        ui.scope_id().with(("loader-drawer-ready", title)),
                        true,
                        false,
                    );
                }
            },
        );
    }
}

// ---------------------------------------------------------------------------
// 社区资源：PageResource 两行筛选 + 64px 行 + 详情子页
// ---------------------------------------------------------------------------

fn resources_panel(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.add_space(theme::SPACE_8);

    // PCL PageResource 搜索卡：两行 label/input 网格 + 三个按钮。
    // 资源版本选择器直接放在本页，用户无需切到游戏下载页。
    widgets::card_spacious(ui, p, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_12);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("名称")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
            );
            widgets::text_input(ui, p, &mut app.resource_query, "搜索资源名称…", 300.0);
        });
        // 游戏版本行：候选来自已安装实例（PCL 风格），保留手输能力。
        let mut resolved_loader: Option<String> = None;
        let mut resolved_instance_index: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("游戏版本")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
            );
            let mut version = resource_version_value(app, ui);
            let suggestions = resource_version_suggestions(app);
            let resp = widgets::version_combo(
                ui,
                p,
                "resource-download-version",
                &mut version,
                "例如 1.20.1（留空则用当前实例）",
                &suggestions,
                300.0,
            );
            set_resource_version_value(ui, version.clone());
            let _ = resp.changed();
            // 从展示文本解析版本+loader，再精确匹配已安装实例。
            if let Some((mc, loader)) = parse_version_choice(&version) {
                resolved_instance_index = app_find_instance_index(app, &mc, loader.as_deref());
                resolved_loader = resolved_instance_index
                    .and_then(|idx| app.instances.get(idx))
                    .and_then(|inst| {
                        if inst.loader == LoaderKind::Vanilla {
                            None
                        } else {
                            Some(inst.loader.name().to_string())
                        }
                    })
                    .or(loader);
            }
            // -loader 徽标：选中实例带加载器时显示，颜色之外还有文字。
            if let Some(ref loader) = resolved_loader {
                widgets::loader_badge(ui, p, loader);
            }
        });
        ui.horizontal(|ui| {
            let search = widgets::primary_button(ui, p, "搜索");
            if search.clicked()
                || (search.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                let version = resource_version_value(app, ui);
                // 解析"版本（加载器）"文本；有匹配实例时临时指向它，
                // 让 app.search_resources() 用它自带的 mc_version + loader 筛选，
                // 搜索词仍只来自 resource_query，绝不把版本串进查询里。
                let parsed = parse_version_choice(&version);
                let mut previous_selection = app.selected;
                if let Some((ref mc, ref loader)) = parsed {
                    if let Some(idx) = app_find_instance_index(app, mc, loader.as_deref()) {
                        previous_selection = app.selected;
                        app.selected = idx;
                    }
                }
                app.search_resources();
                if parsed.is_some() {
                    app.selected = previous_selection;
                }
            }
            if widgets::ghost_button(ui, p, "重置条件").clicked() {
                app.resource_query.clear();
                app.search.clear();
                app.resource_results.clear();
                app.resource_detail = None;
                set_resource_version_value(ui, String::new());
                ui.ctx().request_repaint();
            }
            if app.resource_searching {
                widgets::loading_dots(ui, p, "搜索中…");
            }
        });
        ui.label(
            RichText::new(
                "来源：Modrinth（无需 key）+ CurseForge（设置 CURSEFORGE_API_KEY 环境变量后启用）",
            )
            .size(theme::FONT_CAPTION)
            .color(p.text_faint),
        );
        if app.current_instance().is_none() {
            ui.label(
                RichText::new(
                    "未选择实例：可在上方选择已安装版本（含加载器），或先到实例页选择一个实例",
                )
                .size(theme::FONT_CAPTION)
                .color(p.warning),
            );
        }
    });

    if app.resource_results.is_empty() {
        widgets::card_spacious(ui, p, |ui| {
            widgets::empty_state_icon(
                ui,
                p,
                theme::Icon::Search,
                if app.resource_query.trim().is_empty() {
                    "输入关键词搜索社区资源"
                } else {
                    "没有找到匹配的资源，换一个关键词或类别试试"
                },
            );
        });
        return;
    }

    // PCL CardProjects + PanProjects：结果卡内行列表（8dp 节奏间距）。
    widgets::card_spacious(ui, p, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
        let results = app.resource_results.clone();
        let mut to_install: Option<String> = None;
        let mut to_detail: Option<(String, String)> = None;
        for hit in &results {
            if resource_row(app, ui, p, hit, &mut to_install, &mut to_detail) {
                // row 已写入动作。
            }
        }
        if let Some((id, title)) = to_detail {
            app.open_resource_detail(id, title);
        }
        if let Some(id) = to_install {
            app.hint("开始安装资源");
            app.install_mod(id);
        }
    });
}

/// PCL MyResourceItem：72px 整行可点 + 48px 圆角图标 + 对齐信息列。
///
/// 单击整行打开详情（有详情的来源）；"详情/安装"按钮是快捷入口。
/// 最近点击的行保留选中态（主色淡底 + 描边 + 矢量勾）。
fn resource_row(
    app: &mut App,
    ui: &mut egui::Ui,
    p: Palette,
    hit: &bcl_kernel::resources::ResourceHit,
    to_install: &mut Option<String>,
    to_detail: &mut Option<(String, String)>,
) -> bool {
    let selected_key = ui.scope_id().with("resource-selected");
    let selected_id = ui.ctx().data(|d| d.get_temp::<String>(selected_key));
    let selected = selected_id.as_deref() == Some(hit.id.as_str());
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), RESOURCE_ROW_H),
        egui::Sense::click(),
    );
    let hover = widgets::motion_value(ui, resp.id.with("rowhov"), resp.hovered(), true);
    widgets::selected_row_frame(ui, rect, selected, hover > 0.01, p);
    if selected {
        selected_marker(
            ui,
            p,
            egui::pos2(rect.left() + theme::SPACE_8, rect.center().y),
            6.0,
        );
    }

    // 图标：48x48 圆角瓦片，失败走 M/P/D/R/S 占位。
    let icon_left = rect.left() + theme::SPACE_12 + if selected { theme::SPACE_12 } else { 0.0 };
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(icon_left, rect.center().y - ICON_SIZE / 2.0),
        Vec2::splat(ICON_SIZE),
    );
    if let Some(tex) = app.resource_icon(hit.icon_url.as_deref()) {
        ui.painter().image(
            tex.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let (bg, fg) = icon_fallback_colors(hit.kind, p);
        widgets::squircle(ui.painter(), icon_rect, 6.0, bg);
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            hit.kind.icon_hint(),
            egui::FontId::proportional(theme::FONT_SECTION),
            fg,
        );
    }

    let text_x = icon_rect.right() + theme::SPACE_12;
    let actions_w = 100.0;
    let text_w = (rect.right() - text_x - actions_w - theme::SPACE_12).max(40.0);

    // 标题 + 描述 + 分类 chip。
    let title = widgets::truncated_galley(
        ui,
        &hit.title,
        egui::FontId::proportional(theme::FONT_BODY),
        p.text,
        text_w,
    );
    ui.painter().galley(
        egui::pos2(text_x, rect.top() + theme::SPACE_12),
        title,
        p.text,
    );

    let desc = format!(
        "{} · {} 次下载",
        hit.source.label(),
        format_count(hit.downloads)
    );
    let desc_galley = widgets::truncated_galley(
        ui,
        &desc,
        egui::FontId::proportional(theme::FONT_CAPTION),
        p.text_faint,
        text_w,
    );
    ui.painter().galley(
        egui::pos2(text_x, rect.top() + theme::SPACE_24 + theme::SPACE_8),
        desc_galley,
        p.text_faint,
    );

    let mut chip_x = text_x;
    for tag in hit.categories.iter().take(3) {
        let galley = widgets::truncated_galley(
            ui,
            tag,
            egui::FontId::proportional(theme::FONT_CAPTION),
            p.text_dim,
            80.0,
        );
        let w = galley.size().x + theme::SPACE_12;
        if chip_x + w > rect.right() - actions_w {
            break;
        }
        let chip_rect = egui::Rect::from_min_size(
            egui::pos2(chip_x, rect.top() + RESOURCE_ROW_H - theme::SPACE_24),
            Vec2::new(w, theme::SPACE_16),
        );
        widgets::squircle(ui.painter(), chip_rect, 4.0, p.primary_bg);
        ui.painter()
            .galley(chip_rect.min + egui::vec2(6.0, 2.0), galley, p.primary);
        chip_x += w + theme::SPACE_4;
    }

    let btn_y = rect.center().y - 13.0;
    let mut shortcut_clicked = false;
    if hit.source == bcl_kernel::resources::ResourceSource::Modrinth {
        let detail_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 96.0, btn_y),
            Vec2::new(52.0, 26.0),
        );
        let detail_resp = ui.interact(
            detail_rect,
            ui.scope_id().with(("detail", &hit.id)),
            egui::Sense::click(),
        );
        if detail_resp.clicked() {
            *to_detail = Some((hit.id.clone(), hit.title.clone()));
            shortcut_clicked = true;
        }
        widgets::squircle(
            ui.painter(),
            detail_rect,
            theme::SQUIRCLE_SMALL,
            p.surface_high,
        );
        ui.painter().text(
            detail_rect.center(),
            egui::Align2::CENTER_CENTER,
            "详情",
            egui::FontId::proportional(theme::FONT_CAPTION),
            p.text,
        );

        if hit.kind == ResourceKind::Mod {
            let install_rect = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 40.0, btn_y),
                Vec2::new(32.0, 26.0),
            );
            let install_resp = ui.interact(
                install_rect,
                ui.scope_id().with(("install", &hit.id)),
                egui::Sense::click(),
            );
            if install_resp.clicked() {
                *to_install = Some(hit.id.clone());
                shortcut_clicked = true;
            }
            widgets::squircle(ui.painter(), install_rect, theme::SQUIRCLE_SMALL, p.primary);
            ui.painter().text(
                install_rect.center(),
                egui::Align2::CENTER_CENTER,
                "装",
                egui::FontId::proportional(theme::FONT_CAPTION),
                p.on_primary,
            );
        }
    } else {
        ui.painter().text(
            egui::pos2(rect.right() - theme::SPACE_8, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            hit.source.label(),
            egui::FontId::proportional(theme::FONT_CAPTION),
            p.text_faint,
        );
    }

    if resp.clicked() && !shortcut_clicked {
        // 整行单击：有详情的来源打开详情，其余来源保持列表内选中。
        let selected_key = ui.scope_id().with("resource-selected");
        ui.ctx()
            .data_mut(|d| d.insert_temp(selected_key, hit.id.clone()));
        if hit.source == bcl_kernel::resources::ResourceSource::Modrinth {
            *to_detail = Some((hit.id.clone(), hit.title.clone()));
        }
    }
    false
}

fn resource_detail_page(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    ui.horizontal(|ui| {
        if widgets::ghost_button(ui, p, "返回资源列表").clicked() {
            app.resource_detail = None;
        }
    });
    ui.add_space(theme::SPACE_12);

    let Some(detail) = app.resource_detail.clone() else {
        return;
    };

    // PCL CardIntro：顶部一行操作按钮。
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(detail.1.clone())
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::ghost_button(ui, p, "复制名称").clicked() {
                    ui.ctx().copy_text(detail.1.clone());
                }
            });
        });
    });
    ui.add_space(theme::SPACE_12);

    // PCL CardFilter：版本筛选行（当前版本优先，其余按 loader + mc 分组）。
    widgets::card(ui, p, |ui| {
        ui.label(
            RichText::new("版本文件")
                .size(theme::FONT_SECTION)
                .color(p.text),
        );
        ui.add_space(theme::SPACE_8);
        if app.resource_versions_loading {
            ui.spinner();
        } else if app.resource_versions.is_empty() {
            ui.label(
                RichText::new("当前游戏版本下没有可用的文件")
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
        }
    });
    ui.add_space(theme::SPACE_12);

    let versions = app.resource_versions.clone();
    for v in versions.iter().take(40) {
        widgets::card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if v.name.is_empty() {
                            &v.version_number
                        } else {
                            &v.name
                        })
                        .size(theme::FONT_BODY)
                        .color(p.text),
                    );
                    let files: Vec<&str> = v.files.iter().map(|f| f.filename.as_str()).collect();
                    ui.label(
                        RichText::new(util::truncate(&files.join(" / "), 60))
                            .size(theme::FONT_CAPTION)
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
                                .size(theme::FONT_CAPTION)
                                .color(p.warning),
                        );
                    }
                });
            });
        });
    }
    let _ = detail;
}

fn icon_fallback_colors(kind: ResourceKind, p: Palette) -> (Color32, Color32) {
    let fg = match kind {
        ResourceKind::Mod => p.primary,
        ResourceKind::Modpack => p.success,
        ResourceKind::DataPack => p.warning,
        ResourceKind::ResourcePack => p.primary_light,
        ResourceKind::Shader => p.danger,
    };
    (p.primary_bg, fg)
}

fn format_count(n: u64) -> String {
    if n >= 100_000_000 {
        format!("{:.1}亿", n as f64 / 100_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}万", n as f64 / 10_000.0)
    } else {
        n.to_string()
    }
}
