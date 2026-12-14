use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
struct Card {
    path: String,
    xy: [f32; 2],
    size: [f32; 2],
    group: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Board {
    cards: Vec<Card>,
    edges: Vec<(usize, usize)>,
    pan: [f32; 2],
    zoom: f32,
    #[serde(skip)]
    fit_pending: bool,
    #[serde(skip)]
    selected: Option<usize>,
    #[serde(skip)]
    connect: Option<usize>,
    #[serde(skip)]
    query: String,
    #[serde(skip)]
    name: String,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            cards: vec![],
            edges: vec![],
            pan: [0.; 2],
            zoom: 1.,
            fit_pending: false,
            selected: None,
            connect: None,
            query: String::new(),
            name: String::new(),
        }
    }
}
impl Board {
    pub fn add(&mut self, path: String) {
        self.zoom = self.zoom.clamp(0.02, 3.);
        let size = vec2(256., 148.);
        let origin = (Vec2::splat(24.) - Vec2::from(self.pan)) / self.zoom;
        let mut position = origin.to_pos2();
        // Find a nearby unused slot, keeping existing and imported cards in place.
        let mut bottom = position.y;
        for slot in 0..6 {
            let target =
                origin.to_pos2() + vec2((slot % 2) as f32 * 280., (slot / 2) as f32 * 172.);
            let area = Rect::from_min_size(target, size).expand(8.);
            let mut blocked = false;
            for other in &self.cards {
                if !other.group {
                    let placed = Rect::from_min_size(other.xy.into(), other.size.into());
                    blocked |= area.intersects(placed);
                    bottom = bottom.max(placed.bottom() + 24.);
                }
            }
            if !blocked {
                position = target;
                break;
            }
            position.y = bottom;
        }
        self.fit_pending = true;
        self.selected = Some(self.cards.len());
        self.cards.push(Card {
            path,
            xy: position.into(),
            size: size.into(),
            group: false,
        })
    }
    fn remove(&mut self, i: usize) {
        self.cards.remove(i);
        self.edges.retain(|&(a, b)| a != i && b != i);
        for (a, b) in &mut self.edges {
            *a -= usize::from(*a > i);
            *b -= usize::from(*b > i);
        }
        self.connect = None;
        self.selected = None;
    }
    fn import(&mut self, bytes: &[u8], g: &Graph) -> Result<(), String> {
        let json: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut ids = std::collections::HashMap::new();
        for node in json["nodes"].as_array().ok_or("No valid nodes in file")? {
            let Some(id) = node["id"].as_str() else {
                continue;
            };
            let group = node["type"] == "group";
            let path = if group {
                node["label"].as_str().unwrap_or("Group")
            } else if let Some(p) = node["file"].as_str().filter(|p| note_id(g, p).is_some()) {
                p
            } else {
                continue;
            };
            let num = |key: &str| node[key].as_f64().unwrap_or(0.).clamp(-1e6, 1e6) as f32;
            ids.insert(id, self.cards.len());
            self.cards.push(Card {
                path: path.to_owned(),
                xy: [num("x"), num("y")],
                size: [
                    num("width").clamp(140., 1200.),
                    num("height").clamp(80., 1000.),
                ],
                group,
            });
        }
        for edge in json["edges"].as_array().into_iter().flatten() {
            if let (Some(&a), Some(&b)) = (
                ids.get(edge["fromNode"].as_str().unwrap_or("")),
                ids.get(edge["toNode"].as_str().unwrap_or("")),
            ) {
                self.edges.push((a, b))
            }
        }
        if ids.is_empty() {
            return Err("No matching note cards or groups".into());
        }
        Ok(())
    }
    fn fit(&mut self, size: Vec2) {
        let mut bounds = Rect::NOTHING;
        for c in &self.cards {
            bounds = bounds.union(Rect::from_min_size(c.xy.into(), c.size.into()));
        }
        if bounds.is_finite() && bounds.is_positive() {
            self.zoom = ((size - Vec2::splat(48.)) / bounds.size())
                .min_elem()
                .clamp(0.02, 1.5);
            self.pan = (size * 0.5 - bounds.center().to_vec2() * self.zoom).into();
        } else {
            self.pan = [0.; 2];
            self.zoom = 1.;
        }
    }
    fn zoom_at(&mut self, point: Vec2, ratio: f32) {
        let pan = Vec2::from(self.pan);
        let old = self.zoom;
        self.zoom = (old * ratio).clamp(0.02, 3.);
        self.pan = (point - (point - pan) * (self.zoom / old)).into();
    }
}

// Graph::build stores the sorted note paths before attachments and unresolved nodes.
fn note_id(g: &Graph, path: &str) -> Option<usize> {
    g.nodes[..g.notes]
        .binary_search_by(|n| n.path.as_str().cmp(path))
        .ok()
}
fn grid(p: &Painter, rect: Rect, pan: Vec2, zoom: f32) {
    let mut step = 24. * zoom;
    while step < 18. {
        step *= 2.;
    }
    while step > 36. {
        step *= 0.5;
    }
    let mut x = rect.left() + pan.x.rem_euclid(step);
    while x < rect.right() {
        let mut y = rect.top() + pan.y.rem_euclid(step);
        while y < rect.bottom() {
            p.circle_filled(pos2(x, y), 0.9, tokens().border);
            y += step;
        }
        x += step;
    }
}
fn connection(p: &Painter, a: Rect, b: Rect, active: bool) {
    let d = b.center() - a.center();
    if d.length() < 1. {
        return;
    }
    let horizontal = d.x.abs() > d.y.abs();
    let axis = if horizontal {
        vec2(d.x.signum(), 0.)
    } else {
        vec2(0., d.y.signum())
    };
    let start = a.center() + a.size() * axis * 0.5;
    let end = b.center() - b.size() * axis * 0.5;
    let vector = axis * ((end - start).dot(axis).abs() * 0.5).clamp(24., 240.);
    let color = if active {
        tokens().lavender
    } else {
        tokens().muted
    };
    let stroke = Stroke::new(1.4_f32, color);
    p.add(epaint::CubicBezierShape::from_points_stroke(
        [start, start + vector, end - vector, end],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    let base = end - axis * 7.;
    p.add(Shape::line(
        vec![base + axis.rot90() * 4., end, base - axis.rot90() * 4.],
        stroke,
    ));
}
fn draw_card(
    p: &Painter,
    area: Rect,
    c: &Card,
    n: Option<&crate::graph::Node>,
    z: f32,
    selected: bool,
    hovered: bool,
) {
    let fill = if c.group {
        tokens().accent.gamma_multiply(0.055)
    } else if hovered {
        tokens().hover
    } else {
        tokens().elevated
    };
    let stroke = if selected {
        tokens().accent
    } else if hovered {
        tokens().muted
    } else if c.group {
        tokens().accent.gamma_multiply(0.35)
    } else {
        tokens().border
    };
    p.rect(
        area,
        8.,
        fill,
        Stroke::new(if selected { 1.5_f32 } else { 1_f32 }, stroke),
        StrokeKind::Inside,
    );
    let color = n.map_or(
        if c.group {
            tokens().lavender
        } else {
            tokens().warning
        },
        |n| n.color(),
    );
    if z < 0.38 {
        p.rect_filled(
            Rect::from_min_size(
                area.min + vec2(3., 3.),
                vec2((area.width() - 6.).max(0.), 2.),
            ),
            2.,
            color,
        );
        return;
    }
    let cp = p.with_clip_rect(p.clip_rect().intersect(area.shrink(8. * z)));
    let start = area.min + vec2(14., 12.) * z;
    cp.circle_filled(start + vec2(4., 10.) * z, 3.5 * z, color);
    let title = n.map_or(c.path.as_str(), |n| &n.title);
    let mut job = text::LayoutJob::simple_singleline(
        title.into(),
        semibold((15. * z * 2.).round() / 2.),
        if c.group {
            tokens().lavender
        } else {
            tokens().text
        },
    );
    job.wrap.max_width = (area.width() - 44. * z).max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let title = cp.layout_job(job);
    cp.galley(start + vec2(16. * z, 0.), title, tokens().text);
    if c.group {
        return;
    }
    if let Some(n) = n {
        let mut meta = text::LayoutJob::simple_singleline(
            n.path.clone(),
            FontId::proportional((12. * z * 2.).round() / 2.),
            tokens().muted,
        );
        meta.wrap.max_width = (area.width() - 28. * z).max(1.);
        meta.wrap.max_rows = 1;
        meta.wrap.break_anywhere = true;
        cp.galley(
            start + vec2(0., 26. * z),
            cp.layout_job(meta),
            tokens().muted,
        );
        let mut body = text::LayoutJob::simple(
            n.info
                .preview
                .chars()
                .take(460)
                .collect::<String>()
                .replace('\n', " "),
            FontId::proportional((13. * z * 2.).round() / 2.),
            tokens().secondary,
            (area.width() - 28. * z).max(1.),
        );
        body.wrap.max_rows = ((area.height() / z - 76.) / 18.).floor().max(1.) as usize;
        cp.galley(
            start + vec2(0., 50. * z),
            cp.layout_job(body),
            tokens().secondary,
        );
    } else {
        cp.text(
            start + vec2(0., 26. * z),
            Align2::LEFT_TOP,
            "Note unavailable",
            FontId::proportional((13. * z * 2.).round() / 2.),
            tokens().warning,
        );
    }
}
impl App {
    pub(super) fn board(&mut self, ui: &mut Ui) {
        let g = self.g.clone();
        let b = &mut self.ws.board;
        b.zoom = b.zoom.clamp(0.02, 3.);
        let viewport = ui.available_rect_before_wrap();
        let p = ui.painter_at(viewport);
        grid(&p, viewport, b.pan.into(), b.zoom);
        let mut zoom = 1.;
        let mut fit = false;
        let mut import = false;
        ui.add_space(12.);
        ui.horizontal(|ui| {
            ui.add_space(10.);
            let narrow = ui.available_width() < 340.;
            egui_frame(tokens().elevated, 4)
                .corner_radius(10.)
                .stroke(Stroke::new(1_f32, tokens().border))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    let add = ui
                        .button("Add")
                        .on_hover_text("Add note, group or .canvas file");
                    Popup::menu(&add)
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(290.);
                            ui.label(
                                RichText::new("Add a note")
                                    .font(semibold(14.))
                                    .color(tokens().text),
                            );
                            let field = filter_field(ui, &mut b.query, "Search notes…");
                            if add.clicked() {
                                field.request_focus();
                            }
                            let q = b.query.to_lowercase();
                            ScrollArea::vertical().max_height(210.).show(ui, |ui| {
                                let mut found = false;
                                for n in g.nodes[..g.notes]
                                    .iter()
                                    .filter(|n| n.search.contains(&q))
                                    .take(40)
                                {
                                    found = true;
                                    if context_row(ui, Icon::File, &n.path, "", None, false)
                                        .on_hover_text(&n.path)
                                        .clicked()
                                    {
                                        b.add(n.path.clone());
                                        b.query.clear();
                                        ui.close();
                                    }
                                }
                                if !found {
                                    ui.weak("No notes found");
                                }
                            });
                            ui.separator();
                            ui.add(TextEdit::singleline(&mut b.name).hint_text("Group name"));
                            if ui.button("Add group").clicked() {
                                let name = std::mem::take(&mut b.name);
                                b.add(if name.trim().is_empty() {
                                    "Group".into()
                                } else {
                                    name
                                });
                                let c = b.cards.last_mut().unwrap();
                                c.group = true;
                                c.size = [430., 310.];
                                ui.close();
                            }
                            if ui.button("Import .canvas").clicked() {
                                import = true;
                                ui.close();
                            }
                        });
                    if !narrow {
                        ui.separator();
                    }
                    if icon_button(ui, Icon::Minus, "Zoom out").clicked() {
                        zoom = 1. / 1.2;
                    }
                    if ui
                        .add(Button::new(format!("{:.0}%", b.zoom * 100.)).frame(false))
                        .on_hover_text("Reset zoom")
                        .clicked()
                    {
                        zoom = 1. / b.zoom;
                    }
                    if icon_button(ui, Icon::Plus, "Zoom in").clicked() {
                        zoom = 1.2;
                    }
                    if icon_button(ui, Icon::Fit, "Fit all cards").clicked() {
                        fit = true;
                    }
                    if b.connect.is_some() {
                        if !narrow {
                            ui.colored_label(tokens().lavender, "Select target");
                        }
                        if icon_button(ui, Icon::Close, "Cancel connection").clicked() {
                            b.connect = None;
                        }
                    }
                });
        });
        if import {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("JSON Canvas", &["canvas"])
                .pick_file()
            {
                let result = p
                    .canonicalize()
                    .ok()
                    .filter(|p| {
                        self.root
                            .canonicalize()
                            .is_ok_and(|root| p.starts_with(root))
                            && p.extension().is_some_and(|e| e == "canvas")
                            && p.metadata().is_ok_and(|m| m.len() < 16_000_000)
                    })
                    .ok_or_else(|| {
                        "Select a local .canvas file in this space (under 16 MB)".to_string()
                    })
                    .and_then(|p| std::fs::read(p).map_err(|e| e.to_string()))
                    .and_then(|bytes| b.import(&bytes, &g));
                if let Err(e) = result {
                    self.error = e
                } else {
                    fit = true;
                }
            }
        }

        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        if r.dragged() {
            b.pan = (Vec2::from(b.pan) + r.drag_delta()).into();
        }
        if r.clicked() {
            b.selected = None;
            b.connect = None;
        }
        if fit || b.fit_pending {
            b.fit_pending = false;
            b.fit(rect.size());
        }
        if zoom != 1. {
            b.zoom_at(rect.size() * 0.5, zoom);
        }
        if let Some(mouse) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|_| ui.rect_contains_pointer(rect))
        {
            let delta = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() / 0.003);
            if delta != 0. {
                b.zoom_at(mouse - rect.min, (delta * 0.003).exp());
            }
        }
        let origin = rect.min + Vec2::from(b.pan);
        let z = b.zoom;
        let cards: Vec<_> = b
            .cards
            .iter()
            .map(|c| Rect::from_min_size(origin + Vec2::from(c.xy) * z, Vec2::from(c.size) * z))
            .collect();
        if cards.is_empty() {
            p.text(
                rect.center() - vec2(0., 14.),
                Align2::CENTER_CENTER,
                "Start a board",
                semibold(18.),
                tokens().text,
            );
            let message = p.layout(
                "Choose Add to place a note or group. Right-click a card to connect it.".into(),
                FontId::proportional(14.),
                tokens().secondary,
                (rect.width() - 24.).clamp(1., 400.),
            );
            p.galley(
                rect.center() + vec2(-message.size().x * 0.5, 8.),
                message,
                tokens().secondary,
            );
        }
        for &(a, d) in &b.edges {
            if let (Some(source), Some(target)) = (cards.get(a), cards.get(d)) {
                if source.union(*target).intersects(rect) {
                    connection(
                        &p,
                        *source,
                        *target,
                        b.selected == Some(a) || b.selected == Some(d),
                    );
                }
            }
        }
        let mut remove = None;
        let mut open = None;
        for group in [true, false] {
            for (i, &area) in cards.iter().enumerate() {
                let c = &mut b.cards[i];
                if c.group != group || !rect.intersects(area) {
                    continue;
                }
                let id = if group { None } else { note_id(&g, &c.path) };
                let handle = Rect::from_min_size(area.max - Vec2::splat(14.), Vec2::splat(14.));
                let body = if group {
                    Rect::from_min_size(area.min, vec2(area.width(), (36. * z).max(12.)))
                } else {
                    area
                };
                let response = ui
                    .interact(
                        body.intersect(rect),
                        ui.id().with(("card", i)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Grab);
                if response.clicked() || response.secondary_clicked() || response.dragged() {
                    b.selected = Some(i);
                }
                draw_card(
                    &p,
                    area,
                    c,
                    id.map(|j| &g.nodes[j]),
                    z,
                    b.selected == Some(i) || b.connect == Some(i),
                    response.hovered(),
                );
                if response.dragged() {
                    c.xy = (Vec2::from(c.xy) + response.drag_delta() / z).into()
                }
                if response.double_clicked() {
                    open = id
                }
                if response.clicked() {
                    if let Some(a) = b.connect.take() {
                        if a != i && !b.edges.contains(&(a, i)) {
                            b.edges.push((a, i))
                        }
                    }
                }
                response.context_menu(|ui| {
                    if ui.button("Connect to…").clicked() {
                        b.connect = Some(i);
                        ui.close()
                    }
                    if ui.button("Disconnect").clicked() {
                        b.edges.retain(|&(a, d)| a != i && d != i);
                        ui.close()
                    }
                    if ui.button("Remove from board").clicked() {
                        remove = Some(i);
                        ui.close()
                    }
                });

                if area.width() < 30. || area.height() < 30. || !handle.intersects(rect) {
                    continue;
                }
                if b.selected == Some(i) || response.hovered() {
                    p.line_segment(
                        [
                            handle.left_bottom() + vec2(4., -3.),
                            handle.right_top() + vec2(-3., 4.),
                        ],
                        Stroke::new(1.4_f32, tokens().muted),
                    );
                }
                let resize = ui
                    .interact(
                        handle.intersect(rect),
                        ui.id().with(("size", i)),
                        Sense::drag(),
                    )
                    .on_hover_cursor(CursorIcon::ResizeNwSe);
                if resize.dragged() {
                    c.size = (Vec2::from(c.size) + resize.drag_delta() / z)
                        .clamp(vec2(140., 80.), vec2(1200., 1000.))
                        .into()
                }
            }
        }
        if let Some(i) = remove {
            b.remove(i)
        }
        if let Some(i) = open {
            self.open_note(i, None, 1)
        }
    }
}
#[test]
fn visual_links_are_separate() {
    let mut b = Board::default();
    for s in ["a", "b", "c"] {
        b.add(s.into())
    }
    b.edges = vec![(0, 1), (1, 2)];
    b.remove(0);
    assert_eq!(b.edges, [(0, 1)]);
}

#[test]
fn fitting_respects_both_axes_and_zoom_anchor() {
    let mut b = Board::default();
    b.add("tall".into());
    b.cards[0].size = [180., 1000.];
    let viewport = vec2(1000., 360.);
    b.fit(viewport);
    assert!((b.zoom - 0.312).abs() < 0.001);
    let point = vec2(200., 96.);
    let before = (point - Vec2::from(b.pan)) / b.zoom;
    b.zoom_at(point, 1.2);
    assert!((before - (point - Vec2::from(b.pan)) / b.zoom).length() < 0.001);
}
#[test]
fn more_than_six_additions_stay_distinct() {
    let mut board = Board::default();
    for i in 0..9 {
        board.add(i.to_string());
    }
    for (i, card) in board.cards.iter().enumerate() {
        let area = Rect::from_min_size(card.xy.into(), card.size.into());
        assert!(
            board.cards[..i]
                .iter()
                .all(|other| !area
                    .intersects(Rect::from_min_size(other.xy.into(), other.size.into())))
        );
    }
}
