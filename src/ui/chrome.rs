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
    let gap = f32::from(GAP);
    let size = vec2(BUTTON.x * 3., BUTTON.y);
    // Matches the tab strip's inner rect: the pane margin plus its 8 × 5 inset.
    Some(Rect::from_min_size(
        pos2(r.right() - gap - 8. - size.x, r.top() + gap + 5.),
        size,
    ))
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

/// Adds a window drag strip above content whose top-right corner sits under the caption buttons.
pub(super) fn clear_caption(ui: &mut Ui) {
    let row = ui.available_rect_before_wrap();
    let Some(c) = overlaps_caption(ui.ctx(), row) else {
        return;
    };
    let (_, r) = ui.allocate_exact_size(
        vec2(row.width(), c.bottom() - row.top() + 4.),
        Sense::click_and_drag(),
    );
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
    let r = ui.interact(
        rect,
        ui.id().with(("window-drag", salt)),
        Sense::click_and_drag(),
    );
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
    let close = matches!(kind, Caption::Close);
    let hot = r.hovered() || r.has_focus();
    let fill = match (close, hot, r.is_pointer_button_down_on()) {
        (true, true, _) => Some(CLOSE_RED),
        (false, true, true) => Some(tokens().pressed),
        (false, true, false) => Some(tokens().hover),
        (_, false, _) => None,
    };
    let p = ui.painter();
    if let Some(fill) = fill {
        p.rect_filled(rect, tokens().radius.min(8), fill);
    }
    let ink = match (close, hot) {
        (true, true) => Color32::WHITE,
        (false, true) => tokens().text,
        (_, false) => tokens().secondary,
    };
    let s = Stroke::new(1.2_f32, ink);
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

/// Asks Windows 11 to round the undecorated window's corners like a framed one.
#[cfg(windows)]
pub fn round_corners(cc: &eframe::CreationContext<'_>) {
    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let preference = DWMWCP_ROUND;
    // SAFETY: `hwnd` names the live top-level window eframe just created, and the
    // pointer and size describe one `DWM_WINDOW_CORNER_PREFERENCE` on this frame.
    let status = unsafe {
        DwmSetWindowAttribute(
            handle.hwnd.get() as _,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const preference).cast(),
            size_of_val(&preference) as u32,
        )
    };
    // Windows 10 has no rounded corners and rejects the attribute; square corners are fine.
    let _ = status;
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::from_min_max(pos2(0., 0.), pos2(800., 600.));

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
