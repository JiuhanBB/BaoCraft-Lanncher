//! 基础控件 —— 对应 PCL 的 `Controls/` 目录（`MyButton` / `MyCard` / `MyListItem` …）。
//!
//! egui 是立即模式，所以这里的"控件"都是函数：给 `Ui` 和主题色，画出对应外观并返回
//! `Response`。

use crate::theme::{self, Icon, Palette};
use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};

/// 一张卡片容器。
pub fn card<R>(
    ui: &mut egui::Ui,
    p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    // 让卡片撑满可用宽度（Frame 默认按内容收缩）
    let width = ui.available_width();
    egui::Frame::NONE
        .fill(p.card)
        .corner_radius(theme::RADIUS_CARD)
        .stroke(Stroke::new(1.0, p.border))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width((width - 30.0).max(0.0));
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
        ui.add_space(8.0);
        add(ui)
    })
}

/// 页面标题。
pub fn page_title(ui: &mut egui::Ui, p: Palette, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(24.0).strong().color(p.text));
    if !subtitle.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new(subtitle).size(13.0).color(p.text_dim));
    }
    ui.add_space(14.0);
}

/// 分组小标题。
pub fn section(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).size(12.5).color(p.text_faint));
    ui.add_space(4.0);
}

/// 侧栏导航项。
pub fn nav_item(
    ui: &mut egui::Ui,
    p: Palette,
    icon: Icon,
    label: &str,
    selected: bool,
) -> egui::Response {
    let height = 40.0;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    let bg = if selected {
        p.primary_bg
    } else if response.hovered() {
        p.card_hover
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, theme::RADIUS_ITEM, bg);
    }

    let fg = if selected { p.primary } else { p.text_dim };

    // 选中指示条
    if selected {
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.center().y - 9.0),
            Vec2::new(3.0, 18.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), p.primary);
    }

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 26.0, rect.center().y),
        Vec2::splat(18.0),
    );
    theme::draw_icon(ui.painter(), icon_rect, icon, fg);

    ui.painter().text(
        egui::pos2(rect.left() + 46.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.0),
        if selected { p.primary } else { p.text },
    );

    response
}

/// 主按钮（实心主色）。
pub fn primary_button(ui: &mut egui::Ui, p: Palette, text: &str) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(text)
            .size(14.0)
            .color(Color32::WHITE)
            .strong(),
    )
    .fill(p.primary)
    .corner_radius(theme::RADIUS_BUTTON)
    .min_size(Vec2::new(0.0, 32.0));
    ui.add(btn)
}

/// 主按钮（禁用态）。
pub fn primary_button_enabled(
    ui: &mut egui::Ui,
    p: Palette,
    text: &str,
    enabled: bool,
) -> egui::Response {
    let fill = if enabled { p.primary } else { p.border };
    let fg = if enabled {
        Color32::WHITE
    } else {
        p.text_faint
    };
    let btn = egui::Button::new(RichText::new(text).size(14.0).color(fg).strong())
        .fill(fill)
        .corner_radius(theme::RADIUS_BUTTON)
        .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
}

/// 次要按钮（描边）。
pub fn ghost_button(ui: &mut egui::Ui, p: Palette, text: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(text).size(13.5).color(p.text))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(theme::RADIUS_BUTTON)
        .min_size(Vec2::new(0.0, 30.0));
    ui.add(btn)
}

/// 危险操作按钮。
pub fn danger_button(ui: &mut egui::Ui, p: Palette, text: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(text).size(13.5).color(p.danger))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.5)))
        .corner_radius(theme::RADIUS_BUTTON)
        .min_size(Vec2::new(0.0, 30.0));
    ui.add(btn)
}

/// 进度条。
pub fn progress_bar(ui: &mut egui::Ui, p: Palette, value: f32, height: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let radius = CornerRadius::same((height / 2.0) as u8);

    ui.painter().rect_filled(rect, radius, p.border);
    if value > 0.0 {
        let filled = egui::Rect::from_min_size(
            rect.min,
            Vec2::new((rect.width() * value.clamp(0.0, 1.0)).max(height), height),
        );
        ui.painter().rect_filled(filled, radius, p.primary);
    }
}

/// 小标签（胶囊）。
pub fn chip(ui: &mut egui::Ui, _p: Palette, text: &str, color: Color32) {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), color);
    let pad = Vec2::new(7.0, 3.0);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((size.y / 2.0) as u8),
        color.gamma_multiply(0.12),
    );
    ui.painter().galley(rect.min + pad, galley, color);
}

/// 一行"标签 : 值"。
pub fn kv_row(ui: &mut egui::Ui, p: Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(13.0).color(p.text_dim));
        ui.label(RichText::new(value).size(13.0).color(p.text));
    });
}

/// 空状态提示。
pub fn empty_state(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(text).size(13.5).color(p.text_faint));
    });
    ui.add_space(40.0);
}

/// 分割线。
pub fn separator(ui: &mut egui::Ui, p: Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.border);
}

/// 文本输入框（带占位符）。
pub fn text_input(
    ui: &mut egui::Ui,
    p: Palette,
    value: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    let edit = egui::TextEdit::singleline(value)
        .hint_text(RichText::new(hint).color(p.text_faint))
        .desired_width(width)
        .margin(Margin::symmetric(8, 6));
    ui.add(edit)
}

/// 开关（返回是否被点击）。
pub fn toggle(ui: &mut egui::Ui, p: Palette, value: &mut bool, label: &str) -> egui::Response {
    let mut changed = false;
    let response = ui
        .horizontal(|ui| {
            let r = ui.checkbox(value, RichText::new(label).size(13.5).color(p.text));
            changed = r.changed();
            r
        })
        .inner;
    if changed {
        response.clone().mark_changed();
    }
    response
}

/// 可滚动的日志区。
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
