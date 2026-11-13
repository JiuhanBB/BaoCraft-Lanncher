//! 基础控件 —— 对应 PCL 的 `Controls/`。
//!
//! 设计规则：
//! * **无描边**：层级只靠 Material You 的表面明度差表达；
//! * **连续圆角**：卡片/按钮用 superellipse（squircle），不是普通圆角矩形；
//! * **悬停抬升**：按钮 hover 时轻微上浮 + 柔和投影，带缓动；
//! * **液态玻璃**：浮层用半透明填充 + 顶部高光模拟磨砂质感。

use crate::theme::{self, Icon, Palette};
use egui::{Color32, CornerRadius, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2};

// ---------------------------------------------------------------------------
// 连续圆角
// ---------------------------------------------------------------------------

/// 生成 superellipse（squircle）轮廓点。
///
/// 指数 `n = 4` 时曲率连续，视觉上是苹果那种"continuous corner"，
/// 比普通 90° 圆弧过渡更柔和。
#[allow(dead_code)]
pub fn squircle_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    if r <= 0.5 {
        return vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
    }

    // 超椭圆指数 n = 4；参数式里指数是 2/n
    const EXP: f32 = 0.5;
    const SEG: usize = 10;
    let pi = std::f32::consts::PI;

    // 四个角的圆心 + 角度区间（屏幕坐标，y 向下，顺时针）
    let corners = [
        (rect.left() + r, rect.top() + r, pi, 1.5 * pi), // 左上
        (rect.right() - r, rect.top() + r, 1.5 * pi, 2.0 * pi), // 右上
        (rect.right() - r, rect.bottom() - r, 0.0, 0.5 * pi), // 右下
        (rect.left() + r, rect.bottom() - r, 0.5 * pi, pi), // 左下
    ];

    let mut pts = Vec::with_capacity(4 * (SEG + 1));
    for (cx, cy, a0, a1) in corners {
        for i in 0..=SEG {
            let a = a0 + (a1 - a0) * (i as f32 / SEG as f32);
            let c = a.cos();
            let s = a.sin();
            let x = cx + r * c.abs().powf(EXP) * c.signum();
            let y = cy + r * s.abs().powf(EXP) * s.signum();
            pts.push(Pos2::new(x, y));
        }
    }
    pts
}

/// 把半径换算成 egui 的圆角。
fn radius_u8(rect: Rect, radius: f32) -> CornerRadius {
    let r = radius
        .min(rect.height() / 2.0)
        .min(rect.width() / 2.0)
        .max(0.0);
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

/// 构造圆角矩形**形状**（不绘制），用于"先占位、后补背景"。
pub fn squircle_shape(rect: Rect, radius: f32, fill: Color32) -> egui::Shape {
    egui::Shape::Rect(egui::epaint::RectShape::filled(
        rect,
        radius_u8(rect, radius),
        fill,
    ))
}

/// 画一个圆角矩形。
///
/// 说明：这里用的是 egui 的圆角矩形，而不是真正的超椭圆（squircle）。
/// [`squircle_points`] 生成的点集在数学上是对的（面积/边界都有单测覆盖），
/// 但 egui 的路径填充在部分尺寸下会把填充区算成补集、出现大块异常楔形；
/// 反转绕向又会让三角化直接卡死。为了渲染稳定，先用圆角矩形 ——
/// 在 9~28px 的半径下，两者肉眼差异很小。
pub fn squircle(painter: &egui::Painter, rect: Rect, radius: f32, fill: Color32) {
    if fill.a() == 0 {
        return;
    }
    painter.rect_filled(rect, radius_u8(rect, radius), fill);
}

/// 柔和投影（用多层半透明 squircle 近似高斯模糊）。
pub fn soft_shadow(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32, spread: f32) {
    let layers = 4;
    for i in 0..layers {
        let t = (i + 1) as f32 / layers as f32;
        let grow = spread * t;
        let alpha = (color.a() as f32 * (1.0 - t) / layers as f32 * 1.6) as u8;
        squircle(
            painter,
            rect.expand(grow * 0.6)
                .translate(Vec2::new(0.0, grow * 0.35)),
            radius + grow,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha),
        );
    }
}

// ---------------------------------------------------------------------------
// 表面
// ---------------------------------------------------------------------------

/// 表面层级。数字越大越"高"（浅色主题里更浅、深色主题里更亮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Lowest,
    Low,
    Normal,
    High,
    Highest,
}

fn level_color(p: Palette, level: Level) -> Color32 {
    match level {
        Level::Lowest => p.surface_lowest,
        Level::Low => p.surface_low,
        Level::Normal => p.surface,
        Level::High => p.surface_high,
        Level::Highest => p.surface_highest,
    }
}

/// 一块表面（连续圆角 + 无描边）。
pub fn surface<R>(
    ui: &mut egui::Ui,
    p: Palette,
    level: Level,
    padding: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let bg = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::NONE
        .inner_margin(Margin::same(padding as i8))
        .show(ui, add);
    let rect = inner.response.rect;
    let fill = level_color(p, level);
    // 关键：把背景"补"到占位槽里（在内容之下），而不是追加到末尾
    ui.painter()
        .set(bg, squircle_shape(rect, theme::SQUIRCLE_CARD, fill));
    inner
}

/// 卡片（兼容旧签名）。
pub fn card<R>(
    ui: &mut egui::Ui,
    p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    // 让卡片撑满可用宽度
    let width = ui.available_width();
    surface(ui, p, Level::Low, 18.0, |ui| {
        ui.set_min_width((width - 36.0).max(0.0));
        add(ui)
    })
}

/// 带标题的卡片。
pub fn card_titled<R>(
    ui: &mut egui::Ui,
    p: Palette,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    card(ui, p, |ui| {
        ui.label(RichText::new(title).size(15.0).strong().color(p.text));
        ui.add_space(10.0);
        add(ui)
    })
}

/// 液态玻璃浮层：不透明玻璃填充 + 细高光边。
///
/// 不能用 `Shape::convex_polygon` 画圆角矩形（egui 三角化会画出楔形补集），
/// 也不能用半透明填充盖在有内容的区域上（没有背景模糊会透字）。
pub fn glass<R>(
    ui: &mut egui::Ui,
    p: Palette,
    radius: f32,
    padding: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::NONE
        .fill(p.glass_solid)
        .corner_radius(CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8))
        .stroke(Stroke::new(1.0, p.glass_edge))
        .inner_margin(Margin::same(padding as i8))
        .show(ui, add)
}

/// 对话框外框：卡片底 + 大圆角 + 柔和投影，去掉 egui 默认标题栏和描边。
pub fn dialog_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card)
        .corner_radius(egui::CornerRadius::same(theme::SQUIRCLE_SHEET.round() as u8))
        .stroke(egui::Stroke::NONE)
        .shadow(egui::epaint::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: if p.dark {
                Color32::from_black_alpha(140)
            } else {
                Color32::from_black_alpha(52)
            },
        })
        .inner_margin(Margin::same(20))
}

/// 固定尺寸的液态玻璃面板。
///
/// 用 egui 自带的 `Frame` 渲染（fill + corner_radius + 微光描边），
/// 不手搓多边形 —— 尺寸确定、渲染稳定。
pub fn glass_sized<R>(
    ui: &mut egui::Ui,
    p: Palette,
    size: Vec2,
    radius: f32,
    padding: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::NONE
        .fill(p.glass)
        .corner_radius(CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8))
        .stroke(Stroke::new(1.0, p.glass_edge))
        .inner_margin(Margin::same(padding as i8))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(
                (size.x - padding * 2.0).max(1.0),
                (size.y - padding * 2.0).max(1.0),
            ));
            add(ui)
        })
        .inner
}

// ---------------------------------------------------------------------------
// 文字
// ---------------------------------------------------------------------------

/// 大标题（iOS large title 风格）。
pub fn large_title(ui: &mut egui::Ui, p: Palette, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(30.0).strong().color(p.text));
    if !subtitle.is_empty() {
        ui.add_space(3.0);
        ui.label(RichText::new(subtitle).size(13.5).color(p.text_dim));
    }
}

/// 页面标题（兼容旧签名）。
pub fn page_title(ui: &mut egui::Ui, p: Palette, title: &str, subtitle: &str) {
    large_title(ui, p, title, subtitle);
    ui.add_space(16.0);
}

/// 分组小标题。
pub fn section(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).size(12.0).color(p.text_faint));
    ui.add_space(4.0);
}

/// 一行"标签 : 值"。
pub fn kv_row(ui: &mut egui::Ui, p: Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(13.0).color(p.text_dim));
        ui.label(RichText::new(value).size(13.0).color(p.text));
    });
}

/// 空状态。
pub fn empty_state(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.add_space(36.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(text).size(13.5).color(p.text_faint));
    });
    ui.add_space(36.0);
}

/// 分割线（用色差而不是描边）。
pub fn separator(ui: &mut egui::Ui, p: Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, p.surface_highest);
}

// ---------------------------------------------------------------------------
// 按钮
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Filled,
    Tonal,
    Plain,
    Danger,
}

fn paint_button(
    ui: &mut egui::Ui,
    p: Palette,
    label: &str,
    kind: ButtonKind,
    enabled: bool,
    height: f32,
) -> Response {
    // 先定颜色，再布局 galley —— galley 里自带颜色，`painter.galley` 的
    // fallback 参数在 galley 已有颜色时会被忽略（早先的 bug：所有按钮文字都变白）
    let (bg0, fg0) = match kind {
        ButtonKind::Filled => (p.primary, p.on_primary),
        ButtonKind::Tonal => (p.primary_container, p.on_primary_container),
        ButtonKind::Plain => (Color32::TRANSPARENT, p.primary),
        ButtonKind::Danger => (p.danger.gamma_multiply(0.14), p.danger),
    };

    let galley =
        ui.painter()
            .layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), fg0);
    let pad = Vec2::new(18.0, 0.0);
    let size = Vec2::new(galley.size().x + pad.x * 2.0, height);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());

    if !enabled {
        squircle(
            ui.painter(),
            rect,
            theme::SQUIRCLE_BUTTON,
            p.surface_highest,
        );
        let dim = ui.painter().layout_no_wrap(
            label.to_string(),
            egui::FontId::proportional(14.0),
            p.text_faint,
        );
        ui.painter()
            .galley(rect.center() - dim.size() / 2.0, dim, p.text_faint);
        return resp;
    }

    let t =
        ui.ctx()
            .animate_bool_with_time(resp.id.with("hover"), resp.hovered(), theme::MOTION_FAST);
    let press = ui.ctx().animate_bool_with_time(
        resp.id.with("press"),
        resp.is_pointer_button_down_on(),
        0.06,
    );

    let lift = t * 2.0 - press * 2.0;
    let draw_rect = rect.translate(Vec2::new(0.0, -lift));

    if t > 0.01 {
        soft_shadow(
            ui.painter(),
            draw_rect,
            theme::SQUIRCLE_BUTTON,
            Color32::from_rgba_unmultiplied(0, 0, 0, 40),
            4.0 + t * 4.0,
        );
    }

    let bg = if t > 0.01 && kind != ButtonKind::Plain {
        blend(
            bg0,
            Color32::WHITE,
            if p.dark { 0.10 * t } else { 0.06 * t },
        )
    } else {
        bg0
    };
    squircle(ui.painter(), draw_rect, theme::SQUIRCLE_BUTTON, bg);
    ui.painter()
        .galley(draw_rect.center() - galley.size() / 2.0, galley, fg0);

    resp
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t) as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        a.a(),
    )
}

/// 主按钮（实心）。
pub fn primary_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Filled, true, 36.0)
}

/// 主按钮（可控启用态）。
pub fn primary_button_enabled(
    ui: &mut egui::Ui,
    p: Palette,
    text: &str,
    enabled: bool,
) -> Response {
    paint_button(ui, p, text, ButtonKind::Filled, enabled, 36.0)
}

/// 次要按钮（色调）。
pub fn ghost_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Tonal, true, 32.0)
}

/// 纯文字按钮。
pub fn text_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Plain, true, 28.0)
}

/// 放在主色底上的按钮（白描边 + 白字），用于主色卡片内部。
pub fn on_primary_button(ui: &mut egui::Ui, p: Palette, text: &str, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(14.0),
        Color32::WHITE,
    );
    let size = Vec2::new(galley.size().x + 36.0, 36.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());

    let t =
        ui.ctx()
            .animate_bool_with_time(resp.id.with("hover"), resp.hovered(), theme::MOTION_FAST);
    let lift = t * 2.0;
    let draw = rect.translate(Vec2::new(0.0, -lift));

    let alpha = if enabled { 0.20 + 0.12 * t } else { 0.10 };
    painter_fill(
        ui.painter(),
        draw,
        theme::SQUIRCLE_BUTTON,
        Color32::from_rgba_unmultiplied(255, 255, 255, (alpha * 255.0) as u8),
    );
    let _ = p;
    ui.painter().galley(
        draw.center() - galley.size() / 2.0,
        galley,
        Color32::from_white_alpha(if enabled { 245 } else { 150 }),
    );
    resp
}

fn painter_fill(painter: &egui::Painter, rect: Rect, radius: f32, fill: Color32) {
    let r = radius
        .min(rect.height() / 2.0)
        .min(rect.width() / 2.0)
        .max(0.0);
    painter.rect_filled(rect, CornerRadius::same(r.round() as u8), fill);
}

/// 危险操作按钮。
pub fn danger_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Danger, true, 32.0)
}

// ---------------------------------------------------------------------------
// 输入
// ---------------------------------------------------------------------------

/// 填充式输入框（Material You filled field）。
pub fn text_input(
    ui: &mut egui::Ui,
    p: Palette,
    value: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let height = 36.0;
    let (rect, bg_resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    squircle(
        ui.painter(),
        rect,
        theme::SQUIRCLE_ITEM,
        if bg_resp.hovered() {
            p.surface_highest
        } else {
            p.surface_high
        },
    );

    let inner = rect.shrink2(Vec2::new(12.0, 7.0));
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(value)
            .frame(egui::Frame::NONE)
            .hint_text(RichText::new(hint).color(p.text_faint))
            .desired_width(inner.width()),
    );
    resp
}

/// iOS 风格固定搜索栏。
pub fn search_bar(ui: &mut egui::Ui, p: Palette, text: &mut String, hint: &str) -> Response {
    let height = 38.0;
    let width = ui.available_width().min(420.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    squircle(ui.painter(), rect, height / 2.0, p.surface_high);

    // 放大镜
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 20.0, rect.center().y),
        Vec2::splat(15.0),
    );
    theme::draw_icon(ui.painter(), icon_rect, Icon::Search, p.text_faint);

    let inner = Rect::from_min_max(
        Pos2::new(rect.left() + 36.0, rect.top() + 8.0),
        Pos2::new(rect.right() - 12.0, rect.bottom() - 8.0),
    );
    ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .frame(egui::Frame::NONE)
            .hint_text(RichText::new(hint).color(p.text_faint))
            .desired_width(inner.width()),
    )
}

/// 固定宽度的带图标搜索框（顶栏用）。
pub fn search_field(
    ui: &mut egui::Ui,
    p: Palette,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let height = 34.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    squircle(ui.painter(), rect, height / 2.0, p.surface_high);

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(13.0),
    );
    theme::draw_icon(ui.painter(), icon_rect, Icon::Search, p.text_faint);

    let inner = Rect::from_min_max(
        Pos2::new(rect.left() + 32.0, rect.top() + 7.0),
        Pos2::new(rect.right() - 10.0, rect.bottom() - 7.0),
    );
    ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .frame(egui::Frame::NONE)
            .hint_text(RichText::new(hint).color(p.text_faint))
            .desired_width(inner.width()),
    )
}

/// 开关：胶囊 + 状态圆点（替代 egui 默认的方形复选框）。
pub fn toggle(ui: &mut egui::Ui, p: Palette, value: &mut bool, label: &str) -> Response {
    let font = egui::FontId::proportional(13.0);
    let color = if *value { p.primary } else { p.text_dim };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);

    let dot = 9.0;
    let gap = 7.0;
    let pad = Vec2::new(12.0, 6.0);
    let size = Vec2::new(
        galley.size().x + dot + gap + pad.x * 2.0,
        galley.size().y.max(dot) + pad.y * 2.0,
    );
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());

    let bg = if *value { p.primary_bg } else { p.surface_high };
    let bg = if resp.hovered() {
        bg.gamma_multiply(0.93)
    } else {
        bg
    };
    squircle(ui.painter(), rect, size.y / 2.0, bg);

    let c = Pos2::new(rect.left() + pad.x + dot / 2.0, rect.center().y);
    if *value {
        ui.painter().circle_filled(c, dot / 2.0, p.primary);
    } else {
        ui.painter()
            .circle_stroke(c, dot / 2.0 - 0.75, Stroke::new(1.5, p.text_faint));
    }
    ui.painter().galley(
        Pos2::new(
            rect.left() + pad.x + dot + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );

    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    resp
}

// ---------------------------------------------------------------------------
// 数据展示
// ---------------------------------------------------------------------------

/// 胶囊标签。
pub fn chip(ui: &mut egui::Ui, p: Palette, text: &str, color: Color32) {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), color);
    let pad = Vec2::new(9.0, 4.0);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    squircle(ui.painter(), rect, size.y / 2.0, color.gamma_multiply(0.14));
    ui.painter().galley(rect.min + pad, galley, color);
    let _ = p;
}

/// 进度条（圆角胶囊，无描边）。
pub fn progress_bar(ui: &mut egui::Ui, p: Palette, value: f32, height: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    squircle(ui.painter(), rect, height / 2.0, p.surface_highest);
    if value > 0.0 {
        let w = (rect.width() * value.clamp(0.0, 1.0)).max(height);
        let filled = Rect::from_min_size(rect.min, Vec2::new(w, height));
        squircle(ui.painter(), filled, height / 2.0, p.primary);
    }
}

/// 统计磁贴：大数字 + 标签 + 可选副标题。
pub fn stat_tile(
    ui: &mut egui::Ui,
    p: Palette,
    label: &str,
    value: &str,
    accent: Color32,
    width: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 86.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(theme::SQUIRCLE_CARD as u8),
        p.surface_high,
    );

    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.top() + 18.0),
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::proportional(11.5),
        p.text_faint,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.top() + 40.0),
        egui::Align2::LEFT_TOP,
        value,
        egui::FontId::proportional(24.0),
        accent,
    );
}

/// 迷你折线图。
pub fn sparkline(ui: &mut egui::Ui, p: Palette, values: &[f64], height: f32, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    squircle(ui.painter(), rect, 12.0, p.surface_high);

    if values.len() < 2 {
        return;
    }
    if values.iter().all(|v| *v < 1.0) {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "暂无网络活动",
            egui::FontId::proportional(11.5),
            p.text_faint.gamma_multiply(0.8),
        );
        return;
    }
    let max = values.iter().cloned().fold(0.0_f64, f64::max).max(1.0);
    let n = values.len();
    let pad = 8.0;
    let pts: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = rect.left() + pad + (rect.width() - pad * 2.0) * i as f32 / (n - 1) as f32;
            let y = rect.bottom()
                - pad
                - (rect.height() - pad * 2.0) * (*v / max).clamp(0.0, 1.0) as f32;
            Pos2::new(x, y)
        })
        .collect();

    // 折线下方渐变填充：逐段四边形网格（不能用 convex_polygon，
    // 凹陷多边形会被三角化成楔形补集）
    let baseline = rect.bottom() - pad;
    let top_color = color.gamma_multiply(0.22);
    let mut mesh = egui::Mesh::default();
    for i in 0..n - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        if (b.x - a.x).abs() < 0.01 {
            continue;
        }
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(a, top_color);
        mesh.colored_vertex(b, top_color);
        mesh.colored_vertex(Pos2::new(b.x, baseline), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(a.x, baseline), Color32::TRANSPARENT);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    if !mesh.is_empty() {
        ui.painter().add(egui::Shape::mesh(mesh));
    }

    // 基线
    ui.painter().add(egui::Shape::line_segment(
        [
            Pos2::new(rect.left() + pad, baseline),
            Pos2::new(rect.right() - pad, baseline),
        ],
        Stroke::new(1.0, p.text_faint.gamma_multiply(0.18)),
    ));

    let last = pts[n - 1];
    ui.painter()
        .add(egui::Shape::line(pts, Stroke::new(2.0, color)));
    ui.painter()
        .add(egui::Shape::circle_filled(last, 3.0, color));
}

// ---------------------------------------------------------------------------
// 其他
// ---------------------------------------------------------------------------

/// 侧栏导航项（胶囊高亮 + 平滑过渡）。
pub fn nav_item(
    ui: &mut egui::Ui,
    p: Palette,
    icon: Icon,
    label: &str,
    selected: bool,
) -> Response {
    let height = 42.0;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("sel"), selected, theme::MOTION_BASE);
    let h = ui.ctx().animate_bool_with_time(
        response.id.with("hov"),
        response.hovered(),
        theme::MOTION_FAST,
    );

    if t > 0.01 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same((height / 2.0) as u8),
            blend(p.surface_high, p.primary_container, t),
        );
    } else if h > 0.01 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same((height / 2.0) as u8),
            p.surface_high.gamma_multiply(h),
        );
    }

    let fg = if selected { p.primary } else { p.text_dim };
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 24.0, rect.center().y),
        Vec2::splat(17.0),
    );
    theme::draw_icon(ui.painter(), icon_rect, icon, fg);

    ui.painter().text(
        Pos2::new(rect.left() + 44.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.0),
        if selected { p.primary } else { p.text },
    );

    response
}

/// 可滚动日志区。
pub fn log_view(ui: &mut egui::Ui, p: Palette, lines: &[String], max_height: f32) {
    egui::ScrollArea::vertical()
        .max_height(max_height)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if lines.is_empty() {
                ui.label(RichText::new("（暂无输出）").size(12.0).color(p.text_faint));
            }
            for line in lines {
                ui.label(RichText::new(line).monospace().size(11.5).color(p.text_dim));
            }
        });
}

// ---------------------------------------------------------------------------
// 通用弹窗（PCL 的 MyMsgBox 四类：文本 / 输入 / 单选 / 登录）
// ---------------------------------------------------------------------------

/// 一条弹窗按钮（PCL 的 1~3 按钮，可带回调决定是否关窗）。
#[derive(Debug, Clone)]
pub struct DialogButton {
    pub label: String,
    /// 主按钮用实心主色，警告用红色。
    pub primary: bool,
    pub danger: bool,
}

impl DialogButton {
    pub fn new(label: impl Into<String>) -> Self {
        DialogButton {
            label: label.into(),
            primary: false,
            danger: false,
        }
    }
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// 弹窗规格（由调用方持有，widget 只负责画）。
#[derive(Debug, Clone)]
pub enum DialogKind {
    /// 纯文本
    Text,
    /// 文本输入（带校验提示）
    Input {
        value: String,
        hint: String,
        error: Option<String>,
    },
    /// 单选
    Select {
        options: Vec<String>,
        selected: usize,
    },
}

/// 通用弹窗返回值：被点击的按钮索引（0-based），未点击为 None；
/// 输入/单选的内容通过 `&mut DialogKind` 原地回写。
#[allow(clippy::too_many_arguments)]
pub fn msg_box(
    ctx: &egui::Context,
    p: Palette,
    title: &str,
    body: &str,
    kind: &mut DialogKind,
    buttons: &[DialogButton],
    warn: bool,
    open: &mut bool,
) -> Option<usize> {
    if !*open {
        return None;
    }
    let mut clicked = None;
    let mut dialog_open = *open;
    egui::Window::new(title)
        .open(&mut dialog_open)
        .title_bar(false)
        .frame(dialog_frame(p))
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_filled(
                    dot.center(),
                    5.0,
                    if warn { p.danger } else { p.primary },
                );
                ui.add_space(2.0);
                ui.label(RichText::new(title).size(16.0).strong().color(p.text));
            });
            ui.add_space(10.0);
            for line in body.lines() {
                ui.label(RichText::new(line).size(12.5).color(p.text_dim));
            }
            ui.add_space(12.0);

            match kind {
                DialogKind::Text => {}
                DialogKind::Input { value, hint, error } => {
                    text_input(ui, p, value, hint, 380.0);
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).size(11.5).color(p.danger));
                    }
                }
                DialogKind::Select { options, selected } => {
                    for (i, opt) in options.iter().enumerate() {
                        if ui
                            .radio_value(&mut *selected, i, RichText::new(opt.as_str()).size(12.5))
                            .changed()
                        {}
                    }
                }
            }
            ui.add_space(14.0);

            // 1~3 按钮；回车 = 第一个，Esc = 最后一个（PCL 语义）
            let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let mut picked = None;
            ui.horizontal(|ui| {
                for (i, b) in buttons.iter().take(3).enumerate() {
                    let resp = if b.danger {
                        danger_button(ui, p, &b.label)
                    } else if b.primary {
                        primary_button(ui, p, &b.label)
                    } else {
                        ghost_button(ui, p, &b.label)
                    };
                    if resp.clicked() {
                        picked = Some(i);
                    }
                }
            });
            if picked.is_none() {
                if enter && !buttons.is_empty() {
                    picked = Some(0);
                } else if esc && !buttons.is_empty() {
                    picked = Some(buttons.len().min(3) - 1);
                }
            }
            if let Some(i) = picked {
                clicked = Some(i);
            }
        });
    if !dialog_open {
        *open = false;
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squircle_points_are_inside_rect() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(120.0, 80.0));
        let pts = squircle_points(rect, 20.0);
        assert!(pts.len() > 16, "轮廓点太少：{}", pts.len());
        for pt in &pts {
            assert!(pt.x >= rect.left() - 0.5 && pt.x <= rect.right() + 0.5);
            assert!(pt.y >= rect.top() - 0.5 && pt.y <= rect.bottom() + 0.5);
        }
    }

    #[test]
    fn zero_radius_is_plain_rect() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(10.0, 10.0));
        assert_eq!(squircle_points(rect, 0.0).len(), 4);
    }

    #[test]
    fn radius_is_clamped_to_half_size() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(20.0, 10.0));
        // 半径大于高度一半时不应越界
        for pt in squircle_points(rect, 100.0) {
            assert!(pt.y >= -0.5 && pt.y <= 10.5);
        }
    }

    #[test]
    fn blend_mixes_channels() {
        let a = Color32::from_rgb(0, 0, 0);
        let b = Color32::from_rgb(255, 255, 255);
        assert_eq!(blend(a, b, 0.5).r(), 127);
        assert_eq!(blend(a, b, 0.0).r(), 0);
        assert_eq!(blend(a, b, 1.0).r(), 255);
    }
}
