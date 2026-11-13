//! 主题：Material You 动态色彩 + Apple 式动效。
//!
//! 三件事：
//! 1. **色彩引擎**：把种子色转到 OKLCH，按"色调"（tone 0~100）生成整条色阶。
//!    Material You 的核心就是这个 —— 所有表面同色系、只差明度。
//! 2. **层级**：`surface_container_lowest .. highest` 五档，用明度而非描边表达高度。
//! 3. **形状与动效**：连续圆角（superellipse）、弹性悬浮。

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use std::sync::Mutex;

// ---------------------------------------------------------------------------
// 形状 / 动效令牌
// ---------------------------------------------------------------------------

/// 卡片圆角（连续圆角的外接半径）。
pub const SQUIRCLE_CARD: f32 = 20.0;
/// 小控件圆角。
pub const SQUIRCLE_ITEM: f32 = 14.0;
/// 按钮圆角。
pub const SQUIRCLE_BUTTON: f32 = 13.0;
/// 底部面板顶部圆角。
pub const SQUIRCLE_SHEET: f32 = 28.0;

/// 保留给 egui 内置控件用。
pub const RADIUS_CARD: CornerRadius = CornerRadius::same(20);
pub const RADIUS_ITEM: CornerRadius = CornerRadius::same(14);
pub const RADIUS_BUTTON: CornerRadius = CornerRadius::same(13);
pub const RADIUS_SMALL: CornerRadius = CornerRadius::same(9);

/// 快速动效（悬停反馈）。
pub const MOTION_FAST: f32 = 0.10;
/// 常规动效（展开 / 切换）。
pub const MOTION_BASE: f32 = 0.22;

// ---------------------------------------------------------------------------
// 色彩引擎：sRGB ↔ Oklab ↔ OKLCH
// ---------------------------------------------------------------------------

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// sRGB → OKLCH（L 0~1，C 约 0~0.4，H 角度）。
pub fn to_oklch(color: Color32) -> (f64, f64, f64) {
    let r = srgb_to_linear(color.r() as f64 / 255.0);
    let g = srgb_to_linear(color.g() as f64 / 255.0);
    let b = srgb_to_linear(color.b() as f64 / 255.0);

    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    let big_l = 0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_;
    let a = 1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_;
    let bb = 0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_;

    let c = (a * a + bb * bb).sqrt();
    let mut h = bb.atan2(a).to_degrees();
    if h < 0.0 {
        h += 360.0;
    }
    (big_l, c, h)
}

fn oklab_to_linear(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    (
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3,
    )
}

fn in_gamut(rgb: (f64, f64, f64)) -> bool {
    let eps = 1e-4;
    rgb.0 >= -eps
        && rgb.0 <= 1.0 + eps
        && rgb.1 >= -eps
        && rgb.1 <= 1.0 + eps
        && rgb.2 >= -eps
        && rgb.2 <= 1.0 + eps
}

/// OKLCH → sRGB（超出色域时逐步降彩度）。
pub fn from_oklch(l: f64, c: f64, h_deg: f64) -> Color32 {
    let h = h_deg.to_radians();
    let mut chroma = c;
    let mut rgb = oklab_to_linear(l, chroma * h.cos(), chroma * h.sin());

    // 简单色域映射：二分降彩度
    if !in_gamut(rgb) {
        let mut lo = 0.0;
        let mut hi = chroma;
        for _ in 0..18 {
            chroma = (lo + hi) / 2.0;
            rgb = oklab_to_linear(l, chroma * h.cos(), chroma * h.sin());
            if in_gamut(rgb) {
                lo = chroma;
            } else {
                hi = chroma;
            }
        }
        rgb = oklab_to_linear(l, lo * h.cos(), lo * h.sin());
    }

    let to_u8 = |v: f64| {
        (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(to_u8(rgb.0), to_u8(rgb.1), to_u8(rgb.2))
}

/// 取某条色阶在指定"色调"上的颜色。
///
/// `chroma_peak` 是这条色阶的最大彩度，`peak_tone` 是彩度最高的亮度位置。
/// Material 的 primary 色阶在 tone≈45 附近最饱和，中性色则几乎不饱和。
fn tone(hue: f64, chroma_peak: f64, peak_tone: f64, t: f64) -> Color32 {
    // 以 peak_tone 为中心的钟形彩度曲线
    let d = (t - peak_tone) / 55.0;
    let bell = (1.0 - d * d).max(0.0);
    let chroma = chroma_peak * bell;

    // OKLab 的 L 和感知亮度近似线性，tonal 直接映射
    let l = (t / 100.0).clamp(0.0, 1.0);
    from_oklch(l, chroma, hue)
}

/// 解析 `#RRGGBB` / `RRGGBB`。
pub fn parse_hex(hex: &str) -> Option<Color32> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

// ---------------------------------------------------------------------------
// 调色板
// ---------------------------------------------------------------------------

/// 一套主题色。字段名沿用旧版，页面代码无需改动即可换肤。
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    // ---- 旧字段（兼容） ----
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub border: Color32,
    pub primary: Color32,
    pub primary_light: Color32,
    pub primary_soft: Color32,
    pub primary_bg: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub shadow: Color32,

    // ---- Material You 层级 ----
    pub surface_lowest: Color32,
    pub surface_low: Color32,
    pub surface: Color32,
    pub surface_high: Color32,
    pub surface_highest: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    /// 浮层（液态玻璃）填充，带透明度。
    pub glass: Color32,
    /// 不透明玻璃：半透明玻璃叠在底色上的合成结果。
    ///
    /// egui 没有背景模糊，纯半透明浮层会让下方文字透上来，
    /// 大面积面板（底部 sheet）必须用这个不透明版本。
    pub glass_solid: Color32,
    /// 玻璃高光。
    pub glass_edge: Color32,
    /// 主色的柔和光晕。
    pub glow: Color32,
    pub dark: bool,
}

/// 内置种子（Material You 动态来源）。
pub const SEEDS: &[(&str, &str)] = &[
    ("蓝", "#0B5BCB"),
    ("靛", "#5B5BD6"),
    ("青", "#0E8C8C"),
    ("绿", "#2E7D4F"),
    ("琥珀", "#B26A00"),
    ("玫瑰", "#B3325B"),
];

const DEFAULT_SEED: &str = "#0B5BCB";

static SEED: Mutex<Option<String>> = Mutex::new(None);
/// 缓存最近一次生成的调色板，避免每帧重复计算。
static CACHE: Mutex<Option<((String, bool), Palette)>> = Mutex::new(None);

/// 设置当前种子色（非法值会被忽略）。
pub fn set_seed(hex: &str) {
    if parse_hex(hex).is_none() {
        return;
    }
    *SEED.lock().unwrap() = Some(hex.to_string());
    *CACHE.lock().unwrap() = None;
}

/// 当前种子。
pub fn seed() -> String {
    SEED.lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| DEFAULT_SEED.to_string())
}

fn seed_oklch() -> (f64, f64, f64) {
    let seed = parse_hex(&seed()).unwrap_or_else(|| Color32::from_rgb(11, 91, 203));
    to_oklch(seed)
}

/// 生成调色板。
pub fn palette(dark: bool) -> Palette {
    let key = (seed(), dark);
    if let Some(cached) = CACHE.lock().unwrap().as_ref() {
        if cached.0 == key {
            return cached.1;
        }
    }

    let (_, seed_chroma, hue) = seed_oklch();
    // 主色阶彩度：种子本身太灰时给个下限
    let chroma_primary = seed_chroma.clamp(0.07, 0.20);

    let p = build(dark, hue, chroma_primary);
    *CACHE.lock().unwrap() = Some((key, p));
    p
}

fn build(dark: bool, hue: f64, chroma_primary: f64) -> Palette {
    // 中性色阶带一点点种子色调（Material You 的"染色中性"）
    let chroma_neutral = 0.006 + chroma_primary * 0.05;
    let n = |t: f64| tone(hue, chroma_neutral, 50.0, t);
    // 主色阶
    let pr = |t: f64| tone(hue, chroma_primary, 45.0, t);
    // 误差色固定红
    let err = |t: f64| tone(25.0, 0.16, 45.0, t);
    // 成功 / 警告
    let ok = |t: f64| tone(150.0, 0.13, 45.0, t);
    let warn = |t: f64| tone(75.0, 0.14, 50.0, t);

    if dark {
        Palette {
            bg: n(6.0),
            panel: n(10.0),
            card: n(13.0),
            card_hover: n(18.0),
            border: Color32::TRANSPARENT,
            primary: pr(80.0),
            primary_light: pr(88.0),
            primary_soft: pr(70.0),
            primary_bg: pr(26.0),
            text: n(92.0),
            text_dim: n(76.0),
            text_faint: n(60.0),
            success: ok(80.0),
            warning: warn(82.0),
            danger: err(80.0),
            shadow: Color32::from_black_alpha(90),

            surface_lowest: n(4.0),
            surface_low: n(10.0),
            surface: n(6.0),
            surface_high: n(18.0),
            surface_highest: n(23.0),
            on_primary: pr(18.0),
            primary_container: pr(30.0),
            on_primary_container: pr(92.0),
            glass: Color32::from_rgba_unmultiplied(38, 40, 48, 200),
            glass_solid: n(17.0),
            glass_edge: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            glow: pr(60.0),
            dark,
        }
    } else {
        Palette {
            bg: n(94.5),
            panel: n(100.0),
            card: n(100.0),
            card_hover: n(96.0),
            border: Color32::TRANSPARENT,
            primary: pr(42.0),
            primary_light: pr(52.0),
            primary_soft: pr(72.0),
            primary_bg: pr(93.0),
            text: n(12.0),
            text_dim: n(38.0),
            text_faint: n(58.0),
            success: ok(40.0),
            warning: warn(46.0),
            danger: err(46.0),
            shadow: Color32::from_black_alpha(18),

            surface_lowest: n(100.0),
            surface_low: n(97.5),
            surface: n(93.0),
            surface_high: n(91.0),
            surface_highest: n(88.0),
            on_primary: pr(100.0),
            primary_container: pr(92.0),
            on_primary_container: pr(16.0),
            glass: Color32::from_rgba_unmultiplied(255, 255, 255, 205),
            glass_solid: n(100.0),
            glass_edge: Color32::from_black_alpha(12),
            glow: pr(72.0),
            dark,
        }
    }
}

// ---------------------------------------------------------------------------
// 字体
// ---------------------------------------------------------------------------

const CJK_CANDIDATES: &[&str] = &[
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/arphic/uming.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\msyh.ttf",
    "C:\\Windows\\Fonts\\simhei.ttf",
    "C:\\Windows\\Fonts\\simsun.ttc",
    "C:\\Windows\\Fonts\\Deng.ttf",
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Light.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
    "/System/Library/Fonts/Supplemental/Songti.ttc",
];

/// 查找一个可用的中文字体。
pub fn load_cjk_font() -> Option<(String, Vec<u8>)> {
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

        let w = &mut style.visuals.widgets;
        for widget in [
            &mut w.noninteractive,
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
        ] {
            widget.corner_radius = RADIUS_BUTTON;
            // 无描边：层级完全靠填充色差
            widget.bg_stroke = Stroke::NONE;
        }

        w.noninteractive.bg_fill = p.surface;
        w.noninteractive.weak_bg_fill = p.surface;
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);

        w.inactive.bg_fill = p.surface_highest;
        w.inactive.weak_bg_fill = p.surface_high;
        w.inactive.fg_stroke = Stroke::new(1.0, p.text);

        w.hovered.bg_fill = p.surface_highest;
        w.hovered.weak_bg_fill = p.surface_highest;
        w.hovered.fg_stroke = Stroke::new(1.0, p.primary);

        w.active.bg_fill = p.primary_container;
        w.active.weak_bg_fill = p.primary_container;
        w.active.fg_stroke = Stroke::new(1.0, p.on_primary_container);

        w.open.bg_fill = p.surface_high;
        w.open.weak_bg_fill = p.surface_high;
        w.open.fg_stroke = Stroke::new(1.0, p.text);

        style.visuals.selection.bg_fill = p.primary_container;
        style.visuals.selection.stroke = Stroke::new(1.0, p.primary);
        style.visuals.hyperlink_color = p.primary;
        style.visuals.override_text_color = Some(p.text);
        style.visuals.window_corner_radius = RADIUS_CARD;
        style.visuals.menu_corner_radius = RADIUS_ITEM;

        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(14);
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.interact_size.y = 30.0;
        style.spacing.slider_width = 200.0;

        // 滚动条：浮动胶囊，淡灰半透明（默认的 fg_stroke 会被染成纯黑）
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.foreground_color = false;
        scroll.bar_width = 7.0;
        scroll.floating_width = 4.0;
        scroll.handle_min_length = 28.0;
        scroll.bar_inner_margin = 4.0;
        scroll.floating_allocated_width = 0.0;
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_handle_opacity = 0.35;
        scroll.interact_handle_opacity = 0.7;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        style.spacing.scroll = scroll;

        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(22.0)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
    });
}

fn build_visuals(dark: bool, p: Palette) -> egui::Visuals {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.bg;
    v.window_fill = p.surface_high;
    v.faint_bg_color = p.surface_high;
    v.extreme_bg_color = p.surface_highest;
    v.window_stroke = Stroke::NONE;
    v.window_corner_radius = RADIUS_CARD;
    v.menu_corner_radius = RADIUS_ITEM;
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: if dark {
            Color32::from_black_alpha(120)
        } else {
            Color32::from_black_alpha(28)
        },
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: if dark {
            Color32::from_black_alpha(100)
        } else {
            Color32::from_black_alpha(22)
        },
    };
    v
}

// ---------------------------------------------------------------------------
// 图标
// ---------------------------------------------------------------------------

/// 侧栏图标种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Dashboard,
    Play,
    Layers,
    Download,
    Link,
    Sliders,
    Info,
    Search,
}

/// 用 painter 画矢量小图标（不依赖字体符号，跨平台稳定）。
pub fn draw_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let stroke = Stroke::new(1.7, color);

    match icon {
        Icon::Dashboard => {
            // 四个小方块（仪表盘）
            let gap = s * 0.06;
            let size = (s * 0.30 - gap).max(1.0);
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let center =
                    egui::pos2(c.x + dx * (size / 2.0 + gap), c.y + dy * (size / 2.0 + gap));
                let r = egui::Rect::from_center_size(center, egui::Vec2::splat(size));
                painter.rect_filled(r, CornerRadius::same(2), color.gamma_multiply(0.9));
            }
        }
        Icon::Play => {
            let r = s * 0.32;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - r * 0.75, c.y - r),
                    egui::pos2(c.x - r * 0.75, c.y + r),
                    egui::pos2(c.x + r, c.y),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Layers => {
            for i in 0..3 {
                let off = egui::vec2(i as f32 * 1.5, i as f32 * -3.0);
                let r = egui::Rect::from_center_size(c + off, egui::vec2(s * 0.6, s * 0.30));
                painter.rect_stroke(
                    r,
                    CornerRadius::same(3),
                    Stroke::new(1.3, color.gamma_multiply(1.0 - i as f32 * 0.22)),
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Download => {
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
        Icon::Link => {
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
        Icon::Sliders => {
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
        Icon::Search => {
            painter.circle_stroke(
                egui::pos2(c.x - s * 0.06, c.y - s * 0.06),
                s * 0.22,
                Stroke::new(1.7, color),
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + s * 0.10, c.y + s * 0.10),
                    egui::pos2(c.x + s * 0.28, c.y + s * 0.28),
                ],
                Stroke::new(1.9, color),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全局 SEED / CACHE 被多个测试共享，用一把锁串行化所有涉及 set_seed 的用例，
    /// 否则并发测试会互相覆盖种子导致随机失败（曾出现 invalid_seed_is_ignored 偶发挂）。
    static SEED_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn oklch_roundtrip_preserves_color() {
        for hex in ["#0B5BCB", "#2E7D4F", "#B3325B", "#808080"] {
            let c = parse_hex(hex).unwrap();
            let (l, ch, h) = to_oklch(c);
            let back = from_oklch(l, ch, h);
            let d = |a: u8, b: u8| (a as i32 - b as i32).abs();
            assert!(d(back.r(), c.r()) <= 2, "{hex} R 偏差过大");
            assert!(d(back.g(), c.g()) <= 2, "{hex} G 偏差过大");
            assert!(d(back.b(), c.b()) <= 2, "{hex} B 偏差过大");
        }
    }

    /// 感知亮度（OKLab 的 L），比单通道更可靠。
    fn lightness(c: Color32) -> f64 {
        to_oklch(c).0
    }

    #[test]
    fn tones_are_monotonic_in_lightness() {
        let low = tone(220.0, 0.15, 45.0, 20.0);
        let mid = tone(220.0, 0.15, 45.0, 60.0);
        let high = tone(220.0, 0.15, 45.0, 95.0);
        assert!(lightness(low) < lightness(mid), "tone20 应比 tone60 暗");
        assert!(lightness(mid) < lightness(high), "tone60 应比 tone95 暗");
    }

    #[test]
    fn light_surfaces_step_down_in_lightness() {
        let _g = SEED_LOCK.lock().unwrap();
        set_seed("#0B5BCB");
        let p = palette(false);
        // 浅色主题里层级越高越"浅"（越接近白）
        assert!(lightness(p.surface_lowest) >= lightness(p.surface_high));
        assert!(lightness(p.surface_high) >= lightness(p.surface_highest));
        // 文字比表面深
        assert!(lightness(p.text) < lightness(p.surface_lowest));
        // 无描边
        assert_eq!(p.border.a(), 0);
    }

    #[test]
    fn dark_surfaces_step_up_in_lightness() {
        let _g = SEED_LOCK.lock().unwrap();
        set_seed("#5B5BD6");
        let p = palette(true);
        assert!(lightness(p.surface_high) >= lightness(p.surface));
        assert!(lightness(p.text) > lightness(p.surface));
    }

    #[test]
    fn seed_changes_primary_hue() {
        let _g = SEED_LOCK.lock().unwrap();
        set_seed("#2E7D4F");
        let green = palette(false).primary;
        set_seed("#B3325B");
        let rose = palette(false).primary;
        assert!(green.g() > green.r(), "绿色种子应当得到偏绿的 primary");
        assert!(rose.r() > rose.g(), "玫瑰种子应当得到偏红的 primary");
    }

    #[test]
    fn invalid_seed_is_ignored() {
        let _g = SEED_LOCK.lock().unwrap();
        set_seed("#0B5BCB");
        let before = palette(false).primary;
        set_seed("not-a-color");
        assert_eq!(palette(false).primary, before);
    }

    #[test]
    fn parses_hex_with_and_without_hash() {
        assert_eq!(parse_hex("#0B5BCB"), parse_hex("0B5BCB"));
        assert_eq!(parse_hex("#0b5bcb"), Some(Color32::from_rgb(11, 91, 203)));
        assert_eq!(parse_hex("#fff"), None);
    }
}
