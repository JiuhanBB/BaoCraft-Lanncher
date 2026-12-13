//! 基础控件 —— 对应 PCL 的 `Controls/`。
//!
//! 设计规则：
//! * **无描边**：层级只靠 Material You 的表面明度差表达；
//! * **连续圆角**：卡片/按钮用 superellipse（squircle），不是普通圆角矩形；
//! * **悬停抬升**：按钮 hover 时轻微上浮 + 柔和投影，带缓动；
//! * **液态玻璃**：浮层用半透明填充 + 顶部高光模拟磨砂质感。

use crate::theme::{self, Icon, Palette};
use egui::{
    Color32, CornerRadius, Layout, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2,
};

/// 大卡片统一内边距：surface / card / pane / card_flat 都用它。
pub const CARD_PAD: f32 = 14.0;
/// 下载页等行卡片页面使用的 8dp 节奏内边距。
pub const CARD_PAD_ROW: f32 = theme::CARD_PAD;
/// 同上，egui 的 Frame 内边距要求 i8。
const CARD_PAD_I8: i8 = 14;
/// 卡片投影的外扩半径。
const CARD_SHADOW_SPREAD: f32 = 12.0;
/// 卡片投影的纵向偏移。
const CARD_SHADOW_OFFSET: f32 = 2.0;
/// 投影内圈往卡片内部收多少像素。
///
/// 填充网格最外圈是 `alpha = 0` 的羽化环（[`FEATHER`]），边缘那 1px 抗锯齿像素
/// 只有把阴影垫在下面，颜色才能从填充平顺过渡到阴影；否则它会直接压在页面底色上，
/// 比两侧都亮，形成一条沿卡片四周、越过圆角的细亮缝。
const SHADOW_INNER_INSET: f32 = 2.0;

// ---------------------------------------------------------------------------
// 连续圆角
// ---------------------------------------------------------------------------

/// 生成 superellipse（squircle）轮廓点。
///
/// 指数 `n = 4` 时曲率连续，视觉上是苹果那种"continuous corner"，
/// 比普通 90° 圆弧过渡更柔和。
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

/// 抗锯齿羽化宽度（逻辑像素）。
///
/// egui 不会对我们自己拼的 Mesh 做抗锯齿，所以在最外圈铺一圈
/// 由实色渐变到透明的顶点，靠 GPU 插值得到平滑边缘。
const FEATHER: f32 = 0.75;

/// 构造超椭圆填充网格。
///
/// 用「中心点 + 内圈（实色）+ 外圈（透明）」的三角扇/环带，
/// 而不是 `Path` 填充：egui 对自相交/绕向敏感的多边形三角化不稳定
/// （历史上会画出补集楔形，甚至卡死），显式三角化则完全可控。
fn squircle_mesh(rect: Rect, radius: f32, fill: Color32) -> egui::Mesh {
    squircle_mesh_with(rect, radius, |_| fill)
}

/// 同上，但顶点颜色由位置决定（用于纵向渐变）。
fn squircle_mesh_with(rect: Rect, radius: f32, color_at: impl Fn(Pos2) -> Color32) -> egui::Mesh {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};

    let mut mesh = Mesh::default();
    let base = color_at(rect.center());
    if rect.width() <= 0.0 || rect.height() <= 0.0 || base.a() == 0 {
        return mesh;
    }
    let r = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    if r <= 0.5 {
        // 直角：一个矩形就够了
        mesh.add_colored_rect(rect, base);
        return mesh;
    }

    let outer = squircle_points(rect, r);
    // 半径太小时没有内缩空间，退化成无羽化（两圈重合）
    let inner = if r > FEATHER + 0.5 {
        squircle_points(rect.shrink(FEATHER), r - FEATHER)
    } else {
        outer.clone()
    };
    let n = outer.len();

    mesh.vertices.reserve(1 + n * 2);
    mesh.vertices.push(Vertex {
        pos: rect.center(),
        uv: WHITE_UV,
        color: base,
    });
    for p in &inner {
        mesh.vertices.push(Vertex {
            pos: *p,
            uv: WHITE_UV,
            color: color_at(*p),
        });
    }
    for p in &outer {
        let c = color_at(*p);
        // 最外圈透明，靠插值做抗锯齿
        let clear = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 0);
        mesh.vertices.push(Vertex {
            pos: *p,
            uv: WHITE_UV,
            color: clear,
        });
    }

    let inner_base = 1u32;
    let outer_base = 1 + n as u32;
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        // 中心扇形
        mesh.add_triangle(0, inner_base + i, inner_base + j);
        // 羽化环带
        mesh.add_triangle(inner_base + i, outer_base + i, outer_base + j);
        mesh.add_triangle(inner_base + i, outer_base + j, inner_base + j);
    }
    mesh
}

/// 构造圆角矩形**形状**（不绘制），用于"先占位、后补背景"。
pub fn squircle_shape(rect: Rect, radius: f32, fill: Color32) -> egui::Shape {
    egui::Shape::mesh(squircle_mesh(rect, radius, fill))
}

/// 画一个连续曲率的圆角矩形。
pub fn squircle(painter: &egui::Painter, rect: Rect, radius: f32, fill: Color32) {
    if fill.a() == 0 {
        return;
    }
    painter.add(squircle_shape(rect, radius, fill));
}

/// 画一个带纵向渐变的连续曲率圆角矩形（上 `top` → 下 `bottom`）。
///
/// 渐变色直接烘进顶点，避免用一条条横片叠出渐变时把圆角换成普通圆弧。
pub fn squircle_gradient(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    top: Color32,
    bottom: Color32,
) {
    if (top.a() == 0 && bottom.a() == 0) || rect.height() <= 0.0 {
        return;
    }
    let h = rect.height();
    let color_at = |p: Pos2| {
        let t = ((p.y - rect.top()) / h).clamp(0.0, 1.0);
        lerp_color(top, bottom, t)
    };
    painter.add(egui::Shape::mesh(squircle_mesh_with(
        rect, radius, color_at,
    )));
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// 沿超椭圆轮廓画一圈描边（宽度落在矩形内部）。
pub fn squircle_stroke(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    width: f32,
    color: Color32,
) {
    if color.a() == 0 || width <= 0.0 {
        return;
    }
    let inset = width * 0.5;
    let inner = rect.shrink(inset);
    if inner.width() <= 0.0 || inner.height() <= 0.0 {
        return;
    }
    let pts = squircle_points(inner, (radius - inset).max(0.0));
    painter.add(egui::Shape::closed_line(pts, Stroke::new(width, color)));
}

/// 超椭圆柔和投影（形状跟随圆角，比模糊位图便宜）。
///
/// 用「一圈圈渐变的环带」拼出衰减曲线，而不是把 N 个实色圆角矩形叠起来。
/// 叠色方案的 alpha 只能是整数：越靠外、越淡的层会被四舍五入成 0 直接丢掉，
/// 于是外圈不是淡出而是一条**硬边**；靠里的层也会因为取整出现可辨的色阶。
/// 这正是之前「阴影很生硬」的原因。
///
/// 环带网格把 alpha 交给顶点插值：内圈给实色、外圈给透明，
/// 衰减完全连续，最外圈正好收在 0，不会留下任何边界。
///
/// **只画 rect 之外**：中心不填充，否则阴影会把自身内部也压暗一层基础 alpha ——
/// 窗口场景下会在页面外边距露出一条平色带，卡片在滚动区边缘也会渗出硬边。
///
/// 但内圈必须**压到 rect 里面**再开始（见 [`SHADOW_INNER_INSET`]）：填充最外圈是
/// 透明的羽化环，如果阴影刚好从 rect 起算，那 1px 抗锯齿像素底下就没有阴影，
/// 颜色会亮过卡片和阴影两侧，形成一条越过圆角的细亮缝。
///
/// `layers` 现在只作为环带数量（采样密度）使用。
pub fn shadow_shape(
    rect: Rect,
    radius: f32,
    color: Color32,
    spread: f32,
    offset_y: f32,
    layers: usize,
) -> egui::Shape {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};

    let base = color.a() as f32;
    if spread <= 0.0 || base <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return egui::Shape::Vec(Vec::new());
    }

    // 5~6 条环带已经看不出折线，再多的顶点也不会有可见收益
    let bands = layers.clamp(3, 8);
    let round = radius > 0.5;
    // 内圈起点收进填充内部：填充边缘那 1px 抗锯齿像素因此落在阴影之上，
    // 亮度单调下降（填充 → 阴影 → 底色），不会冒出一条比两侧都亮的缝。
    // 收进去的这一圈仍是满强度，所以卡片外面看到的衰减曲线跟以前完全一样。
    let inset = SHADOW_INNER_INSET
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0);
    // 每圈带上它到 rect 的距离：alpha 按距离算而不是按圈号算，
    // 否则内圈一往里收，贴边那一圈就跟着变淡，卡片会显得“浮不起来”。
    let rings: Vec<(f32, Vec<Pos2>)> = (0..=bands)
        .map(|k| {
            let t = k as f32 / bands as f32;
            let grow = -inset + (spread + inset) * t;
            let r = rect.expand(grow).translate(Vec2::new(0.0, offset_y * t));
            let pts = if round {
                squircle_points(r, radius + grow)
            } else {
                vec![
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ]
            };
            (grow, pts)
        })
        .collect();

    // 二次衰减：贴边最深，向外平滑收敛到 0（比线性更接近真实投影）
    let color_at = |grow: f32| {
        let f = 1.0 - (grow / spread).clamp(0.0, 1.0);
        let a = (base * f * f).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
    };

    let n = rings[0].1.len();
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(n * (bands + 1));
    for (grow, pts) in &rings {
        let c = color_at(*grow);
        for pos in pts {
            mesh.vertices.push(Vertex {
                pos: *pos,
                uv: WHITE_UV,
                color: c,
            });
        }
    }

    let n32 = n as u32;
    for i in 0..n32 {
        let j = (i + 1) % n32;
        for k in 0..bands as u32 {
            let a = k * n32;
            let b = a + n32;
            mesh.add_triangle(a + i, b + i, b + j);
            mesh.add_triangle(a + i, b + j, a + j);
        }
    }
    egui::Shape::mesh(mesh)
}

/// 直接绘制用的卡片投影（在填充之前调用）。
///
/// 有些卡片是 `allocate_exact_size` + `squircle` 手绘的（统计磁贴、主页主卡），
/// 不走 `surface`，需要自己补一层阴影；裁剪同样要放宽，否则靠边的卡片
/// 会把阴影裁掉。
/// 卡片 / 面板 / 描边在页面级滚动区边缘处的透明度系数。
///
/// 页面级滚动区靠"把内容淡出到自身底色"制造边缘过渡，底色能对上，
/// 但卡片的**阴影和描边**画在底色之外，淡出盖不住它们，卡片轮廓就一直露着。
/// 所以随着卡片接近可视区上下边缘，把它的阴影 / 描边一起淡到 0 ——
/// 这与渐隐用同一条 20pt 的带子、同一个衰减曲线，两者就兼容了。
pub fn edge_alpha(rect: Rect) -> f32 {
    let Some((viewport, size, top_active, bottom_active)) = PAGE_VIEWPORT.with(|v| *v.borrow())
    else {
        return 1.0;
    };
    if size <= 0.0 {
        return 1.0;
    }
    let mut alpha = 1.0_f32;
    // 只有该侧真的在渐隐时才淡出，否则未滚动的页面首卡会莫名其妙少半层阴影
    if top_active {
        alpha = alpha.min(((rect.top() - viewport.top()) / size).clamp(0.0, 1.0));
    }
    if bottom_active {
        alpha = alpha.min(((viewport.bottom() - rect.bottom()) / size).clamp(0.0, 1.0));
    }
    alpha
}

pub fn card_shadow(ui: &egui::Ui, rect: Rect, radius: f32, p: Palette) {
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(ui.clip_rect().expand(CARD_SHADOW_SPREAD + 6.0));
    painter.add(shadow_shape(
        rect,
        radius,
        card_shadow_color(p).gamma_multiply(edge_alpha(rect)),
        CARD_SHADOW_SPREAD,
        CARD_SHADOW_OFFSET,
        16,
    ));
}

/// 回填一条阴影形状，并临时放宽裁剪范围。
///
/// egui 给新建 `Ui` 的裁剪矩形默认就是它的内容区（`ui.rs`：`let clip_rect = max_rect`）。
/// 卡片 / 面板一旦撑满父容器的可用宽度，阴影的上下左右四边都落在裁剪线外，
/// 会被整条裁掉 —— 这就是"圆角有了、阴影却看不见"的结构性原因。
/// 阴影只比卡片大十几像素，放宽后的范围仍在窗口内部，不会画到别的控件上。
#[allow(clippy::too_many_arguments)]
fn paint_shadow(
    ui: &egui::Ui,
    idx: egui::layers::ShapeIdx,
    rect: Rect,
    radius: f32,
    color: Color32,
    spread: f32,
    offset_y: f32,
    layers: usize,
) {
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(ui.clip_rect().expand(spread + 6.0));
    painter.set(
        idx,
        shadow_shape(
            rect,
            radius,
            color.gamma_multiply(edge_alpha(rect)),
            spread,
            offset_y,
            layers,
        ),
    );
}

/// 柔和小投影（卡片 / 浮层）。
pub fn soft_shadow(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32, spread: f32) {
    painter.add(shadow_shape(
        rect,
        radius,
        color,
        spread * 0.6,
        spread * 0.35,
        4,
    ));
}

/// 窗口外圈的柔和阴影（画在窗口预留的透明边距里）。
///
/// 不画在 macOS 上：那里的系统阴影本来就跟随内容透明度，
/// 自己再画一圈会和系统阴影叠加、边缘发黑。
pub fn window_shadow(painter: &egui::Painter, rect: Rect, radius: f32, spread: f32) {
    if cfg!(target_os = "macos") || spread <= 0.0 {
        return;
    }
    // 与卡片共用同一条连续衰减曲线：以前是 12 层固定 6/255 线性叠加，
    // 每层都是硬边、最外圈还会留下 6/255 的台阶，看起来像给窗口描了一圈灰边。
    // 偏移留 0：阴影必须正好收在预留的透明边距内，否则会被窗口边缘裁成直边。
    painter.add(shadow_shape(
        rect,
        radius,
        Color32::from_black_alpha(56),
        spread,
        0.0,
        5,
    ));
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

/// 卡片 / 面板投影颜色。
///
/// 阴影只是"托底"，不需要抢戏：浅色压暗约 8%、深色约 18%，
/// 贴在卡片边缘能看出层次，扫一眼又不会觉得卡片被一圈黑边包住。
fn card_shadow_color(p: Palette) -> Color32 {
    if p.dark {
        Color32::from_black_alpha(46)
    } else {
        Color32::from_black_alpha(22)
    }
}

// ---------------------------------------------------------------------------
// 页面级滚动区的边缘渐隐
// ---------------------------------------------------------------------------

use std::cell::RefCell;

thread_local! {
    /// 正在绘制的页面级滚动区：可视区矩形、渐隐带高度、上下两侧是否在渐隐。
    ///
    /// 阴影和描边据此在边缘淡出（见 [`edge_alpha`]）。
    /// `None` 表示不在页面级滚动区里（弹窗、卡片内部的嵌套滚动区等）。
    /// 后两项用上一帧的结果：布局前还拿不到本帧的滚动偏移，一帧延迟看不出来。
    static PAGE_VIEWPORT: RefCell<Option<(Rect, f32, bool, bool)>> = const { RefCell::new(None) };

    /// 上一帧页面级滚动区两侧是否在渐隐。
    static PAGE_EDGES: RefCell<(bool, bool)> = const { RefCell::new((false, false)) };
}

/// 页面级滚动区。
///
/// 上下边缘的渐隐直接交给 egui 原生 fade（全局 `scroll.fade`，strength=1.0 / size=20），
/// 它取 `ui.stack().bg_color()` 作为淡出底色 —— 与启动页卡片内滚动区的效果完全一致：
/// 渐隐色带与所在区域的真实背景同色，不会在卡片边缘留下色带。
pub fn page_scroll<R>(
    ui: &mut egui::Ui,
    _fallback: Color32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let (prev_top, prev_bottom) = PAGE_EDGES.with(|v| *v.borrow());
    let fade_size = ui.spacing().scroll.fade.size;
    let out = egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 让阴影 / 描边知道自己在哪个可视区里、边缘淡出多高
            let prev = PAGE_VIEWPORT
                .with(|v| v.replace(Some((ui.clip_rect(), fade_size, prev_top, prev_bottom))));
            let inner = add(ui);
            PAGE_VIEWPORT.with(|v| v.replace(prev));
            inner
        });

    let viewport = out.inner_rect;
    let overflow = (out.content_size - viewport.size()).max(Vec2::ZERO);
    let offset = out.state.clamped_offset();
    let distance_from_bottom = (overflow.y - offset.y).max(0.0);
    // 下一帧的阴影淡出范围跟这一帧实际的渐隐一致
    PAGE_EDGES.with(|v| *v.borrow_mut() = (offset.y > 0.0, distance_from_bottom > 0.0));

    out.inner
}

/// 一块表面（连续圆角 + 无描边）。
pub fn surface<R>(
    ui: &mut egui::Ui,
    p: Palette,
    level: Level,
    padding: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    // 背景 / 投影必须画在内容**下面**，而 Frame 只能以圆角矩形填充，
    // 所以先占两个空位，等 Frame 布局完成后把超椭圆回填进去。
    let idx_sh = ui.painter().add(egui::Shape::Noop);
    let idx_bg = ui.painter().add(egui::Shape::Noop);
    // 填充写在 Frame 上：圆角用同半径的普通圆弧（比超椭圆略保守，完全落在
    // 超椭圆内部），看不见形状差异，却能给 ScrollArea 提供正确的
    // `stack.bg_color()`，让上下翻页渐隐淡出到卡片自身底色而不是页面底色。
    let resp = egui::Frame::NONE
        .fill(level_color(p, level))
        .corner_radius(egui::CornerRadius::same(theme::SQUIRCLE_CARD as u8))
        .inner_margin(Margin::same(padding as i8))
        .show(ui, add);
    let rect = resp.response.rect;
    paint_shadow(
        ui,
        idx_sh,
        rect,
        theme::SQUIRCLE_CARD,
        card_shadow_color(p),
        CARD_SHADOW_SPREAD,
        CARD_SHADOW_OFFSET,
        16,
    );
    ui.painter().set(
        idx_bg,
        squircle_shape(rect, theme::SQUIRCLE_CARD, level_color(p, level)),
    );
    outline(ui, rect, theme::SQUIRCLE_CARD, theme::hairline(&p));
    resp
}

/// 两栏页面（版本 / 服务器）用的侧栏面板。
///
/// 内边距与 `card` 一致（[`CARD_PAD`]），所有大卡片看起来是同一套盒子。
pub fn pane<R>(
    ui: &mut egui::Ui,
    p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let idx_sh = ui.painter().add(egui::Shape::Noop);
    let idx_bg = ui.painter().add(egui::Shape::Noop);
    // 同 `surface`：让面板内滚动区的渐隐取到卡片底色
    let resp = egui::Frame::NONE
        .fill(p.card)
        .corner_radius(egui::CornerRadius::same(theme::SQUIRCLE_CARD as u8))
        .inner_margin(Margin::same(CARD_PAD_I8))
        .show(ui, add);
    let rect = resp.response.rect;
    paint_shadow(
        ui,
        idx_sh,
        rect,
        theme::SQUIRCLE_CARD,
        card_shadow_color(p),
        CARD_SHADOW_SPREAD,
        CARD_SHADOW_OFFSET,
        16,
    );
    ui.painter()
        .set(idx_bg, squircle_shape(rect, theme::SQUIRCLE_CARD, p.card));
    outline(ui, rect, theme::SQUIRCLE_CARD, theme::hairline(&p));
    resp
}

/// 给圆角面板补一条向内收的细描边（只用于卡片类面板）。
///
/// 描边收进 0.5px 后完全落在面板内部，不会碰到页面裁剪边界，
/// 因此右侧和底部也能完整显示；形状与填充一样走超椭圆。
///
/// 线宽固定为**正好 1 个物理像素**，并把几何吸附到物理像素边界。
/// 描边的色量只有 1 个像素那么多，它落在哪里决定了它看不看得见：
/// 中心正好卡在像素边界上（如 `[1043.0, 1044.0]`），一个像素被整格涂满，
/// 就显出一道硬线；中心落在像素中间，就被均分成两个半格，淡到看不见。
/// 同一个面板左右两边的子像素相位本来就不可能一样，不吸附就会出现
/// 「只有一边有线」，所以这里统一对齐，四边深浅才一致。
///
/// 液态玻璃浮层（顶栏、底部 sheet）**不走这里**，它们完全不画描边，
/// 因为那里任何一点可见的边都会被当成多余的线，见 [`glass`]。
pub fn outline(ui: &egui::Ui, rect: egui::Rect, radius: f32, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let px = 1.0 / ppp;
    // 边界吸到物理像素格点上，描边中心（边界再向内 1px）就必然落在像素边界。
    // 偏差不到半个物理像素，肉眼看不出面板与内容之间的相对位移。
    let snap = |v: f32| (v * ppp).round() * px;
    let aligned = egui::Rect::from_min_max(
        egui::pos2(snap(rect.min.x), snap(rect.min.y)),
        egui::pos2(snap(rect.max.x), snap(rect.max.y)),
    );
    // 贴近滚动区边缘时描边一起淡出，否则卡片被裁断处会留下一条硬轮廓
    squircle_stroke(
        ui.painter(),
        aligned.shrink(px * 0.5),
        (radius - px * 0.5).max(0.0),
        px,
        color.gamma_multiply(edge_alpha(rect)),
    );
}

/// 卡片（兼容旧签名）。
pub fn card<R>(
    ui: &mut egui::Ui,
    p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    // 让卡片撑满可用宽度
    let width = ui.available_width();
    surface(ui, p, Level::Low, CARD_PAD, |ui| {
        ui.set_min_width((width - CARD_PAD * 2.0).max(0.0));
        add(ui)
    })
}

/// 呼吸感更强的行卡片：与 [`card`] 同构，但内边距走 8dp 节奏的 16px。
///
/// 供下载页这类以列表行为主、需要更宽松边距的页面使用。
pub fn card_spacious<R>(
    ui: &mut egui::Ui,
    p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let width = ui.available_width();
    surface(ui, p, Level::Low, CARD_PAD_ROW, |ui| {
        ui.set_min_width((width - CARD_PAD_ROW * 2.0).max(0.0));
        add(ui)
    })
}

/// 给一行可点卡片画选中态：淡主色填充 + 强调描边，形状与卡片一致。
///
/// 只负责视觉，不接管交互；调用方仍通过 `Response` 处理点击。
pub fn selected_row_frame(ui: &egui::Ui, rect: Rect, selected: bool, hovered: bool, p: Palette) {
    if selected {
        squircle(
            ui.painter(),
            rect,
            theme::SQUIRCLE_ITEM,
            theme::selected_fill(&p),
        );
        squircle_stroke(
            ui.painter(),
            rect.shrink(0.75),
            theme::SQUIRCLE_ITEM - 0.75,
            1.5,
            theme::selected_stroke(&p),
        );
    } else if hovered {
        squircle(ui.painter(), rect, theme::SQUIRCLE_ITEM, p.card_hover);
    }
}

/// 矢量勾选徽标：替代 `✓` 字符，避免缺字形出现方块。
pub fn check_badge(ui: &egui::Ui, center: Pos2, radius: f32, p: Palette) {
    let r = radius.max(6.0);
    ui.painter()
        .circle_filled(center, r, p.primary.gamma_multiply(0.18));
    theme::draw_icon(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(r * 1.12)),
        Icon::Check,
        p.primary,
    );
}

/// 带标题的卡片。
pub fn card_titled<R>(
    ui: &mut egui::Ui,
    p: Palette,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    card(ui, p, |ui| {
        ui.label(
            RichText::new(title)
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text),
        );
        ui.add_space(theme::GAP_SM);
        add(ui)
    })
}

/// 带标题的卡片（16dp 节奏内边距）。
pub fn card_titled_spacious<R>(
    ui: &mut egui::Ui,
    p: Palette,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    card_spacious(ui, p, |ui| {
        ui.label(
            RichText::new(title)
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text),
        );
        ui.add_space(theme::SPACE_8);
        add(ui)
    })
}

/// 与父级同色的卡片：只做左右内边距与分节，不产生第二层底色。
///
/// 用于「卡片里再分节」的场景（例如版本页右侧详情）。
/// 普通 `card` 是浅一档的表面色，套在卡片里会形成双层背景，
/// 这里保持透明并只留出与普通卡片一致的水平内边距（10 + 外层 8 = 18）。
pub fn card_flat<R>(
    ui: &mut egui::Ui,
    _p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let width = ui.available_width();
    egui::Frame::NONE
        .corner_radius(theme::RADIUS_CARD)
        .inner_margin(Margin {
            left: CARD_PAD_I8,
            right: CARD_PAD_I8,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.set_min_width((width - CARD_PAD * 2.0).max(0.0));
            add(ui)
        })
}

/// 带标题的同色卡片（不产生第二层底色）。
pub fn card_titled_flat<R>(
    ui: &mut egui::Ui,
    p: Palette,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    card_flat(ui, p, |ui| {
        ui.label(
            RichText::new(title)
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text),
        );
        ui.add_space(theme::GAP_SM);
        add(ui)
    })
}

/// 液态玻璃浮层：不透明玻璃填充。
///
/// 不能用 `Shape::convex_polygon` 画圆角矩形（egui 三角化会画出楔形补集），
/// 也不能用半透明填充盖在有内容的区域上（没有背景模糊会透字）。
///
/// **不画描边**：玻璃边色在浅色下只有 4.7% 黑，本意是造一层若有若无的高光，
/// 但抗锯齿总会把这点色量压进某个整像素，最终效果是面板某一条边上凭空
/// 多出一道竖线。玻璃浮层靠填充与底色的亮度差已经足够分层，不需要描边。
pub fn glass<R>(
    ui: &mut egui::Ui,
    p: Palette,
    radius: f32,
    padding: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let idx_bg = ui.painter().add(egui::Shape::Noop);
    let resp = egui::Frame::NONE
        .inner_margin(Margin::same(padding as i8))
        .show(ui, add);
    let rect = resp.response.rect;
    ui.painter()
        .set(idx_bg, squircle_shape(rect, radius, p.glass_solid));
    resp
}

/// 对话框内边距（外框由 [`DialogCanvas`] 自绘超椭圆，Frame 只负责排版）。
pub const DIALOG_PAD: f32 = 20.0;

/// 对话框外框：卡片底 + 大圆角 + 柔和投影，去掉 egui 默认标题栏和描边。
///
/// 背景与描边不用 Frame 画（Frame 只有普通圆角），改为透明外框，
/// 由内容区首尾的 [`DialogCanvas`] 回填超椭圆。
pub fn dialog_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card)
        .corner_radius(egui::CornerRadius::same(theme::SQUIRCLE_SHEET as u8))
        .stroke(egui::Stroke::NONE)
        .inner_margin(Margin::same(DIALOG_PAD as i8))
}

/// 本帧弹窗外框的登记表（每帧开始由 [`reset_dialog_rects`] 清空）。
///
/// 弹窗画在 `egui::Window` 自己的图层上，和页面控件不在同一层，无法直接
/// 从 `Ui` 判断"这次点击落在哪个弹窗里"。所以在 [`DialogCanvas::end`] 里
/// 把外框写进 `ctx` 的临时数据，供遮罩判断点击是落在弹窗内还是弹窗外。
fn dialog_rects_id() -> egui::Id {
    egui::Id::unique("bcl-dialog-rects")
}

/// 清空上一帧的弹窗登记（绘制弹窗之前调用）。
pub fn reset_dialog_rects(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(dialog_rects_id(), Vec::<Rect>::new()));
}

/// 登记一个弹窗外框。
pub fn note_dialog_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| {
        let mut rects = d
            .get_temp::<Vec<Rect>>(dialog_rects_id())
            .unwrap_or_default();
        rects.push(rect);
        d.insert_temp(dialog_rects_id(), rects);
    });
}

/// 本帧所有弹窗的外框。
pub fn dialog_rects(ctx: &egui::Context) -> Vec<Rect> {
    ctx.data(|d| d.get_temp::<Vec<Rect>>(dialog_rects_id()))
        .unwrap_or_default()
}

/// 弹窗遮罩：压暗背景，并吞掉落在弹窗外的点击。
///
/// egui 是立即模式、拿不到背景像素，做不了真正的高斯模糊；这里用跟随
/// 窗口圆角的半透明遮罩代替，视觉上是"背景沉下去、弹窗浮起来"。
///
/// 遮罩在页面控件之后注册，按 egui 的命中规则（同层后注册优先）会先于
/// 页面控件收到点击，因此弹窗打开时背景按钮不会再生效。
/// 「点击外部关闭」由调用方读原始指针事件 + [`dialog_rects`] 判断，
/// 不依赖这里的 `Response`（自定义窗口的命中可能被滚动区抢走）。
///
/// `rect` 必须是窗口**圆角外框**（不含四周留给阴影的透明边距），
/// 否则遮罩会把透明边距也涂黑，窗口外面会多出一圈方形暗边。
pub fn dialog_backdrop(ui: &mut egui::Ui, rect: Rect, p: Palette, radius: f32) {
    let dim = if p.dark {
        Color32::from_black_alpha(120)
    } else {
        Color32::from_black_alpha(40)
    };
    squircle(ui.painter(), rect, radius, dim);
    ui.interact(
        rect,
        egui::Id::unique("bcl-dialog-backdrop"),
        Sense::click(),
    );
}

/// 弹窗超椭圆外框的占位器：在内容开头占两个空位，结尾回填投影与底色。
///
/// 占位保证外框永远画在内容下面，而 Frame 只负责内边距。
pub struct DialogCanvas {
    layer: egui::LayerId,
    opacity: f32,
    idx_sh: egui::layers::ShapeIdx,
    idx_bg: egui::layers::ShapeIdx,
}

impl DialogCanvas {
    /// 弹窗专用的 painter。
    ///
    /// `egui::Window` 内部用 `Resize` 把内容裁剪到**窗口矩形**，
    /// 而阴影本来就该画在矩形外面 —— 用 `ui.painter()` 会让左侧 / 上方的
    /// 阴影被裁掉（只有右侧、下方恰好落在窗口的多余尺寸里才看得见）。
    /// 这里改取同一图层的裸 painter（只受视口裁剪），形状插入顺序不变，
    /// 仍然压在内容下面，同时保留窗口淡入淡出的透明度。
    fn layer_painter(ctx: &egui::Context, layer: egui::LayerId, opacity: f32) -> egui::Painter {
        let mut painter = ctx.layer_painter(layer);
        painter.multiply_opacity(opacity);
        painter
    }

    pub fn begin(ui: &mut egui::Ui) -> Self {
        let layer = ui.layer_id();
        let opacity = ui.opacity();
        let painter = Self::layer_painter(ui.ctx(), layer, opacity);
        Self {
            layer,
            opacity,
            idx_sh: painter.add(egui::Shape::Noop),
            idx_bg: painter.add(egui::Shape::Noop),
        }
    }

    /// 回填外框。
    ///
    /// `rect` 必须传 `egui::Window::show` 返回的**外框矩形**（含 Frame 内边距）。
    /// 不能用内容矩形 `ui.min_rect()`：窗口被拖大时内容不会跟着变大，
    /// 外框会缩在窗口内部，看起来像「弹窗里又套了一个圆角框」，
    /// 阴影也会画进弹窗自己的底色上。
    pub fn end(self, ctx: &egui::Context, rect: Rect, p: Palette) {
        // 登记外框：遮罩靠它区分「点在弹窗内」和「点在弹窗外」
        note_dialog_rect(ctx, rect);
        let painter = Self::layer_painter(ctx, self.layer, self.opacity);
        painter.set(
            self.idx_sh,
            shadow_shape(
                rect,
                theme::SQUIRCLE_SHEET,
                Color32::from_black_alpha(if p.dark { 120 } else { 48 }),
                22.0,
                6.0,
                22,
            ),
        );
        painter.set(
            self.idx_bg,
            squircle_shape(rect, theme::SQUIRCLE_SHEET, p.card),
        );
        squircle_stroke(
            &painter,
            rect.shrink(0.5),
            theme::SQUIRCLE_SHEET - 0.5,
            1.0,
            theme::hairline(&p),
        );
    }
}

/// 可编辑的版本输入框：普通输入 + 下拉候选。
///
/// 设计意图：既允许手输任意版本（清单未加载 / 新版本），又从 manifest、现有实例
/// 中提供候选项，避免用户为了切版本离开资源页。实现上仍复用 [`text_input`] 的
/// BCL 输入样式，只为右侧箭头增加一个不抢焦点的命中区。
pub fn version_combo(
    ui: &mut egui::Ui,
    p: Palette,
    id: &'static str,
    value: &mut String,
    hint: &str,
    suggestions: &[String],
    width: f32,
) -> Response {
    // 右侧给箭头留 20px，长 hint 不会抵到箭头上
    let (input_resp, input_rect) = text_input_with_frame(ui, p, value, hint, width, 20.0);
    let popup_id = egui::Id::unique(("bcl-version-combo", id));
    let mut open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(popup_id).unwrap_or(false));

    // text_input 已把光标推进到输入框末尾；这里把箭头叠在输入框右缘，
    // 命中区铺满右侧留白（不是只中间一小条），但不改变输入框本身的布局节奏。
    let arrow_rect = egui::Rect::from_min_max(
        egui::pos2(input_rect.right() - 28.0, input_rect.top()),
        egui::pos2(input_rect.right(), input_rect.bottom()),
    );
    let arrow_resp = ui.interact(arrow_rect, popup_id.with("arrow"), egui::Sense::click());
    if arrow_resp.clicked() {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(popup_id, open));
        ui.ctx().request_repaint();
    }

    // 没有候选时箭头不能停在"已展开"：弹层不会出现，也没有别的地方会关它，
    // 否则箭头会一直朝上，等候选回来时又突然弹出来。
    if open && suggestions.is_empty() {
        open = false;
        ui.ctx().data_mut(|d| d.insert_temp(popup_id, false));
    }

    if open && !suggestions.is_empty() {
        let area = egui::Area::new(popup_id.with("popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(input_rect.left_bottom() + egui::Vec2::new(0.0, 4.0))
            .constrain(true);
        let shown = area.show(ui.ctx(), |ui| {
            let idx_bg = ui.painter().add(egui::Shape::Noop);
            let mut clicked_row = false;
            let frame = egui::Frame::NONE
                .fill(p.card)
                .corner_radius(CornerRadius::same(theme::SQUIRCLE_ITEM as u8))
                .inner_margin(Margin::same(6));
            let inner = frame.show(ui, |ui| {
                ui.set_min_width((width - 12.0).max(120.0));
                ui.set_max_width((width - 12.0).max(120.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for item in suggestions {
                            let selected = item == value;
                            let row = combo_item(ui, p, selected, item.clone());
                            if row.clicked() {
                                *value = item.clone();
                                clicked_row = true;
                                ui.ctx().request_repaint();
                            }
                        }
                    })
                    .inner
            });
            let rect = inner.response.rect;
            ui.painter()
                .set(idx_bg, squircle_shape(rect, theme::SQUIRCLE_ITEM, p.card));
            outline(ui, rect, theme::SQUIRCLE_ITEM, theme::hairline(&p));
            clicked_row
        });
        let clicked_row = shown.inner;
        let outside = ui.ctx().input(|i| {
            i.pointer.any_click()
                && i.pointer.interact_pos().is_some_and(|pos| {
                    !shown.response.rect.contains(pos) && !input_rect.contains(pos)
                })
        });
        if clicked_row || outside || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.ctx().data_mut(|d| d.insert_temp(popup_id, false));
            ui.ctx().request_repaint();
        }
    }

    // 折线箭头：与 [`combo`] 保持完全一致的几何与配色，纯矢量不依赖字体符号。
    let c = egui::pos2(input_rect.right() - 15.0, input_rect.center().y);
    let s = 4.6;
    let dir = if open { -1.0 } else { 1.0 };
    ui.painter().add(egui::Shape::line(
        vec![
            egui::pos2(c.x - s, c.y - s * 0.45 * dir),
            egui::pos2(c.x, c.y + s * 0.45 * dir),
            egui::pos2(c.x + s, c.y - s * 0.45 * dir),
        ],
        Stroke::new(
            1.4,
            if arrow_resp.hovered() {
                p.text
            } else {
                p.text_faint
            },
        ),
    ));

    input_resp
}

/// 输入框下的轻量状态点：用主题色矢量圆点表示"已指定/未指定"。
pub fn state_dot(ui: &mut egui::Ui, p: Palette, active: bool, label: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
        ui.painter().circle_filled(
            rect.center(),
            3.0,
            if active { p.primary } else { p.text_faint },
        );
        ui.label(
            RichText::new(label)
                .size(theme::FONT_CAPTION)
                .color(if active { p.text_dim } else { p.text_faint }),
        );
    });
}

/// 固定尺寸的液态玻璃面板。
///
/// 与 [`glass`] 一样先占位再回填超椭圆，保证形状与内容顺序正确；
/// 同样不画描边，理由见 [`glass`]。
pub fn glass_sized<R>(
    ui: &mut egui::Ui,
    p: Palette,
    size: Vec2,
    radius: f32,
    padding: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let idx_bg = ui.painter().add(egui::Shape::Noop);
    let resp = egui::Frame::NONE
        .inner_margin(Margin::same(padding as i8))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(
                (size.x - padding * 2.0).max(1.0),
                (size.y - padding * 2.0).max(1.0),
            ));
            add(ui)
        });
    let rect = resp.response.rect;
    ui.painter()
        .set(idx_bg, squircle_shape(rect, radius, p.glass));
    resp.inner
}

// ---------------------------------------------------------------------------
// 文字
// ---------------------------------------------------------------------------

/// 大标题（页面一级标题）。
///
/// 统一走 `FONT_TITLE` 模块化字号；副标题用 `FONT_CAPTION`，避免出现 30/24/22
/// 三种"看起来差不多但就是不齐"的标题尺寸。
pub fn large_title(ui: &mut egui::Ui, p: Palette, title: &str, subtitle: &str) {
    ui.label(
        RichText::new(title)
            .size(theme::FONT_TITLE)
            .strong()
            .color(p.text),
    );
    if !subtitle.is_empty() {
        ui.add_space(theme::SPACE_4);
        ui.label(
            RichText::new(subtitle)
                .size(theme::FONT_CAPTION)
                .color(p.text_dim),
        );
    }
}

/// 页面标题（兼容旧签名）。
pub fn page_title(ui: &mut egui::Ui, p: Palette, title: &str, subtitle: &str) {
    large_title(ui, p, title, subtitle);
    ui.add_space(theme::SPACE_12);
}

/// 大卡片之间的垂直间隔：补上默认 item_spacing，使视觉间距恰好等于 PAGE_GAP。
pub fn v_gap(ui: &mut egui::Ui) {
    let missing = (theme::PAGE_GAP - ui.spacing().item_spacing.y).max(0.0);
    ui.add_space(missing);
}

/// 自绘下拉框：超椭圆按钮 + 超椭圆弹层。
///
/// 用法与 `egui::ComboBox` 一致：
/// `combo(p, "id").selected_text(...).width(...).show_ui(ui, |ui| ...)`，
/// 弹层里的条目用 [`combo_item`] 绘制（点中后自动收起）。
pub struct Combo {
    id: egui::Id,
    p: Palette,
    selected: egui::WidgetText,
    width: Option<f32>,
    height: f32,
}

pub fn combo(p: Palette, id: &'static str) -> Combo {
    Combo {
        id: egui::Id::unique(("bcl-combo", id)),
        p,
        selected: egui::WidgetText::from(""),
        width: None,
        height: theme::BTN_H,
    }
}

impl Combo {
    pub fn selected_text(mut self, text: impl Into<egui::WidgetText>) -> Self {
        self.selected = text.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// 覆盖默认高度（默认 [`theme::BTN_H`]）。只在确实需要与输入框等高度时用。
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn show_ui<R>(
        self,
        ui: &mut egui::Ui,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        let p = self.p;
        let width = self.width.unwrap_or_else(|| ui.available_width()).max(64.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, self.height), Sense::click());
        let (hover, press) = hover_press(ui, &resp);

        // 开关状态存在 ctx 的临时数据里，跨帧保持
        let open_id = self.id.with("open");
        let mut open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(open_id))
            .unwrap_or(false);
        if resp.clicked() {
            open = !open;
        }

        // 按钮底 + 悬停高亮
        squircle(
            ui.painter(),
            rect.shrink(press),
            theme::SQUIRCLE_ITEM,
            p.surface_high,
        );
        if hover > 0.01 {
            squircle(
                ui.painter(),
                rect.shrink(press),
                theme::SQUIRCLE_ITEM,
                p.card_hover.gamma_multiply(hover),
            );
        }
        outline(ui, rect, theme::SQUIRCLE_ITEM, theme::hairline(&p));

        let text_color = p.text;
        let galley = truncated_galley(
            ui,
            self.selected.text(),
            egui::FontId::proportional(13.0),
            text_color,
            (width - 42.0).max(16.0),
        );
        ui.painter().galley(
            egui::pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0),
            galley,
            text_color,
        );

        // 折线箭头：打开时翻转
        let c = egui::pos2(rect.right() - 15.0, rect.center().y);
        let s = 4.6;
        let dir = if open { -1.0 } else { 1.0 };
        ui.painter().add(egui::Shape::line(
            vec![
                egui::pos2(c.x - s, c.y - s * 0.45 * dir),
                egui::pos2(c.x, c.y + s * 0.45 * dir),
                egui::pos2(c.x + s, c.y - s * 0.45 * dir),
            ],
            Stroke::new(1.4, p.text_faint),
        ));

        let mut picked_inner = None;
        if open {
            let area = egui::Area::new(self.id.with("popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.left_bottom() + Vec2::new(0.0, 4.0))
                .constrain(true);
            let shown = area.show(ui.ctx(), |ui| {
                let idx_sh = ui.painter().add(egui::Shape::Noop);
                let idx_bg = ui.painter().add(egui::Shape::Noop);
                let frame = egui::Frame::NONE
                    .fill(p.card)
                    .corner_radius(CornerRadius::same(theme::SQUIRCLE_ITEM as u8))
                    .inner_margin(Margin::same(6));
                let shown = frame.show(ui, |ui| {
                    let inner_w = (width - 12.0).max(64.0);
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .auto_shrink([false, true])
                        .show(ui, add)
                        .inner
                });
                let r = shown.response.rect;
                ui.painter().set(
                    idx_sh,
                    shadow_shape(r, theme::SQUIRCLE_ITEM, card_shadow_color(p), 12.0, 3.0, 16),
                );
                ui.painter()
                    .set(idx_bg, squircle_shape(r, theme::SQUIRCLE_ITEM, p.card));
                outline(ui, r, theme::SQUIRCLE_ITEM, theme::hairline(&p));
                shown.inner
            });
            let popup_rect = shown.response.rect;
            picked_inner = Some(shown.inner);

            // 关闭：选中某项 / Esc / 点到按钮和弹层以外
            let picked = ui
                .ctx()
                .data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("bcl-combo-picked")))
                .unwrap_or(false);
            let escaped = ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
            let elsewhere = ui.ctx().input(|i| {
                i.pointer.any_click()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| !popup_rect.contains(pos) && !rect.contains(pos))
            });
            if picked || escaped || elsewhere {
                open = false;
            }
        }

        ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
        egui::InnerResponse::new(picked_inner, resp)
    }
}

/// 下拉弹层里的一行。`clicked()` 语义与 `selectable_label` 一致；
/// 点中后由 [`Combo`] 统一收起弹层。
pub fn combo_item(
    ui: &mut egui::Ui,
    p: Palette,
    selected: bool,
    text: impl Into<egui::WidgetText>,
) -> Response {
    let wt: egui::WidgetText = text.into();
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, theme::BTN_H_SM), Sense::click());
    let (hover, press) = hover_press(ui, &resp);

    let bg = if selected {
        p.primary_bg
    } else if hover > 0.01 {
        p.card_hover.gamma_multiply(hover)
    } else {
        Color32::TRANSPARENT
    };
    if bg.a() > 0 {
        squircle(ui.painter(), rect.shrink(press), theme::SQUIRCLE_SMALL, bg);
    }

    let color = if selected { p.primary } else { p.text };
    let galley = truncated_galley(
        ui,
        wt.text(),
        egui::FontId::proportional(theme::FONT_BODY),
        color,
        (width - 40.0).max(16.0),
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );

    if selected {
        theme::draw_icon(
            ui.painter(),
            Rect::from_center_size(
                egui::pos2(rect.right() - 16.0, rect.center().y),
                Vec2::splat(12.0),
            ),
            Icon::Check,
            p.primary,
        );
    }
    if resp.clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("bcl-combo-picked"), true));
    }
    resp
}

/// 带底色的矩形行（列表项、提示条）：超椭圆填充 + 超椭圆描边。
///
/// 背景在内容下方回填，描边在内容之后绘制，形状与卡片一致。
pub fn row<R>(
    ui: &mut egui::Ui,
    radius: f32,
    fill: Color32,
    border: Color32,
    margin: Margin,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let idx_bg = ui.painter().add(egui::Shape::Noop);
    let resp = egui::Frame::NONE.inner_margin(margin).show(ui, add);
    let rect = resp.response.rect;
    ui.painter().set(idx_bg, squircle_shape(rect, radius, fill));
    if border.a() > 0 {
        squircle_stroke(ui.painter(), rect.shrink(0.5), radius - 0.5, 1.0, border);
    }
    resp
}

/// 实心小按钮（主色底 + 高亮字），用于列表行里的「安装」等操作。
pub fn solid_button(
    ui: &mut egui::Ui,
    p: Palette,
    label: &str,
    size: Vec2,
    font_size: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (hover, press) = hover_press(ui, &resp);
    let draw = rect.shrink(press);
    let bg = blend(p.primary, Color32::WHITE, 0.12 * hover);
    squircle(ui.painter(), draw, theme::SQUIRCLE_SMALL, bg);
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(font_size),
        p.on_primary,
    );
    ui.painter()
        .galley(draw.center() - galley.size() / 2.0, galley, p.on_primary);
    resp
}

/// 分组小标题。
pub fn section(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.add_space(theme::SPACE_4);
    ui.label(
        RichText::new(text)
            .size(theme::FONT_CAPTION)
            .color(p.text_faint),
    );
    ui.add_space(theme::SPACE_4);
}

/// 一行"标签 : 值"。
/// 单行排版并按实际像素宽度截断（超出补省略号）。
///
/// 中英文混排时按字符数截断会失准（一个汉字约等于两个拉丁字符宽），
/// 自绘列表项统一走这个函数，避免文字顶出卡片。
pub fn truncated_galley(
    ui: &egui::Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = max_width.max(8.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// 键值行：值过长时按剩余宽度截断，不会顶出卡片。
pub fn kv_row(ui: &mut egui::Ui, p: Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        // 键略淡、值用正文色：扫一眼就能把"标签"和"内容"分开
        ui.label(
            RichText::new(key)
                .size(theme::FONT_BODY)
                .color(p.text_faint),
        );
        let room = (ui.available_width() - 4.0).max(40.0);
        let galley = truncated_galley(ui, value, egui::FontId::proportional(13.0), p.text, room);
        let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
        ui.painter().galley(rect.left_top(), galley, p.text);
    });
}

/// 空状态（带图标）。
///
/// 只有一行灰字太"空"，给一个淡色圆角底座 + 线框图标，
/// 读起来是"这里还没内容"，而不是"界面坏了"。
pub fn empty_state_icon(ui: &mut egui::Ui, p: Palette, icon: Icon, text: &str) {
    ui.add_space(28.0);
    empty_state_body(ui, p, icon, text);
    ui.add_space(28.0);
}

/// 空状态（在剩余高度内垂直居中）。
///
/// 两栏页面里的空白面板动辄几百像素高，内容贴着顶部会让人觉得"还没渲染完"，
/// 这里按剩余可用高度算上边距，把图标 + 文案整体放到视觉中心。
/// 只在确定没有后续内容时使用（居中依赖 `available_height`）。
pub fn empty_state_icon_fill(ui: &mut egui::Ui, p: Palette, icon: Icon, text: &str) {
    // 图标 44 + 间隔 10 + 一行正文（按 22 估高）
    const BLOCK_H: f32 = 44.0 + 10.0 + 22.0;
    let free = ui.available_height() - BLOCK_H;
    ui.add_space((free * 0.5).max(28.0));
    empty_state_body(ui, p, icon, text);
}

fn empty_state_body(ui: &mut egui::Ui, p: Palette, icon: Icon, text: &str) {
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
        // 用主色的淡底而不是灰底：空状态是页面里唯一的"颜色焦点"，
        // 灰底色在浅色卡片上几乎看不出来
        squircle(ui.painter(), rect, 15.0, p.primary_bg);
        theme::draw_icon(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(20.0)),
            icon,
            p.primary,
        );
        ui.add_space(10.0);
        ui.label(RichText::new(text).size(theme::FONT_BODY).color(p.text_dim));
    });
}

/// 空状态（默认图标）。
pub fn empty_state(ui: &mut egui::Ui, p: Palette, text: &str) {
    empty_state_icon(ui, p, Icon::Info, text);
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

/// 悬停 / 按压进度（0~1），所有自绘按钮共用同一套时间常数。
///
/// 按压用更短的时间（0.06s）：按下和抬起都要"立刻"有反馈。
/// 这里同时把鼠标光标切成手型 —— 不依赖 egui 内建控件的行为，
/// 自绘按钮也能有一致的"可点"提示。
pub fn hover_press(ui: &egui::Ui, resp: &Response) -> (f32, f32) {
    let ctx = ui.ctx();
    let hover = ctx.animate_bool_with_time(
        resp.id.with("hov"),
        resp.enabled() && resp.hovered(),
        theme::MOTION_FAST,
    );
    let press = ctx.animate_bool_with_time(
        resp.id.with("press"),
        resp.enabled() && resp.is_pointer_button_down_on(),
        0.06,
    );
    if resp.enabled() && resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (hover, press)
}

/// 带 MOTION 令牌的选中/展开进度，供下载页等自绘控件复用。
///
/// 当前应用未暴露系统级 reduced-motion 偏好（egui 0.37 也无跨平台读取接口），
/// 因此这里只做轻微的过渡（MOTION_FAST / MOTION_BASE），并依赖 egui 在动画
/// 进行中自动请求重绘；不引入常驻定时器或高开销逐帧动画。
pub fn motion_value(ui: &egui::Ui, id: egui::Id, target: bool, fast: bool) -> f32 {
    let time = if fast {
        theme::MOTION_FAST
    } else {
        theme::MOTION_BASE
    };
    let value = ui.ctx().animate_bool_with_time(id, target, time);
    // 动画尚未到位时显式补一帧，避免离线/低频刷新下停在中间态。
    if (value - f32::from(target)).abs() > 0.01 {
        ui.ctx().request_repaint();
    }
    value
}

/// 三点脉冲加载指示器（自绘，替代单 spinner，给出"正在来数据"的动感）。
///
/// 三个圆点的透明度按时间相位错开；`egui` 的时间由 ctx 提供，不引入常驻定时器。
/// 用 MOTION_FAST 作为一轮脉冲的节奏，视觉上与悬停反馈同一速度族。
pub fn loading_dots(ui: &mut egui::Ui, p: Palette, label: &str) {
    let t = ui.ctx().time();
    // 请求下一帧，保持脉冲连续；只在加载区可见时调用，不会常驻。
    ui.ctx().request_repaint_after_secs(theme::MOTION_FAST);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(theme::SPACE_8);
        let r = 4.0;
        for i in 0..3 {
            let phase = (t / theme::MOTION_FAST as f64 + i as f64 * 0.33).sin() * 0.5 + 0.5;
            let a = 0.25 + 0.75 * phase as f32;
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(r * 2.0 + 4.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), r, p.primary.gamma_multiply(a));
        }
        if !label.is_empty() {
            ui.label(
                RichText::new(label)
                    .size(theme::FONT_CAPTION)
                    .color(p.text_dim),
            );
        }
    });
}

/// 加载骨架单行：淡色圆角条 + 轻微呼吸，宽度可指定比例。
///
/// 用在加载器版本抽屉里，版本数据未到达前先占据与真实行相同的高度，
/// 数据到位后替换成列表时不会发生布局跳变。
pub fn skeleton_row(ui: &mut egui::Ui, p: Palette, width_ratio: f32) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), theme::SKELETON_ROW_H),
        egui::Sense::hover(),
    );
    let base = p.surface_highest;
    let shimmer = p.card_hover;
    let breathe = (ui.ctx().time().sin() * 0.5 + 0.5) as f32;
    let fill = blend(base, shimmer, 0.55 * breathe);
    // 骨架可见时保持呼吸动画连续。
    ui.ctx().request_repaint_after_secs(theme::MOTION_BASE);
    let bar = Rect::from_min_size(
        rect.min + Vec2::new(theme::SPACE_12, theme::SKELETON_ROW_H / 2.0 - 6.0),
        Vec2::new(
            (rect.width() * width_ratio.clamp(0.12, 1.0)).max(24.0),
            12.0,
        ),
    );
    squircle(ui.painter(), bar, 6.0, fill);
}

/// 底部粘性操作条：把主操作固定在可视区域底部并留出安全边距。
///
/// `add` 只负责放按钮；本函数提供一条与页面同宽的薄底 + 顶部分隔线，
/// 并把按钮垂直居中。配合调用方为列表预留的高度，620px 窗口也不会裁掉按钮。
pub fn sticky_action_bar<R>(
    ui: &mut egui::Ui,
    p: Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width, theme::STICKY_ACTION_H),
        egui::Sense::hover(),
    );
    // 顶部分隔线：只是一条色差，不抢内容注意力。
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0, theme::hairline(&p)),
    );
    let inner = ui.allocate_ui_with_layout(
        rect.size(),
        Layout::centered_and_justified(egui::Direction::TopDown),
        add,
    );
    // 底部安全留白：避免按钮贴住窗口下沿。
    ui.add_space(theme::STICKY_ACTION_BOTTOM_GAP);
    inner.inner
}

/// 加载器徽标：给资源版本选择器旁显示"实例所用加载器"。
///
/// 颜色之外还有文字本身，符合"状态不只靠颜色传达"的要求。
pub fn loader_badge(ui: &mut egui::Ui, p: Palette, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(theme::FONT_CAPTION),
        p.primary,
    );
    let pad = Vec2::new(theme::SPACE_8, theme::SPACE_4);
    let size = galley.size() + pad * 2.0;
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    squircle(ui.painter(), rect, rect.height() / 2.0, p.primary_bg);
    squircle_stroke(
        ui.painter(),
        rect.shrink(0.5),
        rect.height() / 2.0 - 0.5,
        1.0,
        p.primary.gamma_multiply(0.5),
    );
    ui.painter().galley(rect.min + pad, galley, p.primary);
}

/// 只有图标的小按钮（音乐控制等）。
pub fn icon_button(ui: &mut egui::Ui, p: Palette, icon: Icon, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let (hover, press) = hover_press(ui, &resp);
    let draw = rect.shrink(press);
    if hover > 0.01 {
        squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_ITEM,
            p.card_hover.gamma_multiply(hover),
        );
    }
    let color = if hover > 0.5 { p.primary } else { p.text_dim };
    theme::draw_icon(
        ui.painter(),
        Rect::from_center_size(draw.center(), Vec2::splat(size * 0.55)),
        icon,
        color,
    );
    resp
}

/// 一行「成功 / 失败」状态：矢量勾叉 + 文字。
///
/// 不用 `✓` / `✗` 字符 —— Windows 上缺字形会显示成方块。
pub fn status_line(ui: &mut egui::Ui, p: Palette, ok: bool, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
        theme::draw_icon(
            ui.painter(),
            rect,
            if ok { Icon::Check } else { Icon::Cross },
            if ok { p.success } else { p.danger },
        );
        ui.label(RichText::new(text).size(theme::FONT_CAPTION).color(if ok {
            p.success
        } else {
            p.danger
        }));
    });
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

    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(theme::BTN_FONT),
        fg0,
    );
    let pad = Vec2::new(theme::BTN_PAD_X, 0.0);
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
            egui::FontId::proportional(theme::BTN_FONT),
            p.text_faint,
        );
        ui.painter()
            .galley(rect.center() - dim.size() / 2.0, dim, p.text_faint);
        return resp;
    }

    let (hover, press) = hover_press(ui, &resp);

    // 悬停只做颜色渐亮，不做上浮 / 外扩阴影：
    // 页面顶部的按钮离裁剪边界很近，上浮和阴影会被裁掉半截。
    // 按压则向内收 1px、颜色压深，绘制区域始终在控件矩形内部。
    let draw = rect.shrink(press);
    let bg = match kind {
        ButtonKind::Plain => {
            // 文字按钮平时完全透明，悬停/按下才浮出一层极淡的主色底
            let a = (0.10 * hover + 0.08 * press).min(0.24);
            Color32::from_rgba_unmultiplied(
                p.primary.r(),
                p.primary.g(),
                p.primary.b(),
                (a * 255.0) as u8,
            )
        }
        _ => {
            let lit = blend(
                bg0,
                Color32::WHITE,
                if p.dark { 0.10 * hover } else { 0.06 * hover },
            );
            blend(lit, Color32::BLACK, 0.08 * press)
        }
    };
    if bg.a() > 0 {
        squircle(ui.painter(), draw, theme::SQUIRCLE_BUTTON, bg);
    }
    // 悬停时在内部描一圈高光：读起来像按钮"被点亮"，
    // 内收 0.5px 绘制，贴页面边缘也不会被裁掉
    if hover > 0.01 && !matches!(kind, ButtonKind::Plain) {
        squircle_stroke(
            ui.painter(),
            draw.shrink(0.5),
            theme::SQUIRCLE_BUTTON - 0.5,
            1.0,
            Color32::from_white_alpha((22.0 * hover) as u8),
        );
    }
    ui.painter()
        .galley(draw.center() - galley.size() / 2.0, galley, fg0);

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
    paint_button(ui, p, text, ButtonKind::Filled, true, theme::BTN_H)
}

/// 主按钮（可控启用态）。
pub fn primary_button_enabled(
    ui: &mut egui::Ui,
    p: Palette,
    text: &str,
    enabled: bool,
) -> Response {
    paint_button(ui, p, text, ButtonKind::Filled, enabled, theme::BTN_H)
}

/// 次要按钮（色调）。与主按钮等高，并排时不会一高一矮。
pub fn ghost_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Tonal, true, theme::BTN_H)
}

/// 纯文字按钮。
pub fn text_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Plain, true, theme::BTN_H_SM)
}

/// 大号主按钮（启动页主操作 / 详情页主操作）。
pub fn primary_button_large(ui: &mut egui::Ui, p: Palette, text: &str, enabled: bool) -> Response {
    paint_button(ui, p, text, ButtonKind::Filled, enabled, theme::BTN_H_LG)
}

/// 行内小按钮：列表行操作、卡片右上角等。
///
/// 高度固定 [`theme::BTN_H_SM`]，字号固定 [`theme::FONT_CAPTION`]；
/// 颜色由调用方给（普通操作传 text_dim，危险操作传 danger）。
pub fn small_button(ui: &mut egui::Ui, _p: Palette, text: &str, color: Color32) -> Response {
    let height = theme::BTN_H_SM;
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(theme::FONT_CAPTION),
        color,
    );
    let size = Vec2::new(galley.size().x + theme::BTN_PAD_X_SM * 2.0, height);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (hover, press) = hover_press(ui, &resp);
    let draw = rect.shrink(press);

    // 底色用按钮自身颜色兑水：危险按钮悬停就是淡红，普通按钮是淡灰
    let alpha = (0.09 * hover + 0.07 * press).min(0.2);
    squircle(
        ui.painter(),
        draw,
        theme::SQUIRCLE_BUTTON,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (alpha * 255.0) as u8),
    );
    ui.painter()
        .galley(draw.center() - galley.size() / 2.0, galley, color);
    resp
}

/// 分段选择按钮（标签栏 / 内存模式 / 筛选器）。
///
/// 选中态用主色淡底 + 主色文字，未选中时只在悬停/按下出现底色，
/// 选中切换走 MOTION_BASE，和导航项是同一节奏。
pub fn seg_button(ui: &mut egui::Ui, p: Palette, label: &str, selected: bool) -> Response {
    let font = egui::FontId::proportional(theme::BTN_FONT);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), p.text);
    let size = Vec2::new(galley.size().x + theme::BTN_PAD_X_SM * 2.0, theme::TAB_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (hover, press) = hover_press(ui, &resp);
    let sel = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("sel"), selected, theme::MOTION_BASE);
    let draw = rect.shrink(press);

    let bg = if sel > 0.01 {
        blend(p.surface_high, p.primary_container, sel)
    } else if hover > 0.01 {
        Color32::from_rgba_unmultiplied(
            p.surface_high.r(),
            p.surface_high.g(),
            p.surface_high.b(),
            (0.65 * hover * 255.0) as u8,
        )
    } else {
        Color32::TRANSPARENT
    };
    if bg.a() > 0 {
        squircle(
            ui.painter(),
            draw,
            theme::SQUIRCLE_BUTTON,
            blend(bg, Color32::BLACK, 0.06 * press),
        );
    }
    let color = blend(p.text_dim, p.primary, sel);
    ui.painter().galley(
        draw.center() - galley.size() / 2.0,
        ui.painter().layout_no_wrap(label.to_string(), font, color),
        color,
    );
    resp
}

/// 放在主色底上的按钮（白描边 + 白字），用于主色卡片内部。
pub fn on_primary_button(ui: &mut egui::Ui, p: Palette, text: &str, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(theme::BTN_FONT),
        Color32::WHITE,
    );
    let size = Vec2::new(galley.size().x + theme::BTN_PAD_X * 2.0, theme::BTN_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());

    let (hover, press) = hover_press(ui, &resp);
    // 与普通按钮一致：不位移，避免贴边时被裁剪；
    // 按下时只向内收 1px、透明度加深，视觉上是"按进去"了一下
    let draw = rect.shrink(press);

    let alpha = if enabled {
        0.20 + 0.12 * hover + 0.10 * press
    } else {
        0.10
    };
    painter_fill(
        ui.painter(),
        draw,
        theme::SQUIRCLE_BUTTON,
        Color32::from_rgba_unmultiplied(255, 255, 255, (alpha.min(0.55) * 255.0) as u8),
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
    squircle(painter, rect, radius, fill);
}

/// 危险操作按钮。与主按钮 / 次要按钮同高（以前单独写 32，并排时矮一截）。
pub fn danger_button(ui: &mut egui::Ui, p: Palette, text: &str) -> Response {
    paint_button(ui, p, text, ButtonKind::Danger, true, theme::BTN_H)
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
    text_input_with_frame(ui, p, value, hint, width, 0.0).0
}

/// 同 [`text_input`]，额外返回输入框的**外框**，并可在右侧预留图标位置。
///
/// [`text_input`] 返回的 `Response.rect` 是内部 `TextEdit` 的矩形（左右各内缩
/// 12px、上下各内缩 7px）：直接拿它当外框往右缘叠图标，图标会整体往里偏
/// 一截，命中区也只有 22px 高。要叠图标就用本函数返回的外框。
pub fn text_input_with_frame(
    ui: &mut egui::Ui,
    p: Palette,
    value: &mut String,
    hint: &str,
    width: f32,
    right_reserve: f32,
) -> (Response, Rect) {
    let height = theme::BTN_H;
    let (rect, bg_resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    let fill = if bg_resp.hovered() {
        p.surface_highest
    } else {
        p.surface_high
    };
    let idx_bg = ui.painter().add(egui::Shape::Noop);
    ui.painter()
        .set(idx_bg, squircle_shape(rect, theme::SQUIRCLE_ITEM, fill));

    let inner = Rect::from_min_max(
        Pos2::new(rect.left() + 12.0, rect.top() + 7.0),
        Pos2::new(rect.right() - 12.0 - right_reserve, rect.bottom() - 7.0),
    );
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(value)
            .frame(egui::Frame::NONE)
            .hint_text(RichText::new(hint).color(p.text_faint))
            .desired_width(inner.width()),
    );
    // ui.put 会把父布局的光标退回到内边距处，导致后面的按钮和输入框
    // 实际间距变成 `item_spacing - 12`（默认 8 时会直接压进输入框）。
    // 这里把光标推进到输入框实际占位的末尾。
    ui.advance_cursor_after_rect(rect);
    (resp, rect)
}

/// iOS 风格固定搜索栏。
pub fn search_bar(ui: &mut egui::Ui, p: Palette, text: &mut String, hint: &str) -> Response {
    // 与按钮、输入框同高：搜索栏旁边经常并排一个按钮，38 会差 2px
    let height = theme::BTN_H;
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
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .frame(egui::Frame::NONE)
            .hint_text(RichText::new(hint).color(p.text_faint))
            .desired_width(inner.width()),
    );
    // 同 text_input：把光标推进到搜索框末尾，保证后续控件间距正确
    ui.advance_cursor_after_rect(rect);
    resp
}

/// 固定宽度的带图标搜索框（顶栏用）。
pub fn search_field(
    ui: &mut egui::Ui,
    p: Palette,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let height = theme::BTN_H;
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
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .frame(egui::Frame::NONE)
            .hint_text(RichText::new(hint).color(p.text_faint))
            .desired_width(inner.width()),
    );
    ui.advance_cursor_after_rect(rect);
    resp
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

    let (hover, press) = hover_press(ui, &resp);
    let draw = rect.shrink(press);
    let mut bg = if *value { p.primary_bg } else { p.surface_high };
    if hover > 0.01 {
        bg = blend(bg, p.primary, if *value { 0.10 } else { 0.05 } * hover);
    }
    bg = blend(bg, Color32::BLACK, 0.05 * press);
    squircle(ui.painter(), draw, draw.height() / 2.0, bg);

    let c = Pos2::new(draw.left() + pad.x + dot / 2.0, draw.center().y);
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

/// 方形复选框：与单选/开关的圆形指示区分开。
///
/// 同一页里既有多选一（圆点）又有独立布尔项时，[`toggle`] 的圆形外观
/// 会把两者混成一套，用户分不清"只能选一个"还是"可以多选"。
pub fn check_box(ui: &mut egui::Ui, p: Palette, value: &mut bool, label: &str) -> Response {
    let color = if *value { p.text } else { p.text_dim };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_string(), egui::FontId::proportional(13.0), color);
    let box_size = 14.0;
    let gap = 8.0;
    let pad = Vec2::new(2.0, 6.0);
    let size = Vec2::new(
        galley.size().x + box_size + gap + pad.x * 2.0,
        galley.size().y.max(box_size) + pad.y * 2.0,
    );
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    let (hover, press) = hover_press(ui, &resp);

    let bx = egui::Rect::from_center_size(
        Pos2::new(rect.left() + pad.x + box_size / 2.0, rect.center().y),
        Vec2::splat(box_size),
    )
    .shrink(press);

    if *value {
        squircle(ui.painter(), bx, theme::SQUIRCLE_SMALL, p.primary);
        // 白色对勾
        let s = box_size * 0.26;
        let c = bx.center();
        ui.painter().add(egui::Shape::line(
            vec![
                Pos2::new(c.x - s, c.y + 0.5),
                Pos2::new(c.x - s * 0.15, c.y + s * 0.9),
                Pos2::new(c.x + s, c.y - s * 0.8),
            ],
            Stroke::new(1.8, Color32::WHITE),
        ));
    } else {
        let edge = if hover > 0.01 {
            p.text_dim
        } else {
            p.text_faint
        };
        squircle_stroke(ui.painter(), bx, theme::SQUIRCLE_SMALL, 1.4, edge);
    }
    ui.painter().galley(
        Pos2::new(
            rect.left() + pad.x + box_size + gap,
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
    card_shadow(ui, rect, theme::SQUIRCLE_CARD, p);
    squircle(ui.painter(), rect, theme::SQUIRCLE_CARD, p.surface_high);
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.top() + 18.0),
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::proportional(11.5),
        p.text_faint,
    );
    // 右上角状态徽标：淡色光晕 + 实心点，比裸圆点更像"指示灯"
    let dot = Pos2::new(rect.right() - 20.0, rect.top() + 22.0);
    ui.painter()
        .circle_filled(dot, 9.0, accent.gamma_multiply(0.14));
    ui.painter()
        .circle_filled(dot, 3.2, accent.gamma_multiply(0.9));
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

    // 没有数据时不要留一块深灰底板（在白卡里像没画完），
    // 改成极淡的底 + 内描边 + 居中提示，看起来是"空的图表"而不是"缺一块"
    if values.len() < 2 || values.iter().all(|v| *v < 1.0) {
        squircle(ui.painter(), rect, 12.0, p.surface_low);
        outline(ui, rect, 12.0, theme::hairline(&p));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "暂无网络活动",
            egui::FontId::proportional(11.5),
            p.text_faint,
        );
        return;
    }

    squircle(ui.painter(), rect, 12.0, p.surface_low);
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
    // 统一的导航行高与内边距：44px 行高提供稳定的命中区域，
    // 左右内边距来自 8dp 节奏，图标/文字/角标使用同一基线。
    let height = 44.0;
    let inset = theme::SPACE_12;
    let icon_size = 18.0;
    let icon_gap = theme::SPACE_12;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("sel"), selected, theme::MOTION_BASE);
    let (hover, press) = hover_press(ui, &response);
    // 按压时高亮底向内收 1px，完全落在导航项自身矩形里
    let draw = rect.shrink(press);

    let bg = if t > 0.01 {
        blend(p.surface_high, p.primary_container, t)
    } else if hover > 0.01 {
        Color32::from_rgba_unmultiplied(
            p.surface_high.r(),
            p.surface_high.g(),
            p.surface_high.b(),
            (0.6 * hover * 255.0) as u8,
        )
    } else {
        Color32::TRANSPARENT
    };
    if bg.a() > 0 {
        squircle(
            ui.painter(),
            draw,
            height / 2.0,
            blend(bg, Color32::BLACK, 0.06 * press),
        );
    }

    let fg = blend(p.text_dim, p.primary, t);
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + inset + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    theme::draw_icon(ui.painter(), icon_rect, icon, fg);

    // 为右侧角标预留空间，文字过长时按可用宽度截断，避免压住进度百分比。
    let badge_room = if label == "任务" { 56.0 } else { 0.0 };
    let text_x = rect.left() + inset + icon_size + icon_gap;
    let text_w = (rect.right() - inset - text_x - badge_room).max(0.0);
    let text = truncated_galley(
        ui,
        label,
        egui::FontId::proportional(theme::FONT_BODY),
        if selected { p.primary } else { p.text },
        text_w,
    );
    ui.painter().galley(
        Pos2::new(text_x, rect.center().y - text.size().y / 2.0),
        text,
        if selected { p.primary } else { p.text },
    );

    response
}

/// 可滚动日志区。
pub fn log_view(ui: &mut egui::Ui, p: Palette, lines: &[String], max_height: f32, id_salt: &str) {
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .max_height(max_height)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if lines.is_empty() {
                ui.label(
                    RichText::new("（暂无输出）")
                        .size(theme::FONT_CAPTION)
                        .color(p.text_faint),
                );
            }
            for line in lines {
                ui.label(
                    RichText::new(line)
                        .monospace()
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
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
    let mut canvas = None;
    let shown = egui::Window::new(title)
        .open(&mut dialog_open)
        .title_bar(false)
        .frame(dialog_frame(p))
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            canvas = Some(DialogCanvas::begin(ui));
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
            ui.add_space(theme::GAP_SM);
            for line in body.lines() {
                ui.label(
                    RichText::new(line)
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
            }
            ui.add_space(12.0);

            match kind {
                DialogKind::Text => {}
                DialogKind::Input { value, hint, error } => {
                    text_input(ui, p, value, hint, 380.0);
                    if let Some(e) = error {
                        ui.label(
                            RichText::new(e.as_str())
                                .size(theme::FONT_CAPTION)
                                .color(p.danger),
                        );
                    }
                }
                DialogKind::Select { options, selected } => {
                    // 用项目自己的可选行，不用 egui 内置 radio：内置控件自带
                    // 一套圆点尺寸与字体，弹窗里看着像另一个应用
                    for (i, opt) in options.iter().enumerate() {
                        if combo_item(ui, p, *selected == i, opt.as_str()).clicked() {
                            *selected = i;
                        }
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
    if let (Some(canvas), Some(resp)) = (canvas, shown) {
        canvas.end(ctx, resp.response.rect, p);
    }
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
