//! 连续曲率与柔和阴影的纯绘制原语（融合自 ui-redesign 分支）。
//!
//! 与 `widgets.rs` 的现有 API 完全解耦：这里只依赖 egui 基础类型，
//! 不改动任何现有控件签名。egui 对自己拼的多边形三角化不稳定（历史上
//! 会画出补集楔形），因此超椭圆填充改用「中心 + 内圈实色 + 外圈透明」
//! 的显式 Mesh，并在最外圈做 0.75px 羽化抗锯齿。

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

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
/// **只画 rect 之外**：内圈就是 rect 本身，中心不填充。否则阴影会把自身内部
/// （以及被裁剪到可视区外的部分）也压暗一层基础 alpha —— 窗口场景下会在
/// 页面外边距露出一条平色带，卡片在滚动区边缘也会渗出硬边。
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
    let rings: Vec<Vec<Pos2>> = (0..=bands)
        .map(|k| {
            let t = k as f32 / bands as f32;
            let grow = spread * t;
            let r = rect.expand(grow).translate(Vec2::new(0.0, offset_y * t));
            if round {
                squircle_points(r, radius + grow)
            } else {
                vec![
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ]
            }
        })
        .collect();

    // 二次衰减：贴边最深，向外平滑收敛到 0（比线性更接近真实投影）
    let color_at = |t: f32| {
        let f = 1.0 - t;
        let a = (base * f * f).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
    };

    let n = rings[0].len();
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(n * (bands + 1));
    for (k, pts) in rings.iter().enumerate() {
        let c = color_at(k as f32 / bands as f32);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 60.0))
    }

    #[test]
    fn squircle_points_are_bounded_and_ordered() {
        let r = rect();
        let pts = squircle_points(r, 12.0);
        assert_eq!(pts.len(), 44, "四角各 11 点");
        for p in &pts {
            assert!(p.x >= r.left() - 0.01 && p.x <= r.right() + 0.01, "{p:?}");
            assert!(p.y >= r.top() - 0.01 && p.y <= r.bottom() + 0.01, "{p:?}");
        }
        // 半径被夹到短边一半以内
        let clamped = squircle_points(r, 999.0);
        assert_eq!(clamped.len(), 44);
        // 半径 0 → 退化为矩形四角
        assert_eq!(squircle_points(r, 0.0).len(), 4);
    }

    #[test]
    fn squircle_mesh_has_explicit_geometry() {
        let shape = squircle_shape(rect(), 12.0, Color32::WHITE);
        match shape {
            egui::Shape::Mesh(m) => {
                assert!(!m.vertices.is_empty(), "应生成显式顶点");
                assert!(!m.indices.is_empty(), "应生成显式三角索引");
                assert_eq!(m.indices.len() % 3, 0, "索引必须是三角形三元组");
            }
            other => panic!("应为 Mesh，实际 {other:?}"),
        }
    }

    #[test]
    fn gradient_and_stroke_shapes_are_generated() {
        let r = rect();
        squircle_gradient(
            &egui::Painter::new(
                egui::Context::default(),
                egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("t")),
                r,
            ),
            r,
            12.0,
            Color32::from_rgb(1, 2, 3),
            Color32::from_rgb(4, 5, 6),
        );
        squircle_stroke(
            &egui::Painter::new(
                egui::Context::default(),
                egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("t")),
                r,
            ),
            r,
            12.0,
            1.5,
            Color32::BLACK,
        );
        let sh = shadow_shape(r, 12.0, Color32::from_black_alpha(40), 10.0, 2.0, 5);
        match sh {
            egui::Shape::Mesh(m) => assert!(!m.indices.is_empty()),
            other => panic!("阴影应为 Mesh，实际 {other:?}"),
        }
    }
}
