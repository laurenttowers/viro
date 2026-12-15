//! Window chrome for the undecorated main window: caption buttons that sit
//! inside the tab strip, drag zones on empty chrome, and resize edges.
use super::*;
use eframe::emath::GuiRounding as _;

const BUTTON: Vec2 = vec2(40., 30.);
/// Width of the band along each window edge that starts a resize.
const EDGE: f32 = 5.;
/// Reach of a corner resize along the two edges that meet there.
const CORNER: f32 = 14.;
/// The Windows close-button red, kept regardless of theme so it reads as "close".
const CLOSE_RED: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);

#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Maximize,
    Close,
}

/// `(maximized, fullscreen)` for the current viewport.
fn window_state(ctx: &Context) -> (bool, bool) {
    ctx.input(|i| {
        let v = i.viewport();
        (v.maximized.unwrap_or(false), v.fullscreen.unwrap_or(false))
    })
}

/// The screen rect the caption buttons cover, or `None` when this viewport shows none.
pub(super) fn caption_rect(ctx: &Context) -> Option<Rect> {
    if ctx.viewport_id() != ViewportId::ROOT || window_state(ctx).1 {
        return None;
    }
    let r = ctx.content_rect();
    let size = vec2(BUTTON.x * 3., BUTTON.y);
    // Panes meet the window's top and right edges; this matches the tab strip's 8 × 5 inset.
    Some(Rect::from_min_size(
        pos2(r.right() - 8. - size.x, r.top() + 5.),
        size,
    ))
}

/// Which sides of `rect` lie on the window edge, as `[left, top, right, bottom]`.
fn flush_sides(ctx: &Context, rect: Rect) -> [bool; 4] {
    let w = ctx.content_rect();
    [
        rect.left() <= w.left() + 0.5,
        rect.top() <= w.top() + 0.5,
        rect.right() >= w.right() - 0.5,
        rect.bottom() >= w.bottom() - 0.5,
    ]
}

/// The gap around a pane filling `area`: none on sides that meet the window edge, so
/// no strip of window background outlines the app, and [`GAP`] between panes.
pub(super) fn pane_margin(ctx: &Context, area: Rect) -> Margin {
    let [left, top, right, bottom] = flush_sides(ctx, area).map(|f| if f { 0 } else { GAP });
    Margin {
        left,
        right,
        top,
        bottom,
    }
}

/// Corner radius of the window's squircle; none when it fills the screen.
fn window_radius(ctx: &Context) -> f32 {
    let (maximized, fullscreen) = window_state(ctx);
    if ctx.viewport_id() != ViewportId::ROOT || maximized || fullscreen {
        0.
    } else {
        radius_lg()
    }
}

/// `[nw, ne, se, sw]` fill radii for a pane at `rect`: the window's squircle at window
/// corners, square along the window's edges, and `radius` between panes.
pub(super) fn pane_radii(ctx: &Context, rect: Rect, radius: f32) -> [f32; 4] {
    let [l, t, r, b] = flush_sides(ctx, rect);
    let window = window_radius(ctx);
    [(l, t), (t, r), (r, b), (b, l)].map(|sides| match sides {
        (true, true) => window,
        (false, false) => radius,
        _ => 0.,
    })
}

/// A pane's fill, shaped to the window where it meets the window's edges.
pub(super) fn pane_fill(ctx: &Context, rect: Rect, radius: f32, fill: Color32) -> Shape {
    squircle::shape(rect, pane_radii(ctx, rect, radius), fill, Stroke::NONE)
}

/// A pane's hairline. It reaches past the window's edges so only the sides facing
/// other panes show: the window's own outline runs along the edges.
pub(super) fn pane_stroke(ctx: &Context, rect: Rect, radius: f32, stroke: Stroke) -> Shape {
    let [l, t, r, b] = flush_sides(ctx, rect);
    let out = |flush: bool| if flush { 1. } else { 0. };
    let rect = Rect::from_min_max(
        rect.min - vec2(out(l), out(t)),
        rect.max + vec2(out(r), out(b)),
    );
    let radii = [(l, t), (t, r), (r, b), (b, l)].map(|(a, b)| if a || b { 0. } else { radius });
    squircle::shape(rect, radii, Color32::TRANSPARENT, stroke)
}

/// Paints the window's ground as a squircle. Windows only rounds corners as circles,
/// so the window is transparent and its corners are drawn here.
pub(super) fn ground(ctx: &Context) {
    ctx.layer_painter(LayerId::background())
        .add(squircle::shape(
            ctx.content_rect(),
            [window_radius(ctx); 4],
            tokens().window,
            Stroke::NONE,
        ));
}

/// Draws the window's outline over everything, along the ground's squircle.
pub(super) fn outline(ctx: &Context) {
    if ctx.viewport_id() != ViewportId::ROOT || window_state(ctx) != (false, false) {
        return;
    }
    ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("window-outline")))
        .add(squircle::shape(
            ctx.content_rect(),
            [window_radius(ctx); 4],
            Color32::TRANSPARENT,
            Stroke::new(1_f32, tokens().strong),
        ));
}

/// Shows the central pane, flush with the window edges it meets.
pub(super) fn main_pane(ctx: &Context, add: impl FnOnce(&mut Ui)) {
    let area = ctx.available_rect();
    let margin = pane_margin(ctx, area);
    let pane = area - margin;
    let [left, top, right, bottom] = flush_sides(ctx, pane).map(|f| i8::from(!f));
    CentralPanel::default()
        .frame(
            eframe::egui::Frame::NONE
                .outer_margin(margin)
                .inner_margin(Margin {
                    left,
                    right,
                    top,
                    bottom,
                }),
        )
        .show(ctx, |ui| {
            ui.painter()
                .add(pane_fill(ctx, pane, radius_lg(), tokens().bg));
            add(ui);
            ui.painter().add(pane_stroke(
                ctx,
                pane,
                radius_lg(),
                Stroke::new(1_f32, tokens().border),
            ));
        });
}

fn overlaps_caption(ctx: &Context, row: Rect) -> Option<Rect> {
    caption_rect(ctx)
        .filter(|c| row.right() > c.left() && row.left() < c.right() && row.top() < c.bottom())
}

/// Width a row ending at the window's right edge must leave free for the caption buttons.
pub(super) fn reserve(ui: &Ui) -> f32 {
    let row = ui.available_rect_before_wrap();
    overlaps_caption(ui.ctx(), row).map_or(0., |c| row.right() - c.left() + 6.)
}

/// Empty chrome is a pointer target, not a keyboard command.
pub(super) fn drag_sense() -> Sense {
    Sense::click_and_drag() - Sense::focusable_noninteractive()
}

/// Adds a window drag strip above content whose top-right corner sits under the caption buttons.
pub(super) fn clear_caption(ui: &mut Ui) {
    let row = ui.available_rect_before_wrap();
    let Some(c) = overlaps_caption(ui.ctx(), row) else {
        return;
    };
    let (_, r) =
        ui.allocate_exact_size(vec2(row.width(), c.bottom() - row.top() + 4.), drag_sense());
    drag_window(ui.ctx(), &r);
}

/// Moves the window when empty chrome is dragged, and maximizes it on double-click.
pub(super) fn drag_window(ctx: &Context, r: &Response) {
    if ctx.viewport_id() != ViewportId::ROOT {
        return;
    }
    if r.double_clicked() {
        let (maximized, _) = window_state(ctx);
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if r.drag_started_by(PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Makes `rect` a window drag zone. Widgets added after it still take the pointer first.
pub(super) fn drag_zone(ui: &mut Ui, rect: Rect, salt: &str) {
    let r = ui.interact(rect, ui.id().with(("window-drag", salt)), drag_sense());
    drag_window(ui.ctx(), &r);
}

/// Draws minimize, maximize/restore and close at the top-right of the main window.
pub(super) fn caption(ctx: &Context) {
    let Some(rect) = caption_rect(ctx) else {
        return;
    };
    let (maximized, _) = window_state(ctx);
    Area::new(Id::new("window-caption"))
        .order(Order::Middle)
        .fixed_pos(rect.min)
        .sense(Sense::click() - Sense::focusable_noninteractive())
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.horizontal(|ui| {
                for kind in [Caption::Minimize, Caption::Maximize, Caption::Close] {
                    if button(ui, kind, maximized).clicked() {
                        ctx.send_viewport_cmd(match kind {
                            Caption::Minimize => ViewportCommand::Minimized(true),
                            Caption::Maximize => ViewportCommand::Maximized(!maximized),
                            // Goes through `close_requested`, so the workspace is saved first.
                            Caption::Close => ViewportCommand::Close,
                        });
                    }
                }
            });
        });
}

fn button(ui: &mut Ui, kind: Caption, maximized: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(BUTTON, Sense::click());
    let tip = match kind {
        Caption::Minimize => "Minimize",
        Caption::Maximize if maximized => "Restore down",
        Caption::Maximize => "Maximize",
        Caption::Close => "Close",
    };
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), tip));
    let t = tokens();
    let close = matches!(kind, Caption::Close);
    let hot = r.enabled() && r.hovered();
    let down = hot && r.is_pointer_button_down_on();
    let idle = if ui.input(|i| i.focused) {
        t.secondary
    } else {
        t.muted
    };
    let p = ui.painter();
    let glyph = if close && hot {
        let fill = if down {
            CLOSE_RED.lerp_to_gamma(Color32::BLACK, 0.14)
        } else {
            CLOSE_RED
        };
        paint_squircle_filled(p, rect, radius_sm(), fill);
        Color32::WHITE
    } else if close {
        idle
    } else {
        let amount = ink(
            ui,
            r.id.with("caption-hover"),
            hot,
            if t.motion_hover_glow { HOVER_TIME } else { 0. },
        );
        if down {
            paint_squircle_filled(p, rect, radius_sm(), t.pressed);
            t.text
        } else {
            if amount > 0. {
                paint_squircle_filled(p, rect, radius_sm(), t.hover.gamma_multiply(amount));
            }
            idle.lerp_to_gamma(t.text, amount)
        }
    };
    if r.has_focus() {
        let ring = if close && hot {
            Color32::WHITE
        } else {
            t.accent
        };
        paint_squircle_stroke(
            p,
            rect.shrink(2.),
            (radius_sm() - 2.).max(0.),
            Stroke::new(2.0_f32, ring),
        );
    }
    let s = Stroke::new(1.2_f32, glyph);
    let c = rect.center().round_to_pixel_center(p.pixels_per_point());
    match kind {
        Caption::Minimize => {
            p.line_segment([c - vec2(5., 0.), c + vec2(5., 0.)], s);
        }
        Caption::Maximize if maximized => {
            // Front window, plus the visible top-right outline of the one behind it.
            p.rect_stroke(
                Rect::from_center_size(c + vec2(-1.5, 1.5), Vec2::splat(8.)),
                1,
                s,
                StrokeKind::Middle,
            );
            p.add(Shape::line(
                vec![
                    c + vec2(-2.5, -2.5),
                    c + vec2(-2.5, -5.5),
                    c + vec2(5.5, -5.5),
                    c + vec2(5.5, 2.5),
                    c + vec2(2.5, 2.5),
                ],
                s,
            ));
        }
        Caption::Maximize => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(10.)),
                1,
                s,
                StrokeKind::Middle,
            );
        }
        Caption::Close => {
            p.line_segment([c - Vec2::splat(5.), c + Vec2::splat(5.)], s);
            p.line_segment([c + vec2(-5., 5.), c + vec2(5., -5.)], s);
        }
    }
    r.on_hover_text(tip)
}

/// Lets the edges of the undecorated window resize it.
pub(super) fn resize_edges(ctx: &Context) {
    let (maximized, fullscreen) = window_state(ctx);
    if ctx.viewport_id() != ViewportId::ROOT
        || maximized
        || fullscreen
        || ctx.dragged_id().is_some()
    {
        return;
    }
    let Some(dir) = ctx
        .input(|i| i.pointer.hover_pos())
        .and_then(|p| edge(ctx.content_rect(), p))
    else {
        return;
    };
    ctx.set_cursor_icon(cursor(dir));
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

fn cursor(dir: ResizeDirection) -> CursorIcon {
    match dir {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

/// The resize direction for a pointer at `p` inside window rect `r`, if it is on an edge.
fn edge(r: Rect, p: Pos2) -> Option<ResizeDirection> {
    if !r.contains(p) {
        return None;
    }
    let (left, right) = (p.x - r.left(), r.right() - p.x);
    let (top, bottom) = (p.y - r.top(), r.bottom() - p.y);
    let (mut west, mut east) = (left <= EDGE, right <= EDGE);
    let (mut north, mut south) = (top <= EDGE, bottom <= EDGE);
    // Near a corner, either edge band grabs both directions.
    if west || east {
        north |= top <= CORNER;
        south |= bottom <= CORNER;
    }
    if north || south {
        west |= left <= CORNER;
        east |= right <= CORNER;
    }
    Some(match (north, south, west, east) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (true, _, _, true) => ResizeDirection::NorthEast,
        (_, true, true, _) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, _, _, _) => ResizeDirection::North,
        (_, true, _, _) => ResizeDirection::South,
        (_, _, true, _) => ResizeDirection::West,
        (_, _, _, true) => ResizeDirection::East,
        _ => return None,
    })
}

/// Stops Windows 11 from rounding the window's corners as circles and drawing its
/// border: the transparent window draws its own squircle corners and outline.
#[cfg(windows)]
pub fn square_system_frame(cc: &eframe::CreationContext<'_>) {
    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    };
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as _;
    let preference = DWMWCP_DONOTROUND;
    let border = DWMWA_COLOR_NONE;
    // SAFETY: `hwnd` names the live top-level window eframe just created, and each
    // pointer and size describe one value of the attribute's type on this frame.
    // Windows 10 has neither attribute and rejects both, which leaves it as it is.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const preference).cast(),
            size_of_val(&preference) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&raw const border).cast(),
            size_of_val(&border) as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::from_min_max(pos2(0., 0.), pos2(800., 600.));

    #[test]
    fn title_drag_surfaces_keep_pointer_gestures_without_a_tab_stop() {
        let sense = drag_sense();
        assert!(sense.senses_click() && sense.senses_drag());
        assert!(!sense.is_focusable());
    }

    #[test]
    fn edges_and_corners_map_to_resize_directions() {
        for (p, expected) in [
            (pos2(400., 2.), Some(ResizeDirection::North)),
            (pos2(400., 598.), Some(ResizeDirection::South)),
            (pos2(1., 300.), Some(ResizeDirection::West)),
            (pos2(799., 300.), Some(ResizeDirection::East)),
            (pos2(2., 2.), Some(ResizeDirection::NorthWest)),
            (pos2(10., 2.), Some(ResizeDirection::NorthWest)),
            (pos2(798., 590.), Some(ResizeDirection::SouthEast)),
            (pos2(2., 595.), Some(ResizeDirection::SouthWest)),
            (pos2(790., 3.), Some(ResizeDirection::NorthEast)),
        ] {
            assert_eq!(edge(WINDOW, p), expected, "{p:?}");
        }
    }

    #[test]
    fn interior_and_outside_points_do_not_resize() {
        for p in [
            pos2(400., 300.),
            pos2(6., 300.),
            pos2(-1., 300.),
            pos2(400., 601.),
        ] {
            assert_eq!(edge(WINDOW, p), None, "{p:?}");
        }
    }

    #[test]
    fn caption_sits_inside_the_top_right_tab_strip() {
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1360., 870.));
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let c = caption_rect(ctx).unwrap();
                assert!(screen.contains_rect(c));
                assert!(c.right() < screen.right() && c.top() > screen.top());
                assert!((c.width() - 120.).abs() < 0.01);
            },
        );
    }
}
