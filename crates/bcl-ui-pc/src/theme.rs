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
/// 小控件（窗口按钮等）圆角。
pub const SQUIRCLE_SMALL: f32 = 9.0;
/// 窗口 / 顶栏 / 侧栏 / 底部面板统一的圆角。
///
/// 窗口边缘和这几块大表面使用同一曲率，圆角看起来是"一套"的。
pub const SQUIRCLE_WINDOW: f32 = 24.0;

/// 页面内容四周、以及大卡片之间的统一间隔。
pub const PAGE_GAP: f32 = 12.0;
/// 卡片内部小组件之间的间隔（输入框 / 按钮 / 文本之间）。
pub const GAP_MD: f32 = 12.0;
/// 标签与它所标注的控件之间的间隔。
pub const GAP_SM: f32 = 8.0;
/// 底部面板顶部圆角（与窗口保持一致）。
pub const SQUIRCLE_SHEET: f32 = SQUIRCLE_WINDOW;

// ---------------------------------------------------------------------------
// 排版 / 间距令牌（模块化字号 + 8dp 节奏）
//
// 来源：ui-ux-pro-max「Minimalism & Swiss Style」+ UX「Font Size Scale」：
// 统一有节制的字号阶梯，避免任意字号造成层级噪声；间距以 4/8 为基数。
// ---------------------------------------------------------------------------

/// 应用名 / 大号展示文本（仅用于品牌展示区）。
pub const FONT_DISPLAY: f32 = 28.0;
/// 页面标题（所有一级页面统一）。
pub const FONT_TITLE: f32 = 22.0;
/// 区块标题 / 卡片主标题。
pub const FONT_SECTION: f32 = 16.0;
/// 正文 / 按钮 / 输入框。
pub const FONT_BODY: f32 = 14.0;
/// 说明文字 / 时间戳 / 版本号。
pub const FONT_CAPTION: f32 = 12.0;

/// 4dp 基准间距（紧凑图标与标签）。
pub const SPACE_4: f32 = 4.0;
/// 8dp 标准控件间隔。
pub const SPACE_8: f32 = 8.0;
/// 12dp 卡片内部间隔。
pub const SPACE_12: f32 = 12.0;
/// 16dp 区段间隔。
pub const SPACE_16: f32 = 16.0;
/// 24dp 大区块间隔。
pub const SPACE_24: f32 = 24.0;
/// 32dp 强调型控件高度（如带标签的圆点切换）。
pub const SPACE_32: f32 = 32.0;

// ---------------------------------------------------------------------------
// 控件尺寸
// ---------------------------------------------------------------------------
// 按钮只允许这三档高度。以前每个函数各写一个 28/32/36/44，
// 结果是同一行里主按钮 36、次要按钮 32，高矮差 4px 一眼就能看出来。

/// 行内小按钮（列表行操作、卡片右上角）。
pub const BTN_H_SM: f32 = 28.0;
/// 标准按钮：主按钮 / 次要按钮 / 危险按钮统一此高度。
pub const BTN_H: f32 = 36.0;
/// 大号主操作（启动游戏）。
pub const BTN_H_LG: f32 = 44.0;
/// 标签栏（`seg_button`）：不跟按钮等高，紧凑一档。
pub const TAB_H: f32 = 30.0;

/// 标准按钮的水平内边距与字号。
pub const BTN_PAD_X: f32 = 18.0;
pub const BTN_FONT: f32 = 14.0;
/// 行内小按钮的水平内边距。
pub const BTN_PAD_X_SM: f32 = 16.0;

/// 保留给 egui 内置控件用。
pub const RADIUS_CARD: CornerRadius = CornerRadius::same(20);
pub const RADIUS_ITEM: CornerRadius = CornerRadius::same(14);
pub const RADIUS_BUTTON: CornerRadius = CornerRadius::same(13);
pub const RADIUS_SMALL: CornerRadius = CornerRadius::same(9);

/// 快速动效（悬停反馈）：150ms，肉眼可感知但仍利落。
pub const MOTION_FAST: f32 = 0.15;
/// 常规动效（展开 / 切换）：320ms，比原来 220ms 更明显。
pub const MOTION_BASE: f32 = 0.32;

/// 加载器版本抽屉的最大可视高度（约 280px，内部滚动），
/// 保证加载器再多也能在卡片内逐条查看，不会把底部按钮顶出窗口。
pub const LOADER_DRAWER_MAX_H: f32 = 280.0;
/// 加载骨架单行的高度（与版本行同节奏）。
pub const SKELETON_ROW_H: f32 = 40.0;
/// 抽屉骨架占位行数（在版本尚未到达时给出稳定的加载区域）。
pub const SKELETON_ROWS: usize = 4;
/// 安装配置页底部粘性操作条预留高度（含上下留白）。
///
/// 620px 高的窗口里，标题 + 顶部栏目 + 列表滚动区 + 本操作条都能完整显示，
/// 「开始下载」不再被窗口下沿裁切。
pub const STICKY_ACTION_H: f32 = 76.0;
/// 粘性操作条与窗口底边之间的安全留白。
pub const STICKY_ACTION_BOTTOM_GAP: f32 = 12.0;

/// 列表卡片的标准内边距（8dp 节奏）。
///
/// 通用 `widgets::card` 仍使用更紧凑的 14px 以兼容既有页面；
/// 下载页这种以行卡片为主的页面改用本令牌，获得更均匀的呼吸感。
pub const CARD_PAD: f32 = SPACE_16;

/// 选中卡片的高亮底色（带主题自适应透明度）。
pub fn selected_fill(p: &Palette) -> Color32 {
    if p.dark {
        p.primary_container.gamma_multiply(0.55)
    } else {
        p.primary_bg
    }
}

/// 选中卡片的强调描边（浅色稍淡、深色更亮，保证两种主题下都能辨识）。
pub fn selected_stroke(p: &Palette) -> Color32 {
    if p.dark {
        p.primary_light.gamma_multiply(0.85)
    } else {
        p.primary
    }
}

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

    // Material 的 tone 是 CIELAB 的 L*（0~100），不能直接当 OKLab 的 L 用：
    // 直接映射会把深色压成纯黑（tone 6 → RGB 1），黑色投影就没有可见的落脚点。
    // 先 L* → 线性亮度 Y，再转 OKLab L（中性色下 L = Y^(1/3)）。
    let l_star = t.clamp(0.0, 100.0);
    let y = if l_star > 8.0 {
        ((l_star + 16.0) / 116.0).powi(3)
    } else {
        l_star / 903.3
    };
    from_oklch(y.cbrt(), chroma, hue)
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
    /// 主色的柔和光晕。
    pub glow: Color32,
    pub dark: bool,
}

/// 卡片细描边（PCL 式白卡边界）。
///
/// 浅色下用文字的极低透明度做一条灰线，深色下用很淡的白色，
/// 比引入一套新的中性色阶更省事，也不破坏 Material 的明度分层。
pub fn hairline(p: &Palette) -> Color32 {
    if p.dark {
        Color32::from_white_alpha(12)
    } else {
        let t = p.text_faint;
        Color32::from_rgba_unmultiplied(t.r(), t.g(), t.b(), 30)
    }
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
            // 小号说明文字仍需 >=4.5:1；从 60 提到 70，避免暗色卡片上发糊。
            text_faint: n(70.0),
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
            // 浅色下 n(58) 对白卡约 3:1，不满足 12px 正文 4.5:1；提到 n(45)。
            text_faint: n(45.0),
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

/// 安装字体与全局样式。只在启动时调用一次。
pub fn install(ctx: &egui::Context, dark: bool) {
    install_fonts(ctx);
    apply_theme(ctx, dark);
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

/// 只应用配色与样式，不重新加载字体。
///
/// 主题开关、主题色切换都走这里：重复读取字体文件并重建字体图集
/// 会让界面卡顿并闪一下，而且对换色没有任何帮助。
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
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
        // 可点击控件统一显示手型光标（自绘控件在 hover_press 里单独设置）
        style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
        style.visuals.window_corner_radius = RADIUS_CARD;
        style.visuals.menu_corner_radius = RADIUS_ITEM;

        style.spacing.item_spacing = egui::vec2(SPACE_8, SPACE_8);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(14);
        style.spacing.menu_margin = egui::Margin::same(8);
        // 触控/点击目标最小高度（桌面 28，移动端由平台规范另行保证）。
        style.spacing.interact_size.y = 28.0;
        style.spacing.slider_width = 200.0;

        // 滚动条：浮动胶囊，淡灰半透明（默认的 fg_stroke 会被染成纯黑）
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.foreground_color = false;
        scroll.bar_width = 4.0;
        scroll.floating_width = 2.5;
        scroll.handle_min_length = 28.0;
        scroll.bar_inner_margin = 4.0;
        // 滚动条通道：左右都不额外留白。
        // 卡片的右边距交给页面外层统一控制（与服务器页等无滚动页面保持一致），
        // 浮动滚动条直接叠在卡片右内边距里，不再把内容整体往里挤。
        scroll.content_margin = egui::Margin {
            left: 0,
            right: 0,
            top: 0,
            bottom: 0,
        };
        scroll.floating_allocated_width = 0.0;
        scroll.bar_outer_margin = 4.0;
        // 静止时完全隐藏，滚动或悬停时才浮现，
        // 否则会在大圆角卡片右缘内侧留下一条细线
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_handle_opacity = 0.35;
        scroll.interact_handle_opacity = 0.7;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        // 滚动区上下边缘渐隐：顶部/底部有剩余内容时，
        // 内容会溶进所在表面的底色，而不是被硬裁断。
        // 强度 1.0：贴边那一行完全不透明，卡片被裁断的轮廓不会露出来。
        scroll.fade.strength = 1.0;
        scroll.fade.size = 20.0;
        style.spacing.scroll = scroll;

        // 模块化字号阶梯：标题 / 正文 / 按钮 / 说明 / 等宽，禁止页面各自造字号。
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(FONT_TITLE)),
            (TextStyle::Body, FontId::proportional(FONT_BODY)),
            (TextStyle::Button, FontId::proportional(FONT_BODY)),
            (TextStyle::Small, FontId::proportional(FONT_CAPTION)),
            (TextStyle::Monospace, FontId::monospace(FONT_CAPTION)),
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
    /// 下载任务清单。
    Tasks,
    Link,
    Sliders,
    Info,
    Search,
    /// 收藏星标。
    Star,
    /// 成功 / 就绪。
    Check,
    /// 失败 / 冲突。
    Cross,
    /// 暂停（音乐播放器）。
    Pause,
    /// 音乐。
    Music,
    /// 浅色模式（太阳）。
    Sun,
    /// 深色模式（月牙）。
    Moon,
}

/// 用 painter 画矢量小图标（不依赖字体符号，跨平台稳定）。
pub fn draw_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    // 全组图标统一 1.6px 描边、统一"线框"语言：
    // 早先实心方块 / 实心三角和其余描边图标混在一起，视觉重量不齐。
    let stroke = Stroke::new(1.6, color);

    match icon {
        Icon::Dashboard => {
            // 2×2 圆角方块网格（线框版）
            let cell = s * 0.28;
            let off = (cell + s * 0.08) / 2.0;
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let center = egui::pos2(c.x + dx * off, c.y + dy * off);
                let r = egui::Rect::from_center_size(center, egui::Vec2::splat(cell));
                painter.rect_stroke(r, CornerRadius::same(3), stroke, egui::StrokeKind::Middle);
            }
        }
        Icon::Play => {
            // 线框三角（圆角靠 miter 收在 1.6px，和其余图标同重量）
            let r = s * 0.30;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - r * 0.62, c.y - r),
                    egui::pos2(c.x - r * 0.62, c.y + r),
                    egui::pos2(c.x + r * 0.88, c.y),
                ],
                Color32::TRANSPARENT,
                stroke,
            ));
        }
        Icon::Layers => {
            for i in 0..3 {
                let off = egui::vec2(i as f32 * 1.5, i as f32 * -3.0);
                let r = egui::Rect::from_center_size(c + off, egui::vec2(s * 0.6, s * 0.30));
                painter.rect_stroke(
                    r,
                    CornerRadius::same(3),
                    Stroke::new(1.6, color.gamma_multiply(1.0 - i as f32 * 0.25)),
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Download => {
            // 竖线 + 折角箭头 + 托盘，全描边，避免实心箭头压在细线上
            painter.line_segment(
                [
                    egui::pos2(c.x, c.y - s * 0.30),
                    egui::pos2(c.x, c.y + s * 0.12),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    egui::pos2(c.x - s * 0.16, c.y - s * 0.03),
                    egui::pos2(c.x, c.y + s * 0.14),
                    egui::pos2(c.x + s * 0.16, c.y - s * 0.03),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    egui::pos2(c.x - s * 0.30, c.y + s * 0.30),
                    egui::pos2(c.x + s * 0.30, c.y + s * 0.30),
                ],
                stroke,
            );
        }
        Icon::Tasks => {
            // 清单：圆角卡片 + 三行条目（首行带对勾圆点）
            let r = egui::Rect::from_center_size(c, egui::vec2(s * 0.62, s * 0.72));
            painter.rect_stroke(r, CornerRadius::same(3), stroke, egui::StrokeKind::Middle);
            for (i, dy) in [-0.18_f32, 0.02, 0.22].iter().enumerate() {
                let y = c.y + dy * s;
                let dot = egui::pos2(r.left() + s * 0.14, y);
                painter.circle_stroke(
                    dot,
                    s * 0.045,
                    Stroke::new(
                        1.4,
                        if i == 0 {
                            color
                        } else {
                            color.gamma_multiply(0.7)
                        },
                    ),
                );
                painter.line_segment(
                    [
                        egui::pos2(r.left() + s * 0.24, y),
                        egui::pos2(r.right() - s * 0.08, y),
                    ],
                    Stroke::new(
                        1.4,
                        if i == 0 {
                            color
                        } else {
                            color.gamma_multiply(0.7)
                        },
                    ),
                );
            }
        }
        Icon::Link => {
            painter.circle_stroke(egui::pos2(c.x - s * 0.21, c.y), s * 0.14, stroke);
            painter.circle_stroke(egui::pos2(c.x + s * 0.21, c.y), s * 0.14, stroke);
            painter.line_segment(
                [
                    egui::pos2(c.x - s * 0.07, c.y),
                    egui::pos2(c.x + s * 0.07, c.y),
                ],
                stroke,
            );
        }
        Icon::Sliders => {
            for (i, y) in [-0.26f32, 0.0, 0.26].iter().enumerate() {
                let y = c.y + y * s;
                painter.line_segment(
                    [egui::pos2(c.x - s * 0.32, y), egui::pos2(c.x + s * 0.32, y)],
                    stroke,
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
            painter.circle_stroke(egui::pos2(c.x - s * 0.06, c.y - s * 0.06), s * 0.22, stroke);
            painter.line_segment(
                [
                    egui::pos2(c.x + s * 0.10, c.y + s * 0.10),
                    egui::pos2(c.x + s * 0.28, c.y + s * 0.28),
                ],
                stroke,
            );
        }
        Icon::Star => {
            // 五角星用闭合折线描边：凹多边形填充在部分后端会糊成一块
            let r = s * 0.34;
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let rad = if i % 2 == 0 { r } else { r * 0.45 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                pts.push(egui::pos2(c.x + rad * a.cos(), c.y + rad * a.sin()));
            }
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.4, color)));
        }
        Icon::Check => {
            painter.add(egui::Shape::line(
                vec![
                    egui::pos2(c.x - s * 0.30, c.y + s * 0.02),
                    egui::pos2(c.x - s * 0.08, c.y + s * 0.24),
                    egui::pos2(c.x + s * 0.30, c.y - s * 0.22),
                ],
                Stroke::new(1.8, color),
            ));
        }
        Icon::Cross => {
            let r = s * 0.26;
            painter.add(egui::Shape::line(
                vec![egui::pos2(c.x - r, c.y - r), egui::pos2(c.x + r, c.y + r)],
                Stroke::new(1.8, color),
            ));
            painter.add(egui::Shape::line(
                vec![egui::pos2(c.x + r, c.y - r), egui::pos2(c.x - r, c.y + r)],
                Stroke::new(1.8, color),
            ));
        }
        Icon::Pause => {
            for dx in [-0.13f32, 0.13] {
                let x = c.x + s * dx;
                painter.line_segment(
                    [egui::pos2(x, c.y - s * 0.22), egui::pos2(x, c.y + s * 0.22)],
                    Stroke::new(2.0, color),
                );
            }
        }
        Icon::Music => {
            // 八分音符：符头 + 符干 + 符尾
            painter.circle_filled(egui::pos2(c.x - s * 0.14, c.y + s * 0.22), s * 0.11, color);
            painter.line_segment(
                [
                    egui::pos2(c.x - s * 0.05, c.y + s * 0.20),
                    egui::pos2(c.x - s * 0.05, c.y - s * 0.28),
                ],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    egui::pos2(c.x - s * 0.05, c.y - s * 0.28),
                    egui::pos2(c.x + s * 0.18, c.y - s * 0.18),
                    egui::pos2(c.x + s * 0.18, c.y + s * 0.06),
                ],
                stroke,
            ));
        }
        Icon::Sun => {
            // 圆心 + 八道短射线。顶栏按钮只有 14px，射线必须离圆足够远、
            // 描边再细一档，否则会糊成一个"齿轮"。
            let thin = Stroke::new(1.4, color);
            painter.circle_stroke(c, s * 0.16, thin);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (dx, dy) = (a.cos(), a.sin());
                painter.line_segment(
                    [
                        egui::pos2(c.x + dx * s * 0.35, c.y + dy * s * 0.35),
                        egui::pos2(c.x + dx * s * 0.48, c.y + dy * s * 0.48),
                    ],
                    thin,
                );
            }
        }
        Icon::Moon => {
            // 月牙 = 外圆减去右移的内圆。描出两段弧的轮廓：
            // 外弧绕左侧走 250°，内弧沿内圆左侧返回，形成缺口。
            let thin = Stroke::new(1.4, color);
            let pi = std::f32::consts::PI;
            let (r1, r2, d) = (s * 0.34, s * 0.28, s * 0.26);
            // 两圆交点：相对外圆圆心的 (ax, ±ay)
            let ax = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
            let ay = (r1 * r1 - ax * ax).max(0.0).sqrt();
            let half = ay.atan2(ax);
            let mut pts = Vec::with_capacity(40);
            for i in 0..=16 {
                let a = half + (2.0 * pi - 2.0 * half) * (i as f32 / 16.0);
                pts.push(egui::pos2(c.x + r1 * a.cos(), c.y + r1 * a.sin()));
            }
            // 内弧：交点在以 (c.x + d, c.y) 为心的圆上的角度
            let phi = ay.atan2(d - ax);
            let inner = egui::pos2(c.x + d, c.y);
            for i in 1..16 {
                let a = (pi + phi) - 2.0 * phi * (i as f32 / 16.0);
                pts.push(egui::pos2(inner.x + r2 * a.cos(), inner.y + r2 * a.sin()));
            }
            painter.add(egui::Shape::closed_line(pts, thin));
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
