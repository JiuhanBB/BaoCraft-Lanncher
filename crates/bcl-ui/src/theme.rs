//! 主题与字体 —— 复刻 PCL 的视觉语言。
//!
//! 配色直接取自 PCL 的 `ModSecret.vb`（`Color1` ~ `Color8`），并补充一套深色方案。
//! 圆角、阴影、间距也按 PCL 的风格来：8px 圆角、柔和投影、大量留白。

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};

/// 一组主题色。
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// 窗口背景。
    pub bg: Color32,
    /// 侧栏 / 面板背景。
    pub panel: Color32,
    /// 卡片背景。
    pub card: Color32,
    /// 卡片悬停。
    pub card_hover: Color32,
    /// 分隔线。
    pub border: Color32,
    /// 主色（PCL Color2）。
    pub primary: Color32,
    /// 主色浅一档（PCL Color3）。
    pub primary_light: Color32,
    /// 主色更浅（PCL Color4）。
    pub primary_soft: Color32,
    /// 主色背景（PCL Color7/8）。
    pub primary_bg: Color32,
    /// 主文本。
    pub text: Color32,
    /// 次要文本。
    pub text_dim: Color32,
    /// 更弱的文本。
    pub text_faint: Color32,
    /// 成功。
    pub success: Color32,
    /// 警告。
    pub warning: Color32,
    /// 错误。
    pub danger: Color32,
    /// 阴影色。
    pub shadow: Color32,
}

/// 亮色主题。
pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(245, 248, 253),
    panel: Color32::from_rgb(255, 255, 255),
    card: Color32::from_rgb(255, 255, 255),
    card_hover: Color32::from_rgb(240, 246, 255),
    border: Color32::from_rgb(226, 233, 244),
    primary: Color32::from_rgb(11, 91, 203),
    primary_light: Color32::from_rgb(19, 112, 243),
    primary_soft: Color32::from_rgb(72, 144, 245),
    primary_bg: Color32::from_rgb(234, 242, 254),
    text: Color32::from_rgb(32, 38, 48),
    text_dim: Color32::from_rgb(110, 120, 135),
    text_faint: Color32::from_rgb(160, 170, 185),
    success: Color32::from_rgb(33, 177, 33),
    warning: Color32::from_rgb(240, 160, 20),
    danger: Color32::from_rgb(255, 53, 11),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 18),
};

/// 暗色主题。
pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(24, 26, 30),
    panel: Color32::from_rgb(32, 35, 41),
    card: Color32::from_rgb(38, 42, 49),
    card_hover: Color32::from_rgb(48, 53, 62),
    border: Color32::from_rgb(52, 58, 68),
    primary: Color32::from_rgb(72, 144, 245),
    primary_light: Color32::from_rgb(110, 168, 250),
    primary_soft: Color32::from_rgb(150, 192, 249),
    primary_bg: Color32::from_rgb(38, 52, 76),
    text: Color32::from_rgb(232, 236, 242),
    text_dim: Color32::from_rgb(150, 160, 175),
    text_faint: Color32::from_rgb(110, 118, 130),
    success: Color32::from_rgb(60, 200, 90),
    warning: Color32::from_rgb(250, 180, 60),
    danger: Color32::from_rgb(255, 90, 60),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 60),
};

/// 取主题。
pub fn palette(dark: bool) -> Palette {
    if dark {
        DARK
    } else {
        LIGHT
    }
}

/// 常用圆角。
pub const RADIUS_CARD: CornerRadius = CornerRadius::same(10);
pub const RADIUS_ITEM: CornerRadius = CornerRadius::same(8);
pub const RADIUS_BUTTON: CornerRadius = CornerRadius::same(6);
pub const RADIUS_SMALL: CornerRadius = CornerRadius::same(4);

/// 候选的中文字体路径。
const CJK_CANDIDATES: &[&str] = &[
    // Linux
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/arphic/uming.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
    // Windows
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\msyh.ttf",
    "C:\\Windows\\Fonts\\simhei.ttf",
    "C:\\Windows\\Fonts\\simsun.ttc",
    "C:\\Windows\\Fonts\\Deng.ttf",
    // macOS
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Light.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
    "/System/Library/Fonts/Supplemental/Songti.ttc",
];

/// 查找并加载一个可用的中文字体。
pub fn load_cjk_font() -> Option<(String, Vec<u8>)> {
    // 允许用户通过环境变量指定
    if let Ok(path) = std::env::var("BCL_FONT") {
        if let Ok(data) = std::fs::read(&path) {
            return Some((path, data));
        }
    }
    for path in CJK_CANDIDATES {
        if let Ok(data) = std::fs::read(path) {
            if data.len() > 1024 {
                return Some((path.to_string(), data));
            }
        }
    }
    None
}

/// 安装字体与全局样式。
pub fn install(ctx: &egui::Context, dark: bool) {
    install_fonts(ctx);
    apply_style(ctx, dark);
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    if let Some((name, data)) = load_cjk_font() {
        log::info!("加载中文字体：{name}");
        fonts.font_data.insert(
            "cjk".to_owned(),
            std::sync::Arc::new(FontData::from_owned(data)),
        );

        // 放在默认字体之后作为回退：拉丁字母用默认字体更好看，中文落到 CJK 字体
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("cjk".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("cjk".to_owned());
    } else {
        log::warn!("没有找到中文字体，界面中文可能显示为方块");
    }

    ctx.set_fonts(fonts);
}

fn apply_style(ctx: &egui::Context, dark: bool) {
    let p = palette(dark);

    ctx.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });

    ctx.all_styles_mut(|style| {
        style.visuals = build_visuals(dark, p);

        // 控件圆角
        let w = &mut style.visuals.widgets;
        w.noninteractive.corner_radius = RADIUS_ITEM;
        w.inactive.corner_radius = RADIUS_ITEM;
        w.hovered.corner_radius = RADIUS_ITEM;
        w.active.corner_radius = RADIUS_ITEM;
        w.open.corner_radius = RADIUS_ITEM;

        // bg_fill 给滑块轨道/滚动条用，weak_bg_fill 给按钮用
        w.inactive.bg_fill = p.border;
        w.inactive.weak_bg_fill = p.card;
        w.inactive.bg_stroke = Stroke::new(1.0, p.border);
        w.inactive.fg_stroke = Stroke::new(1.0, p.text);

        w.hovered.bg_fill = p.primary_soft;
        w.hovered.weak_bg_fill = p.card_hover;
        w.hovered.bg_stroke = Stroke::new(1.0, p.primary_soft);
        w.hovered.fg_stroke = Stroke::new(1.0, p.primary);

        w.active.bg_fill = p.primary;
        w.active.weak_bg_fill = p.primary_bg;
        w.active.bg_stroke = Stroke::new(1.0, p.primary);
        w.active.fg_stroke = Stroke::new(1.0, p.primary);

        // open 用于窗口标题栏与弹出层（egui 用 open.weak_bg_fill 画标题栏）
        w.open.bg_fill = p.card;
        w.open.weak_bg_fill = p.card;
        w.open.fg_stroke = Stroke::new(1.0, p.text);
        w.open.bg_stroke = Stroke::new(1.0, p.primary_soft);

        // 窗口标题栏（egui 用 noninteractive 的 bg_fill）
        w.noninteractive.bg_fill = p.panel;
        w.noninteractive.weak_bg_fill = p.panel;
        w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);

        style.visuals.selection.bg_fill = p.primary_soft;
        style.visuals.selection.stroke = Stroke::new(1.0, p.primary);
        style.visuals.hyperlink_color = p.primary;
        style.visuals.override_text_color = Some(p.text);

        // 间距
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.window_margin = egui::Margin::same(12);
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.interact_size.y = 26.0;
        style.spacing.slider_width = 210.0;

        // 字体尺寸
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(20.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
    });
}

/// 按调色板构造 `Visuals`。
fn build_visuals(dark: bool, p: Palette) -> egui::Visuals {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.faint_bg_color = p.primary_bg;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.extreme_bg_color = if dark {
        Color32::from_rgb(20, 22, 26)
    } else {
        Color32::from_rgb(238, 242, 248)
    };
    v
}

// ---------------------------------------------------------------------------
// 图标
// ---------------------------------------------------------------------------

/// 侧栏图标种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Layers,
    Download,
    Sliders,
    Info,
    Link,
}

/// 用 painter 画一个矢量小图标（不依赖字体里的符号，跨平台稳定）。
pub fn draw_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let stroke = Stroke::new(1.8, color);

    match icon {
        Icon::Play => {
            // 三角形
            let r = s * 0.32;
            let pts = vec![
                egui::pos2(c.x - r * 0.75, c.y - r),
                egui::pos2(c.x - r * 0.75, c.y + r),
                egui::pos2(c.x + r, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Layers => {
            // 三个错开的圆角矩形
            for i in 0..3 {
                let off = egui::vec2(i as f32 * 1.5, i as f32 * -3.0);
                let r = egui::Rect::from_center_size(c + off, egui::vec2(s * 0.6, s * 0.32));
                painter.rect_stroke(
                    r,
                    CornerRadius::same(2),
                    Stroke::new(1.4, color.gamma_multiply(1.0 - i as f32 * 0.25)),
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Download => {
            // 向下箭头 + 托盘
            painter.line_segment(
                [
                    egui::pos2(c.x, c.y - s * 0.32),
                    egui::pos2(c.x, c.y + s * 0.14),
                ],
                stroke,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - s * 0.18, c.y + s * 0.04),
                    egui::pos2(c.x + s * 0.18, c.y + s * 0.04),
                    egui::pos2(c.x, c.y + s * 0.26),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment(
                [
                    egui::pos2(c.x - s * 0.30, c.y + s * 0.32),
                    egui::pos2(c.x + s * 0.30, c.y + s * 0.32),
                ],
                stroke,
            );
        }
        Icon::Sliders => {
            // 三条带滑块的横线
            for (i, y) in [-0.26f32, 0.0, 0.26].iter().enumerate() {
                let y = c.y + y * s;
                painter.line_segment(
                    [egui::pos2(c.x - s * 0.32, y), egui::pos2(c.x + s * 0.32, y)],
                    Stroke::new(1.4, color),
                );
                let knob_x = c.x + s * if i % 2 == 0 { -0.12 } else { 0.12 };
                painter.circle_filled(egui::pos2(knob_x, y), s * 0.075, color);
            }
        }
        Icon::Link => {
            // 两个圆点 + 一条连线
            painter.circle_filled(egui::pos2(c.x - s * 0.22, c.y), s * 0.12, color);
            painter.circle_filled(egui::pos2(c.x + s * 0.22, c.y), s * 0.12, color);
            painter.line_segment(
                [
                    egui::pos2(c.x - s * 0.10, c.y),
                    egui::pos2(c.x + s * 0.10, c.y),
                ],
                Stroke::new(1.6, color),
            );
        }
        Icon::Info => {
            painter.circle_stroke(c, s * 0.32, stroke);
            painter.circle_filled(egui::pos2(c.x, c.y - s * 0.14), s * 0.045, color);
            painter.line_segment(
                [
                    egui::pos2(c.x, c.y - s * 0.02),
                    egui::pos2(c.x, c.y + s * 0.18),
                ],
                stroke,
            );
        }
    }
}
