use eframe::egui::*;
use std::sync::LazyLock;

const SHOULDER: f32 = 1.35;

// Sample one unit quadrant. Rotating it avoids powf noise at axis endpoints.
static ARCS: LazyLock<[Vec<Vec2>; 4]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        // Even step counts always sample the 45-degree diagonal.
        let steps = 2 * i + 10;
        let axis = |k: usize| {
            // Ease both axes to compensate for the fractional exponent at tangency.
            let t = k as f32 / steps as f32;
            (std::f32::consts::FRAC_PI_2 * t * t * (3. - 2. * t))
                .sin()
                .powf(2. / 2.8)
        };
        (0..=steps)
            .map(|k| vec2(axis(steps - k), axis(k)))
            .collect()
    })
});

pub(super) fn squircle_points(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let limit = rect.size().min_elem().max(0.) * 0.5;
    let spans = radii.map(|r| {
        if r <= 0.5 {
            0.
        } else {
            (r * SHOULDER).min(limit)
        }
    });
    if spans.iter().all(|r| *r <= 0.5) {
        return corners.to_vec();
    }
    let mut points = Vec::with_capacity(68);
    for (i, (corner, r)) in corners.into_iter().zip(spans).enumerate() {
        if r <= 0.5 {
            points.push(corner);
            continue;
        }
        for v in &ARCS[((r / 6.) as usize).min(3)] {
            let x = (1. - v.x) * r;
            let y = (1. - v.y) * r;
            let p = corner
                + match i {
                    0 => vec2(x, y),
                    1 => vec2(-y, x),
                    2 => vec2(-x, -y),
                    _ => vec2(y, -x),
                };
            points.push(p);
        }
    }
    // At large screen coordinates f32 rounding can flatten near-tangent samples.
    points.dedup();
    if points.first() == points.last() {
        points.pop();
    }
    let mut i = 0;
    while points.len() > 3 && i < points.len() {
        let n = points.len();
        let a = points[(i + n - 1) % n];
        let b = points[i];
        let c = points[(i + 1) % n];
        if (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) <= 0. {
            points.remove(i);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    points
}

pub(super) fn shape(rect: Rect, radii: [f32; 4], fill: Color32, stroke: Stroke) -> Shape {
    if !rect.is_positive() || (fill == Color32::TRANSPARENT && stroke.is_empty()) {
        return Shape::Noop;
    }
    if radii.iter().all(|r| *r <= 0.5) {
        return epaint::RectShape::new(rect, 0, fill, stroke, StrokeKind::Inside).into();
    }
    // A closed convex path lets epaint anti-alias fill and stroke together.
    let inset = if stroke.is_empty() {
        0.
    } else {
        (stroke.width * 0.5).min(rect.size().min_elem() * 0.49)
    };
    Shape::convex_polygon(
        squircle_points(rect.shrink(inset), radii.map(|r| r - inset)),
        fill,
        stroke,
    )
}
pub(super) fn paint_squircle_corners(
    p: &Painter,
    rect: Rect,
    radii: [f32; 4],
    fill: Color32,
    stroke: Stroke,
) {
    if p.clip_rect().intersects(rect) {
        p.add(shape(rect, radii, fill, stroke));
    }
}
pub(super) fn paint_squircle(p: &Painter, rect: Rect, radius: f32, fill: Color32, stroke: Stroke) {
    paint_squircle_corners(p, rect, [radius; 4], fill, stroke);
}
pub(super) fn paint_squircle_filled(p: &Painter, rect: Rect, radius: f32, fill: Color32) {
    paint_squircle(p, rect, radius, fill, Stroke::NONE);
}
pub(super) fn paint_squircle_stroke(p: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    paint_squircle(p, rect, radius, Color32::TRANSPARENT, stroke);
}
pub(super) fn paint_squircle_elevated(
    p: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    stroke: Stroke,
) {
    paint_squircle(p, rect, radius, fill, stroke);
    sheen(p, rect, radius);
}
pub(super) fn sheen_shape(rect: Rect, radius: f32) -> Shape {
    let pad = (radius * SHOULDER)
        .min(rect.size().min_elem() * 0.5)
        .max(2.);
    if rect.width() > 2. * pad && rect.height() > 3. {
        Shape::line_segment(
            [
                pos2(rect.left() + pad, rect.top() + 1.5),
                pos2(rect.right() - pad, rect.top() + 1.5),
            ],
            Stroke::new(1_f32, Color32::from_white_alpha(14)),
        )
    } else {
        Shape::Noop
    }
}
pub(super) fn sheen(p: &Painter, rect: Rect, radius: f32) {
    if p.ctx().style().visuals.dark_mode {
        p.add(sheen_shape(rect, radius));
    }
}

pub(super) fn pill_shape(rect: Rect, fill: Color32, stroke: Stroke) -> Shape {
    if !rect.is_positive() {
        return Shape::Noop;
    }
    let radius = if super::tokens().radius == 0 {
        0
    } else {
        (rect.size().min_elem() * 0.5).round().min(255.) as u8
    };
    epaint::RectShape::new(
        rect,
        CornerRadius::same(radius),
        fill,
        stroke,
        StrokeKind::Inside,
    )
    .into()
}

pub(super) fn paint_pill(p: &Painter, rect: Rect, fill: Color32, stroke: Stroke) {
    if p.clip_rect().intersects(rect) {
        p.add(pill_shape(rect, fill, stroke));
    }
}

pub(super) fn pill_panel<R>(
    ui: &mut Ui,
    fill: Color32,
    stroke: Stroke,
    margin: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let background = ui.painter().add(Shape::Noop);
    let result = Frame::NONE.inner_margin(margin).show(ui, add_contents);
    ui.painter()
        .set(background, pill_shape(result.response.rect, fill, stroke));
    result
}

pub(super) fn squircle_panel<R>(
    ui: &mut Ui,
    fill: Color32,
    stroke: Stroke,
    radius: f32,
    margin: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let background = ui.painter().add(Shape::Noop);
    let result = Frame::NONE.inner_margin(margin).show(ui, add_contents);
    let rect = result.response.rect;
    ui.painter()
        .set(background, shape(rect, [radius; 4], fill, Stroke::NONE));
    if !stroke.is_empty() {
        paint_squircle_stroke(ui.painter(), rect, radius, stroke);
    }
    result
}

fn shadow(p: &Painter, rect: Rect, radius: f32) -> Shape {
    let dark = p.ctx().style().visuals.dark_mode;
    Shape::Vec(
        [(7., 5., 16, 5), (4., 3., 24, 9), (1.5, 1.5, 36, 14)]
            .into_iter()
            .map(|(spread, dy, high, low)| {
                let r = if radius > 0. { radius + spread } else { 0. };
                shape(
                    rect.expand(spread).translate(vec2(0., dy)),
                    [r; 4],
                    Color32::from_black_alpha(if dark { high } else { low }),
                    Stroke::NONE,
                )
            })
            .collect(),
    )
}

#[expect(
    dead_code,
    reason = "Deferred squircle shadow helper for overlays with known bounds"
)]
pub(super) fn paint_squircle_shadow(p: &Painter, rect: Rect, radius: f32) {
    p.add(shadow(p, rect, radius));
}

pub(super) fn squircle_floating_panel<R>(
    ui: &mut Ui,
    fill: Color32,
    stroke: Stroke,
    radius: f32,
    margin: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let behind = ui.painter().add(Shape::Noop);
    let result = squircle_panel(ui, fill, stroke, radius, margin, add_contents);
    let rect = result.response.rect;
    ui.painter().set(behind, shadow(ui.painter(), rect, radius));
    sheen(ui.painter(), rect, radius);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tangent_entry_is_smooth() {
        for arc in ARCS.iter() {
            assert!(arc[1].y < 0.26);
            assert_eq!(arc[0], Vec2::X);
            assert_eq!(arc.last(), Some(&Vec2::Y));
        }
    }
    #[test]
    fn thin_mixed_corners_are_strictly_convex() {
        for origin in [Pos2::ZERO, pos2(2048., 2048.)] {
            let rect = Rect::from_min_size(origin, vec2(20., 2.));
            let points = squircle_points(rect, [12., 0., 12., 0.]);
            assert!(points.contains(&rect.right_top()) && points.contains(&rect.left_bottom()));
            for i in 0..points.len() {
                let a = points[i];
                let b = points[(i + 1) % points.len()];
                let c = points[(i + 2) % points.len()];
                assert!(rect.contains(a));
                assert!((b.x - a.x) * (c.y - b.y) > (b.y - a.y) * (c.x - b.x));
            }
        }
    }
    #[test]
    fn diagonal_corner_pull_in_is_at_least_three_pixels() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(120., 60.));
        let points = squircle_points(rect, [12.; 4]);
        let diagonal = points.iter().find(|p| (p.x - p.y).abs() < 0.001).unwrap();
        assert!((diagonal.x - rect.left()) >= 3.);
    }
    #[test]
    fn sharp_corners() {
        let rect = Rect::from_min_size(pos2(10., 20.), vec2(100., 30.));
        for r in [0., 0.5] {
            assert_eq!(
                squircle_points(rect, [r; 4]),
                [
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom()
                ]
            );
        }
    }
    #[test]
    fn clamps_small_rects_without_duplicate_vertices() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(4., 6.));
        let points = squircle_points(rect, [90.; 4]);
        assert_eq!(points, squircle_points(rect, [2.; 4]));
        assert!(points.windows(2).all(|v| v[0] != v[1]));
    }
    #[test]
    fn independent_corners_stay_in_bounds() {
        let rect = Rect::from_min_size(pos2(-8., -2.), vec2(45., 19.));
        let points = squircle_points(rect, [0., 4., 20., 7.]);
        assert_eq!(points[0], rect.left_top());
        assert!(points.iter().all(|p| rect.contains(*p)));
    }
    #[test]
    fn symmetric_about_both_axes() {
        let points = squircle_points(Rect::from_center_size(Pos2::ZERO, vec2(60., 40.)), [10.; 4]);
        for p in &points {
            assert!(points.contains(&pos2(-p.x, p.y)));
            assert!(points.contains(&pos2(p.x, -p.y)));
        }
    }
}
