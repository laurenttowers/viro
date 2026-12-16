use super::*;
use crate::graph::PairDirection;

fn draw_link(
    index: usize,
    stride: usize,
    edge: (usize, usize),
    selected: Option<usize>,
    hover: Option<usize>,
) -> bool {
    let touches = |id: usize| edge.0 == id || edge.1 == id;
    stride == 1
        || index.is_multiple_of(stride)
        || selected.is_some_and(touches)
        || hover.is_some_and(touches)
}

fn edge_budget(
    edge_count: usize,
    stride: usize,
    selected_degree: usize,
    hovered_degree: usize,
) -> usize {
    if stride <= 1 {
        edge_count
    } else {
        edge_count
            .div_ceil(stride)
            .saturating_add(selected_degree)
            .saturating_add(hovered_degree)
            .min(edge_count)
    }
}

fn local_pair_color(g: &Graph, local: Option<usize>, (a, b): (usize, usize), t: Tokens) -> Color32 {
    if let Some(selected) = local {
        let peer = if a == selected {
            Some(b)
        } else if b == selected {
            Some(a)
        } else {
            None
        };
        if let Some(peer) = peer {
            return match g.pair_direction(selected, peer) {
                PairDirection::Incoming => t.info,
                PairDirection::Outgoing => t.success,
                PairDirection::Both | PairDirection::None => t.lavender,
            };
        }
    }
    t.lavender
}

const MAX_LABELS: usize = 512;

fn top_labels<T: Ord>(labels: &mut [T], limit: usize) -> &[T] {
    if limit == 0 {
        return &[];
    }
    if labels.len() > limit {
        let cutoff = labels.len() - limit;
        labels.select_nth_unstable(cutoff);
        let top = &mut labels[cutoff..];
        top.sort_unstable();
        top
    } else {
        labels.sort_unstable();
        labels
    }
}

#[allow(clippy::too_many_arguments)]
fn pick_world(
    g: &Graph,
    pos: &[Vec2],
    visible: &[bool],
    center: Pos2,
    offset: Vec2,
    zoom: f32,
    radius_scale: f32,
    point: Pos2,
) -> Option<usize> {
    let radius_factor = zoom * radius_scale;
    pos.iter()
        .enumerate()
        .filter_map(|(i, &v)| {
            if !visible[i] {
                return None;
            }
            let s = center + (v + offset) * zoom;
            let r = (g.nodes[i].radius() * radius_factor).clamp(1.35, 80.);
            let d = s.distance_sq(point);
            (d < (r + 4.).powi(2)).then_some((i, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

// Bound background geometry during navigation. Keep the graph and layout exact.
const MOTION_LINKS: usize = 20_000;

impl App {
    fn edge_stride(&self, total: usize, moving: bool) -> usize {
        let style = &self.ws.graph.style;
        if moving
            && self.zoom < 0.8
            && style.simplify_motion
            && total > 2 * MOTION_LINKS
            && style.mode == graph_tools::Mode::Links
            && !style.arrows
            && !self.filters.local
            && self.graph_runtime.selection.is_empty()
            && !self.route.active()
            && self.query.trim().is_empty()
            && self.filters.hidden.is_empty()
            && self.filters.tag.trim().is_empty()
            && self.filters.min == 0
        {
            total.div_ceil(MOTION_LINKS)
        } else {
            1
        }
    }

    pub(super) fn canvas(&mut self, ui: &mut Ui) {
        if self.g.notes == 0 {
            self.empty_vault(ui);
            return;
        }
        if self.show_folio(ui) {
            return;
        }
        let slot = self.graph_runtime.pane;
        let previous = (self.offset, self.zoom, self.fit, self.fly);
        if let Some((offset, zoom, fit)) = self.graph_runtime.cameras[slot] {
            self.offset = offset;
            self.zoom = zoom;
            if self.drawing_other {
                self.fit = fit;
                self.fly = None;
            }
        } else if self.fly.is_none() {
            self.fit = true;
        }
        self.draw_graph(ui, slot);
        self.graph_runtime.cameras[slot] = Some((self.offset, self.zoom, self.fit));
        if self.drawing_other {
            (self.offset, self.zoom, self.fit, self.fly) = previous;
        }
    }
    fn draw_graph(&mut self, ui: &mut Ui, slot: usize) {
        self.contributions_ui(ui, extensions::Slot::Graph);
        let g = self.g.clone();
        if self
            .graph_runtime
            .analysis
            .prepare(&g, &self.ws.graph.style)
        {
            self.graph_runtime.note_graph_changed();
            self.graph_runtime.menu = None;
            self.graph_runtime.emphasis = [None; 8];
        }
        if self.graph_runtime.analysis.take_clustering_started() && self.fit {
            self.graph_runtime.arm_lens_fit(self.ws.graph.style.mode);
        }
        let frame = ui.ctx().cumulative_frame_nr();
        if self.graph_runtime.playing
            && self.ws.graph.style.mode == graph_tools::Mode::Timeline
            && self.graph_runtime.tick != Some(frame)
        {
            self.graph_runtime.tick = Some(frame);
            let progress = &mut self.ws.graph.style.progress;
            *progress = (*progress + ui.input(|i| i.stable_dt) / 20.).min(1.);
            self.graph_runtime.playing = *progress < 1.;
            ui.ctx().request_repaint();
        }
        self.route_bar(ui);
        let (resp, paint) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        if !rect.is_positive() {
            return;
        }
        let camera = (self.offset, self.zoom);
        let center = rect.center();
        let grouped = self.enabled(Contribution::Groups);
        let style_mode = self.ws.graph.style.mode;
        if self
            .graph_runtime
            .analysis
            .poll_groups(&g, &self.ws.graph.style, ui.ctx())
            && self.graph_runtime.take_ready_fit(style_mode)
        {
            self.fit = true;
        }
        let style = &self.ws.graph.style;
        let mut scratch = std::mem::take(&mut self.graph_runtime.scratch);
        let analysis = &self.graph_runtime.analysis;
        scratch.visible.clear();
        scratch
            .visible
            .extend(self.shown.iter().enumerate().map(|(i, &v)| {
                v && analysis.visible(i, style.progress)
                    && (!self.graph_runtime.isolate
                        || self.graph_runtime.selection.is_empty()
                        || self.graph_runtime.selection.contains(&i)
                        || g.nodes[i]
                            .neighbors()
                            .any(|j| self.graph_runtime.selection.contains(&j)))
            }));
        scratch.pos.clear();
        scratch.pos.extend(
            self.frame
                .pos
                .iter()
                .zip(&analysis.shift)
                .map(|(&p, &v)| p + v),
        );
        if self.fit {
            self.fly = None;
            let mut bounds = Rect::NOTHING;
            for (i, &v) in scratch.pos.iter().enumerate() {
                if scratch.visible[i] && (!self.route.active() || self.route.contains(i)) {
                    bounds.extend_with(v.to_pos2())
                }
            }
            if bounds.is_finite() {
                self.offset = -bounds.center().to_vec2();
                // Leave room for the floating controls when fitting a large, zoomed-out graph.
                let side = if self.route.active() { 160. } else { 36. };
                let viewport = (rect.size() - vec2(side, 112.)).max(rect.size() * 0.6);
                self.zoom = (viewport / bounds.expand(60.).size())
                    .min_elem()
                    .clamp(0.0001, 3.)
            }
            self.fit = self.frame.active;
        }
        if let Some(i) = self.fly {
            let target = -scratch.pos[i];
            if ui.style().animation_time <= 0. {
                self.offset = target;
                self.zoom = self.zoom.max(1.7);
            } else {
                self.offset += (target - self.offset) * 0.22;
                self.zoom += (self.zoom.max(1.7) - self.zoom) * 0.2;
            }
            if (target - self.offset).length() < 0.3 && self.zoom > 1.68 {
                self.fly = None
            } else {
                ui.ctx().request_repaint()
            }
        }
        let cursor = resp.hover_pos();
        if !self.drawing_other
            && !ui.ctx().wants_keyboard_input()
            && (resp.hovered() || ui.memory(|m| m.focused().is_none()))
            && !ui.input(|i| i.modifiers.any())
        {
            let moving = ui.input(|input| {
                let held = |key| i32::from(input.key_down(key)) as f32;
                let pan = vec2(
                    held(Key::ArrowLeft) - held(Key::ArrowRight),
                    held(Key::ArrowUp) - held(Key::ArrowDown),
                );
                let zoom = held(Key::Plus) + held(Key::Equals) - held(Key::Minus);
                if pan != Vec2::ZERO || zoom != 0. {
                    self.fit = false;
                    self.fly = None;
                    self.offset += pan * input.stable_dt * 480. / self.zoom;
                    self.zoom =
                        (self.zoom * (zoom * input.stable_dt * 2.).exp()).clamp(0.0001, 12.);
                    return true;
                }
                false
            });
            if moving {
                self.graph_runtime.record_user_input();
                ui.ctx().request_repaint();
            }
        }
        if let Some(p) = cursor {
            let delta = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() / 0.0035);
            if delta != 0. {
                self.fit = false;
                self.fly = None;
                self.graph_runtime.record_user_input();
                let old = self.zoom;
                self.zoom = (old * (delta * 0.0035).exp()).clamp(0.0001, 12.);
                self.offset += (p - center) * (1. / self.zoom - 1. / old)
            }
        }
        let style_radius = self.ws.graph.style.radius;
        if resp.drag_started() {
            self.fit = false;
            self.fly = None;
            self.graph_runtime.record_user_input();
            self.drag = ui.input(|i| i.pointer.press_origin()).and_then(|origin| {
                pick_world(
                    &g,
                    &scratch.pos,
                    &scratch.visible,
                    center,
                    self.offset,
                    self.zoom,
                    style_radius,
                    origin,
                )
            });
        }
        if resp.dragged() {
            if let Some(i) = self.drag {
                if let Some(p) = resp.interact_pointer_pos() {
                    let shift = self.graph_runtime.analysis.shift[i];
                    let target = (p - center) / self.zoom - self.offset - shift;
                    self.pin(i, Some(target));
                    scratch.pos[i] = target + shift;
                }
            } else {
                self.offset += resp.drag_delta() / self.zoom
            }
        }
        if resp.drag_stopped() {
            self.drag = None
        }
        let visible = &scratch.visible;
        let pos = &scratch.pos;
        scratch.screen.clear();
        scratch
            .screen
            .extend(pos.iter().map(|&v| center + (v + self.offset) * self.zoom));
        let screen = &scratch.screen;
        let zoom = self.zoom;
        let radius_factor = zoom * style_radius;
        let radius = |i: usize| (g.nodes[i].radius() * radius_factor).clamp(1.35, 80.);
        let pick = |p: Pos2| {
            screen
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let d = s.distance_sq(p);
                    (visible[i] && d < (radius(i) + 4.).powi(2)).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|x| x.0)
        };
        let hover = cursor.and_then(pick);
        if resp.clicked() && ui.input(|i| i.modifiers.command || i.modifiers.ctrl) {
            if let Some(i) = hover {
                if !self.graph_runtime.selection.remove(&i) {
                    self.graph_runtime.selection.insert(i);
                }
            }
        } else if resp.clicked() && self.route.waiting() {
            if let Some(i) = hover {
                self.finish_route(i)
            }
        } else if resp.clicked()
            && ui.input(|i| i.modifiers.shift)
            && self.selected.is_some_and(|i| i < g.notes)
            && hover != self.selected
            && hover.is_some_and(|i| i < g.notes)
        {
            self.begin_route(self.selected.unwrap());
            self.finish_route(hover.unwrap())
        } else if resp.double_clicked() {
            if let Some(i) = self.selected.or(hover) {
                self.details_at = 0.;
                self.pin(i, None);
                if i < g.notes {
                    self.open_note(i, None, 0)
                } else {
                    self.select(Some(i), false)
                }
                ui.ctx().request_repaint()
            }
        } else if resp.clicked() {
            let opening = self.selected.is_none() && hover.is_some();
            if let Some(old) = self.selected.filter(|&i| Some(i) != hover) {
                let history = &mut self.graph_runtime.history;
                history.push(old);
                if history.len() > 64 {
                    history.remove(0);
                }
            }
            self.select(hover, false);
            if opening {
                // Keep the canvas under the pointer until the second click can arrive.
                self.details_at = ui.input(|i| i.time + 0.32);
                ui.ctx().request_repaint();
            }
        }
        let style = &self.ws.graph.style;
        // Animate one neighborhood, never a separate egui animation per node.
        let amount = ui
            .ctx()
            .animate_bool_responsive(resp.id.with("focus"), hover.is_some());
        if hover.is_some() || amount <= 0. {
            self.graph_runtime.emphasis[slot] = hover;
        }
        let emphasis = self.graph_runtime.emphasis[slot];
        scratch.lit.clear();
        scratch.lit.resize(screen.len(), true);
        if self.route.active() {
            for (i, on) in scratch.lit.iter_mut().enumerate() {
                *on = self.route.contains(i)
            }
        } else if let Some(i) = emphasis {
            scratch.lit.fill(false);
            scratch.lit[i] = true;
            for j in g.nodes[i].neighbors() {
                scratch.lit[j] = true
            }
        } else if !self.query.trim().is_empty() {
            scratch.lit.clone_from(&self.hits)
        }
        let lit = &scratch.lit;
        if let Some(i) = hover.filter(|_| !resp.dragged()) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            resp.clone().on_hover_ui_at_pointer(|ui| {
                if i < g.notes {
                    self.preview(ui, i);
                } else {
                    ui.label(&g.nodes[i].path);
                }
            });
        }
        let moved = camera != (self.offset, self.zoom);
        let stride = self.edge_stride(g.edges.len(), self.frame.active || moved);
        if stride > 1 && moved {
            // Redraw in full even after a single wheel event on a settled graph.
            ui.ctx().request_repaint();
        }
        let hovered = hover.or(emphasis);
        let selected_degree = self.selected.map_or(0, |i| g.nodes[i].degree());
        let hovered_degree = hovered
            .filter(|&h| Some(h) != self.selected)
            .map_or(0, |i| g.nodes[i].degree());
        let edge_cap = edge_budget(g.edges.len(), stride, selected_degree, hovered_degree);
        let mut marks = super::gpu::Batch::from_scratch(
            rect,
            edge_cap + screen.len(),
            slot,
            std::mem::take(&mut scratch.instances),
        );
        let local = self.selected.filter(|_| self.filters.local);
        let base_alpha = if local.is_some() { 52. } else { 11. };
        let base_color = tokens()
            .secondary
            .gamma_multiply((base_alpha * style.opacity / 255.).min(1.));
        let dim = if emphasis.is_some() && !self.route.active() {
            1. - amount * 0.78
        } else {
            0.22
        };
        let dim_edge = base_color.gamma_multiply(dim);
        let focus = hover.or(local).or(self.selected);
        let palette = tokens();
        for (index, &(a, b)) in g.edges.iter().enumerate() {
            if !draw_link(index, stride, (a, b), self.selected, hovered)
                || !visible[a]
                || !visible[b]
                || !rect.intersects(Rect::from_two_pos(screen[a], screen[b]))
            {
                continue;
            }
            let near = if self.route.active() {
                self.route.edge(a, b)
            } else {
                focus == Some(a) || focus == Some(b)
            };
            let active = if self.route.active() {
                near
            } else {
                lit[a] && lit[b]
            };
            let c = if !active {
                dim_edge
            } else if self.route.active() {
                palette.warning.gamma_multiply(style.opacity.min(1.))
            } else if near {
                local_pair_color(&g, local, (a, b), palette)
                    .gamma_multiply(0.52 * style.opacity.min(1.))
            } else {
                base_color
            };
            marks.edge(
                screen[a],
                screen[b],
                style.width
                    * if near && self.route.active() {
                        3.
                    } else if near {
                        1.4
                    } else {
                        0.8
                    },
                c,
            );
            if style.arrows && active {
                let mut arrow = |from: usize, to: usize| {
                    let diff = screen[to] - screen[from];
                    let size = (zoom * 4.).clamp(3., 10.);
                    if diff.length() < radius(from) + radius(to) + size * 1.5 {
                        return;
                    }
                    let dir = diff.normalized();
                    let tip = screen[to] - dir * (radius(to) + 1.);
                    for side in [-0.55, 0.55] {
                        marks.edge(
                            tip,
                            tip + size * (dir.rot90() * side - dir),
                            style.width.max(0.8),
                            if near {
                                c
                            } else {
                                tokens().muted.gamma_multiply(0.5 * style.opacity.min(1.))
                            },
                        );
                    }
                };
                // Graph::build stores the first encountered direction, even for reciprocal pairs.
                arrow(a, b);
                if g.occurrences.contains_key(&(b, a)) {
                    arrow(b, a);
                }
            }
        }
        if style.tags {
            self.graph_runtime
                .analysis
                .tags(&mut marks, &paint, screen, visible, zoom);
        }
        scratch.labels.clear();
        for (i, &p) in screen.iter().enumerate() {
            if !visible[i] || !rect.expand(80.).contains(p) {
                continue;
            }
            let n = &g.nodes[i];
            let r = radius(i);
            let focus = self.graph_runtime.selection.contains(&i)
                || Some(i) == hover
                || if self.route.active() {
                    lit[i]
                } else {
                    Some(i) == self.selected || self.route.start == Some(i)
                };
            let group_color = if grouped
                && style.mode == graph_tools::Mode::Links
                && g.nodes[i].kind == Kind::Note
            {
                let colors = [
                    [0, 114, 178],
                    [230, 159, 0],
                    [0, 158, 115],
                    [204, 121, 167],
                    [86, 180, 233],
                    [213, 94, 0],
                    [240, 228, 66],
                ];
                let [r, g, b] = colors[g
                    .domains
                    .binary_search(&g.nodes[i].domain)
                    .unwrap_or_default()
                    % colors.len()];
                Some(Color32::from_rgb(r, g, b))
            } else {
                None
            };
            let color = self.graph_runtime.analysis.color(i, style, group_color);
            let c = if lit[i] || focus {
                color
            } else {
                color.gamma_multiply(dim)
            };
            if focus || n.info.conflict.is_some() || self.frame.pinned[i] {
                let ring = if n.info.conflict.is_some() || self.route.active() && lit[i] {
                    tokens().warning
                } else if Some(i) == self.selected {
                    tokens().lavender
                } else if focus {
                    tokens().text
                } else {
                    tokens().accent
                };
                let outline = if Some(i) == self.selected { 4.5 } else { 3. };
                if focus {
                    marks.disk(p, r + outline + 4., ring.gamma_multiply(0.13));
                }
                marks.disk(p, r + outline, ring);
                marks.disk(p, r + outline - 1.5, tokens().bg);
            }
            if style.outline > 0. && !focus {
                marks.disk(p, r + style.outline.min(4.), tokens().muted);
            }
            marks.disk(p, r, c);
            if focus || n.root() || self.zoom > style.threshold && lit[i] {
                scratch
                    .labels
                    .push((Some(i) == hover, focus, n.root(), n.degree(), i))
            }
        }
        let (draw, recycled) = marks.commit(&mut self.graph_runtime.gpu_slots[slot]);
        scratch.instances = recycled;
        paint.add(eframe::egui_wgpu::Callback::new_paint_callback(rect, draw));
        if let Some(i) = self.selected.filter(|&i| visible.get(i) == Some(&true)) {
            for j in self.knowledge.edges(&g, self.selected) {
                if visible.get(j) == Some(&true) {
                    let dash = (screen[i].distance(screen[j]) / 300.).max(6.);
                    paint.extend(Shape::dashed_line(
                        &[screen[i], screen[j]],
                        Stroke::new(1.5_f32, tokens().lavender),
                        dash,
                        dash * 0.8,
                    ));
                }
            }
        }
        scratch.occupied.clear();
        // Keep the dense graph budget unchanged. On small maps, try above the node
        // when a neighbouring disk would obscure the label below it.
        let blocked = |label: Rect| {
            screen.len() <= 128
                && screen.iter().enumerate().any(|(id, &center)| {
                    visible[id] && label.distance_sq_to_pos(center) < (radius(id) + 2.).powi(2)
                })
        };
        for &(_, focus, root, _, i) in top_labels(&mut scratch.labels, MAX_LABELS).iter().rev() {
            let strong = focus || root;
            let p = screen[i] + vec2(0., radius(i) + 4.);
            if !strong && scratch.occupied.iter().any(|rect| rect.contains(p)) {
                continue;
            }
            let title = &g.nodes[i].title;
            let galley = paint.layout_no_wrap(
                title.clone(),
                if strong {
                    medium(style.font + 2.)
                } else {
                    FontId::proportional(style.font)
                },
                if strong {
                    tokens().text
                } else {
                    tokens().secondary
                },
            );
            let mut label = Align2::CENTER_TOP.anchor_size(p, galley.size());
            if self.route.contains(i) {
                let left = label.left().clamp(
                    rect.left() + 5.,
                    (rect.right() - label.width() - 5.).max(rect.left() + 5.),
                );
                label = label.translate(vec2(left - label.left(), 0.));
            }
            if blocked(label) {
                let above = label.translate(vec2(0., -2. * (radius(i) + 4.) - label.height()));
                if above.top() >= rect.top() && !blocked(above) {
                    label = above;
                } else if !focus {
                    continue;
                }
            }
            if scratch.occupied.iter().any(|r| r.intersects(label)) {
                continue;
            }
            scratch.occupied.push(label.expand2(vec2(8., 5.)));
            if strong {
                paint.rect_filled(label.expand2(vec2(6., 3.)), 6., tokens().elevated);
            }
            paint.galley(label.min, galley, Color32::WHITE);
        }
        self.graph_runtime.scratch = scratch;
        if resp.secondary_clicked() {
            // A note opens its own menu; anywhere else opens the graph menu.
            self.graph_runtime.menu = Some(
                hover
                    .filter(|&i| i < g.notes)
                    .map_or(graph_tools::Menu::Canvas, graph_tools::Menu::Node),
            );
        }
        if let Some(menu) = self.graph_runtime.menu {
            studio_context_menu(&resp, 224., |ui| match menu {
                graph_tools::Menu::Node(i) => {
                    ui.horizontal(|ui| {
                        ui.add_space(SPACE_SM);
                        ui.add(
                            Label::new(
                                RichText::new(&g.nodes[i].title)
                                    .font(semibold(13.5))
                                    .color(tokens().text),
                            )
                            .truncate(),
                        );
                    });
                    ui_menu_separator(ui);
                    self.note_menu(ui, i);
                    if self.frame.pinned.get(i) == Some(&true)
                        && ui_menu_item(ui, Some(Icon::Pin), "Unpin node", "", false, true)
                            .clicked()
                    {
                        self.pin(i, None);
                        ui.close();
                    }
                }
                graph_tools::Menu::Canvas => self.graph_menu(ui),
            });
        }
        if stride > 1 && rect.width() > 130. && rect.height() > 42. {
            let caption = if rect.width() > 230. {
                format!("Link preview  ·  1 in {stride} + focused")
            } else {
                "Link preview".to_owned()
            };
            let badge = paint.layout_no_wrap(caption, medium(12.), tokens().text);
            let origin = rect.left_top() + vec2(14., 12.);
            squircle::paint_squircle(
                &paint,
                Rect::from_min_size(origin, badge.size()).expand2(vec2(8., 5.)),
                radius_sm(),
                tokens().elevated,
                Stroke::new(1_f32, tokens().border),
            );
            paint.galley(origin, badge, tokens().text);
        }
        let count = self
            .graph_runtime
            .scratch
            .visible
            .iter()
            .filter(|&&x| x)
            .count();
        if count == 0 {
            let empty = g.notes == 0;
            if empty && rect.height() >= 204. {
                let mut logo = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(
                    center - vec2(0., 40.),
                    Vec2::splat(32.),
                )));
                brand(&mut logo, 32.);
            }
            paint.text(
                center,
                Align2::CENTER_CENTER,
                if empty {
                    "No notes in this space"
                } else {
                    "No visible notes"
                },
                semibold(16.),
                tokens().secondary,
            );
            if !self.drawing_other && rect.height() >= 204. {
                let mut reset = ui.new_child(
                    UiBuilder::new()
                        .max_rect(Rect::from_center_size(
                            center + vec2(0., 34.),
                            vec2(176., CONTROL_MD),
                        ))
                        .layout(Layout::centered_and_justified(Direction::LeftToRight)),
                );
                if empty {
                    if ui_button(&mut reset, "Open local folder…", ButtonVariant::Primary).clicked()
                    {
                        self.pick_vault(ui.ctx());
                        return;
                    }
                } else if ui_button(
                    &mut reset,
                    "Clear network filters",
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    self.filters = Default::default();
                    self.ws.graph.style.progress = 1.;
                    self.graph_runtime.playing = false;
                    self.fit = true;
                    self.dirty = true;
                }
            }
        }
        if !self.drawing_other {
            if rect.width() > 632. && rect.height() > 144. {
                let anchor = rect.left_bottom() + vec2(16., -33.);
                let state = if self.frozen {
                    "Frozen"
                } else if self.frame.active {
                    "Settling"
                } else {
                    "Settled"
                };
                paint.text(
                    anchor,
                    Align2::LEFT_CENTER,
                    format!("{count} visible   ·   {state}"),
                    FontId::proportional(12.),
                    tokens().muted,
                );
            }
            self.graph_toolbar(ui, rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{scan, File};
    use graph_tools::Mode;

    #[test]
    fn floating_zoom_keeps_selection_and_simulation_coordinates() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/graph-toolbar"), &ctx);
        app.g = Arc::new(Graph::build(
            &[(
                "Topic.md".into(),
                File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(scan("Body")),
                },
            )]
            .into_iter()
            .collect(),
        ));
        app.frame.pos = vec![vec2(8., 12.)];
        app.frame.pinned = vec![true];
        app.select(Some(0), false);
        app.sync();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960., 520.));
        let pos = screen.center_bottom() - vec2(96., 33.);
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                });
            }
            let _ = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(eframe::egui::Frame::NONE)
                        .show(ctx, |ui| app.canvas(ui));
                },
            );
        }
        assert_eq!(app.zoom, 3. / 1.25);
        assert_eq!(app.selected, Some(0));
        assert_eq!(app.frame.pos, [vec2(8., 12.)]);
        assert_eq!(app.frame.pinned, [true]);
    }

    fn two_notes() -> Arc<Graph> {
        Arc::new(Graph::build(
            &[("One/A.md", ""), ("Two/B.md", "")]
                .into_iter()
                .map(|(path, source)| {
                    (
                        path.into(),
                        File {
                            stamp: (std::time::UNIX_EPOCH, 0),
                            data: Some(scan(source)),
                        },
                    )
                })
                .collect(),
        ))
    }

    #[test]
    fn reset_positions_unpins_and_restores_the_default_layout() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g = two_notes();
        let defaults = layout::seeds(&app.g);
        // Both notes were dragged far from their seeds and pinned in an earlier session.
        let saved: Saved = app
            .g
            .nodes
            .iter()
            .map(|n| (n.path.clone(), (vec2(4000., -4000.), true)))
            .collect();
        let (worker, frame) = layout::spawn(app.g.clone(), saved, ctx.clone(), app.forces, true);
        app.worker = Some(worker);
        app.frame = frame;
        app.frozen = true;
        app.fit = false;
        assert!(app.frame.pinned.iter().all(|&p| p));

        app.reset_positions();

        // The UI frame and saved pins update at once, not only the camera.
        assert_eq!(app.frame.pos, defaults);
        assert!(app.frame.pinned.iter().all(|&p| !p));
        assert!(app.fit && !app.frozen && app.pins_dirty);
        // The worker unpins every node, restarts from the seeds and reheats.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let frame = loop {
            let next = app.worker.as_ref().unwrap().frame.lock().unwrap().take();
            if let Some(f) = next.filter(|f| f.pinned.iter().all(|&p| !p)) {
                break f;
            }
            assert!(std::time::Instant::now() < deadline, "worker never reset");
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert!(frame.active, "simulation reheats after a reset");
        for (p, d) in frame.pos.iter().zip(&defaults) {
            assert!((*p - *d).length() < (*p - vec2(4000., -4000.)).length());
        }
        let saved = app.saved();
        assert!(saved.values().all(|&(_, pinned)| !pinned));
    }

    #[test]
    fn right_click_opens_node_or_graph_menu() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/graph-menu"), &ctx);
        app.g = two_notes();
        app.frame.pos = vec![vec2(-20., 0.), vec2(20., 0.)];
        app.frame.pinned = vec![false; 2];
        app.sync();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960., 520.));
        let click = |app: &mut App, pos: Pos2| {
            for pressed in [None, Some(true), Some(false)] {
                let mut events = vec![Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Secondary,
                        modifiers: Modifiers::NONE,
                    });
                }
                let _ = ctx.run(
                    RawInput {
                        events,
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default()
                            .frame(eframe::egui::Frame::NONE)
                            .show(ctx, |ui| app.canvas(ui));
                    },
                );
            }
        };
        click(&mut app, pos2(40., 60.));
        assert_eq!(app.graph_runtime.menu, Some(graph_tools::Menu::Canvas));
        // Fit places the first note left of the canvas center.
        let center = screen.center();
        let node = center + (app.frame.pos[0] + app.offset) * app.zoom;
        click(&mut app, node);
        assert_eq!(app.graph_runtime.menu, Some(graph_tools::Menu::Node(0)));
    }

    #[test]
    fn dense_motion_preserves_focused_links_and_returns_to_full_detail() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.zoom = 0.2;
        let links = |step| {
            (0..85_000)
                .filter(|&i| draw_link(i, step, (i, i + 1), Some(17), Some(23)))
                .collect::<Vec<_>>()
        };
        assert_eq!(app.edge_stride(27_608, true), 1);
        let stride = app.edge_stride(85_000, true);
        let draft = links(stride);
        assert!(draft.len() <= MOTION_LINKS + 4);
        assert!(draft.windows(2).all(|pair| pair[0] < pair[1]));
        for id in [16, 17, 22, 23] {
            assert!(draft.contains(&id));
        }
        assert_eq!(links(app.edge_stride(85_000, false)).len(), 85_000);
        app.filters.local = true;
        assert_eq!(app.edge_stride(85_000, true), 1);
        app.filters.local = false;
        app.query = "optics".into();
        assert_eq!(app.edge_stride(85_000, true), 1);
        app.query.clear();
        app.ws.graph.style.arrows = true;
        assert_eq!(app.edge_stride(85_000, true), 1);
        app.ws.graph.style.arrows = false;
        app.ws.graph.style.simplify_motion = false;
        let saved = Workspace::decode(&serde_json::to_vec(&app.ws).unwrap()).unwrap();
        assert!(!saved.graph.style.simplify_motion);
        assert_eq!(app.edge_stride(85_000, true), 1);
    }

    #[test]
    fn graph_panels_build_gpu_callbacks_for_each_lens() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures"), &ctx);
        let files = [("One/A.md", "[[B]] #topic"), ("Two/B.md", "[[A]] #topic")]
            .into_iter()
            .map(|(path, source)| {
                (
                    path.into(),
                    File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(scan(source)),
                    },
                )
            })
            .collect();
        app.g = Arc::new(Graph::build(&files));
        app.frame.pos = vec![vec2(-10., 0.), vec2(10., 0.)];
        app.frame.pinned = vec![false; 2];
        app.select(Some(0), false);
        app.sync();
        app.ws.graph.style.arrows = true;
        app.ws.graph.style.tags = true;
        for mode in [
            Mode::Links,
            Mode::Domains,
            Mode::Communities,
            Mode::Bridges,
            Mode::Timeline,
        ] {
            app.ws.graph.style.mode = mode;
            app.fit = true;
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1150., 740.))),
                    ..Default::default()
                },
                |ctx| {
                    SidePanel::left("graph controls").show(ctx, |ui| app.graph_controls(ui));
                    CentralPanel::default().show(ctx, |ui| app.canvas(ui));
                },
            );
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| matches!(shape.shape, Shape::Callback(_))),
                "{mode:?}"
            );
            assert!(app.zoom.is_finite());
            assert_eq!(app.g.links, 2);
        }
    }

    #[test]
    fn local_pair_color_distinguishes_directed_and_non_incident_edges() {
        let files = [
            ("Selected.md", "[[Selected]] [[Out]] [[Both]]"),
            ("In.md", "[[Selected]] [[Out]]"),
            ("Out.md", ""),
            ("Both.md", "[[Selected]]"),
        ]
        .into_iter()
        .map(|(path, source)| {
            (
                path.into(),
                File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(scan(source)),
                },
            )
        })
        .collect();
        let g = Graph::build(&files);
        let t = tokens();
        let sel = g.path_id("Selected.md").unwrap();
        let inc = g.path_id("In.md").unwrap();
        let out = g.path_id("Out.md").unwrap();
        let both = g.path_id("Both.md").unwrap();
        assert_eq!(local_pair_color(&g, Some(sel), (inc, sel), t), t.info);
        assert_eq!(local_pair_color(&g, Some(sel), (sel, out), t), t.success);
        assert_eq!(local_pair_color(&g, Some(sel), (sel, both), t), t.lavender);
        // Non-incident edge between an incoming neighbor and outgoing neighbor stays neutral.
        assert_eq!(local_pair_color(&g, Some(sel), (inc, out), t), t.lavender);
        assert_eq!(local_pair_color(&g, None, (sel, out), t), t.lavender);
    }

    #[test]
    fn edge_budget_reserves_capacity_for_focused_edges_and_caps_at_total() {
        assert_eq!(edge_budget(100_000, 1, 500, 300), 100_000);
        assert_eq!(edge_budget(100_000, 5, 1_200, 800), 22_000);
        assert_eq!(edge_budget(1_000, 5, 900, 900), 1_000);
    }

    #[test]
    fn top_labels_matches_full_sort_order_and_ties() {
        let mut raw: Vec<(bool, bool, bool, usize, usize)> = (0..2_000)
            .map(|i| (i == 777, i % 97 == 0, i % 53 == 0, (i * 31) % 40, i))
            .collect();
        let mut expected = raw.clone();
        expected.sort_unstable();
        let expected_top: Vec<_> = expected.into_iter().rev().take(MAX_LABELS).collect();

        let actual_top: Vec<_> = top_labels(&mut raw, MAX_LABELS)
            .iter()
            .rev()
            .copied()
            .collect();
        assert_eq!(actual_top, expected_top);

        let mut small = vec![(false, false, false, 3, 1), (true, true, false, 1, 0)];
        let actual_small: Vec<_> = top_labels(&mut small, MAX_LABELS)
            .iter()
            .rev()
            .copied()
            .collect();
        assert_eq!(actual_small[0].4, 0);
        assert_eq!(actual_small[1].4, 1);
    }

    #[test]
    fn dragging_node_projects_updated_pose_in_the_same_frame() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/drag-sync"), &ctx);
        app.g = two_notes();
        app.frame.pos = vec![vec2(0., 0.), vec2(120., 0.)];
        app.frame.pinned = vec![false; 2];
        app.fit = false;
        app.offset = Vec2::ZERO;
        app.zoom = 1.;
        app.graph_runtime.cameras[0] = Some((Vec2::ZERO, 1., false));
        app.sync();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let center = screen.center();
        let mut run = |events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(eframe::egui::Frame::NONE)
                        .show(ctx, |ui| app.canvas(ui));
                },
            );
        };
        // Initial frame to establish layout.
        run(vec![Event::PointerMoved(center)]);
        // Press on node 0 at screen center.
        run(vec![
            Event::PointerMoved(center),
            Event::PointerButton {
                pos: center,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ]);
        // Drag node 0 by (+40, +25) in a single frame.
        let target = center + vec2(40., 25.);
        run(vec![Event::PointerMoved(target)]);
        assert_eq!(app.drag, Some(0));
        assert!((app.frame.pos[0] - vec2(40., 25.)).length() < 0.01);
        assert!(
            (app.graph_runtime.scratch.screen[0] - target).length() < 0.01,
            "drawn screen coordinate must update in the same frame as drag input"
        );
    }
}
