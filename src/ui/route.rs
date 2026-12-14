use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Route {
    pub start: Option<usize>,
    end: Option<usize>,
    path: Vec<usize>,
    steps: Vec<Option<usize>>,
    policy: Policy,
    alternative: bool,
    unavailable: bool,
    failed: bool,
    generation: u64,
    last_visible: Vec<bool>,
    job: Option<(u64, search::Job<Vec<usize>>)>,
}
#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Policy {
    pub directed: bool,
    pub hops: usize,
}
#[cfg(test)]
fn shortest(g: &Graph, shown: &[bool], start: usize, end: usize) -> Vec<usize> {
    find(g, shown, start, end, Policy::default(), None)
}
pub(super) fn find(
    g: &Graph,
    shown: &[bool],
    start: usize,
    end: usize,
    policy: Policy,
    omit: Option<(usize, usize)>,
) -> Vec<usize> {
    if !shown[start] || !shown[end] {
        return vec![];
    }
    let mut prev = vec![usize::MAX; g.notes];
    let mut depth = vec![0usize; g.notes];
    prev[start] = start;
    let mut queue = VecDeque::from([start]);
    while let Some(i) = queue.pop_front() {
        if i == end {
            let mut path = vec![i];
            while *path.last().unwrap() != start {
                path.push(prev[*path.last().unwrap()])
            }
            path.reverse();
            return path;
        }
        if policy.hops > 0 && depth[i] >= policy.hops {
            continue;
        }
        // Ignore files and ghosts even when they are visible on the canvas.
        for j in g.nodes[i].neighbors() {
            if policy.directed && !g.occurrences.contains_key(&(i, j))
                || omit == Some((i, j))
                || !policy.directed && omit == Some((j, i))
            {
                continue;
            }
            if j < g.notes && shown[j] && prev[j] == usize::MAX {
                prev[j] = i;
                depth[j] = depth[i] + 1;
                queue.push_back(j);
            }
        }
    }
    vec![]
}
impl Route {
    pub fn waiting(&self) -> bool {
        self.start.is_some() && self.end.is_none()
    }
    pub fn active(&self) -> bool {
        !self.path.is_empty()
    }
    pub fn contains(&self, i: usize) -> bool {
        self.steps.get(i).is_some_and(Option::is_some)
    }
    pub fn edge(&self, a: usize, b: usize) -> bool {
        matches!((self.steps[a],self.steps[b]),(Some(x),Some(y)) if x.abs_diff(y)==1)
    }
    pub fn hidden_steps(&self, visible: &[bool]) -> usize {
        self.path
            .iter()
            .filter(|&&i| !visible.get(i).copied().unwrap_or(false))
            .count()
    }
    pub fn refresh(&mut self, g: &Arc<Graph>, shown: &[bool]) {
        if let (Some(a), Some(b)) = (self.start, self.end) {
            if self.last_visible == shown {
                return;
            }
            self.last_visible.clear();
            self.last_visible.extend_from_slice(shown);
            self.path = find(g, shown, a, b, self.policy, None);
            self.unavailable = false;
            self.failed = false;
            self.generation = self.generation.wrapping_add(1);
            self.job = None;
            if self.alternative && !self.path.is_empty() {
                let graph = g.clone();
                let shown = self.last_visible.clone();
                let path = self.path.clone();
                let policy = self.policy;
                let generation = self.generation;
                self.job = Some((
                    generation,
                    search::Job::new(move |cancel| {
                        // Any different simple path omits at least one edge of the shortest.
                        let mut best = Vec::new();
                        for pair in path.windows(2) {
                            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                break;
                            }
                            let alt = find(&graph, &shown, a, b, policy, Some((pair[0], pair[1])));
                            if !alt.is_empty() && (best.is_empty() || alt.len() < best.len()) {
                                best = alt;
                                if best.len() == path.len() {
                                    break;
                                }
                            }
                        }
                        best
                    }),
                ));
            }
            self.index_steps(g.nodes.len());
        }
    }
    fn index_steps(&mut self, n: usize) {
        self.steps = vec![None; n];
        for (step, &id) in self.path.iter().enumerate() {
            self.steps[id] = Some(step)
        }
    }
    pub fn poll(&mut self, ctx: &Context) -> bool {
        let Some((generation, job)) = &self.job else {
            return false;
        };
        let generation = *generation;
        match job.poll_status(ctx) {
            search::JobPoll::Pending => false,
            search::JobPoll::Canceled => {
                self.job = None;
                false
            }
            search::JobPoll::Failed => {
                self.job = None;
                if generation == self.generation {
                    self.failed = true;
                    self.alternative = false;
                }
                false
            }
            search::JobPoll::Completed(path) => {
                self.job = None;
                if generation != self.generation {
                    return false;
                }
                if path.is_empty() {
                    self.unavailable = true;
                    self.alternative = false;
                    return false;
                }
                self.path = path;
                self.index_steps(self.last_visible.len());
                true
            }
        }
    }
    pub fn rebind(&mut self, old: &Graph, g: &Graph) {
        let map = |i: usize| g.path_id(&old.nodes[i].path).filter(|&j| j < g.notes);
        self.start = self.start.and_then(map);
        self.end = self.end.and_then(map);
        self.generation = self.generation.wrapping_add(1);
        self.job = None;
        self.failed = false;
        self.path.clear();
        self.steps.clear();
        self.last_visible.clear();
        if self.start.is_none() {
            let generation = self.generation;
            *self = Self {
                generation,
                ..Self::default()
            };
        }
    }
}
impl App {
    pub(super) fn begin_route(&mut self, i: usize) {
        if i >= self.g.notes {
            return;
        }
        self.route = Route {
            start: Some(i),
            policy: self.ws.graph.policy,
            ..Default::default()
        };
        self.reader.expanded = false;
        self.filters.local = false;
        self.query.clear();
        self.dirty = true;
        self.fit = true;
        self.fly = None;
    }
    pub(super) fn finish_route(&mut self, j: usize) {
        if j >= self.g.notes || self.route.start == Some(j) {
            return;
        }
        self.route.end = Some(j);
        self.route.last_visible.clear();
        self.query.clear();
        self.dirty = true;
        self.fit = true;
        self.fly = None;
    }
    fn effective_route_visibility(&self) -> Vec<bool> {
        let base = if self.shown.len() == self.g.nodes.len() {
            &self.shown
        } else {
            &self.route.last_visible
        };
        let analysis = &self.graph_runtime.analysis;
        let progress = self.ws.graph.style.progress;
        base.iter()
            .enumerate()
            .map(|(i, &v)| {
                v && analysis.visible(i, progress)
                    && (!self.graph_runtime.isolate
                        || self.graph_runtime.selection.is_empty()
                        || self.graph_runtime.selection.contains(&i)
                        || self.g.nodes[i]
                            .neighbors()
                            .any(|j| self.graph_runtime.selection.contains(&j)))
            })
            .collect()
    }
    pub(super) fn route_bar(&mut self, ui: &mut Ui) {
        if self.drawing_other {
            return;
        }
        let Some(start) = self.route.start else {
            return;
        };
        let mut clear = false;
        let mut reveal_hidden = false;
        let mut chosen = None;
        let active = self.route.active();
        let waiting = self.route.waiting();
        let effective = if active {
            self.effective_route_visibility()
        } else {
            Vec::new()
        };
        let hidden_steps = if active {
            self.route.hidden_steps(&effective)
        } else {
            0
        };
        let step = self
            .selected
            .and_then(|i| self.route.steps.get(i).copied().flatten());
        let next = step.map_or(0, |i| i + 1);
        let stacked = ui.available_width() < 660.;
        surface(tokens().panel, 6)
            .outer_margin(Margin::symmetric(8, 5))
            .corner_radius(tokens().radius.min(9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(3., 4.);
                ui.horizontal(|ui| {
                    ui.add_space(5.);
                    glyph(ui, Icon::Link, tokens().lavender);
                    if ui.available_width() > 270. {
                        ui.label(
                            RichText::new("Path")
                                .font(semibold(LABEL))
                                .color(tokens().text),
                        );
                    }
                    if active && ui.available_width() > 208. {
                        let hops = self.route.path.len() - 1;
                        ui.add_space(3.);
                        ui.label(
                            RichText::new(format!(
                                "{hops} hop{}",
                                if hops == 1 { "" } else { "s" }
                            ))
                            .color(tokens().muted)
                            .size(META),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        clear = icon_button(ui, Icon::Close, "Clear path   Esc").clicked();
                        self.path_options(ui);
                        if active {
                            let room_for_position = ui.available_width() > 240.;
                            if icon_button(ui, Icon::Copy, "Copy path as wikilinks").clicked() {
                                ui.ctx().copy_text(
                                    self.route
                                        .path
                                        .iter()
                                        .map(|&i| format!("[[{}]]", self.g.nodes[i].path))
                                        .collect::<Vec<_>>()
                                        .join(" → "),
                                );
                            }
                            ui.separator();
                            let forward = if next == 0 {
                                "Read first note"
                            } else {
                                "Next step"
                            };
                            if ui
                                .add_enabled_ui(next < self.route.path.len(), |ui| {
                                    icon_button(ui, Icon::Forward, forward)
                                })
                                .inner
                                .clicked()
                            {
                                chosen = Some(self.route.path[next]);
                            }
                            if let Some(k) = step.filter(|_| room_for_position) {
                                ui.label(
                                    RichText::new(format!("{} / {}", k + 1, self.route.path.len()))
                                        .font(FontId::proportional(META))
                                        .color(tokens().secondary),
                                )
                                .on_hover_text("Current step");
                            }
                            if ui
                                .add_enabled_ui(step.is_some_and(|k| k > 0), |ui| {
                                    icon_button(ui, Icon::Back, "Previous step")
                                })
                                .inner
                                .clicked()
                            {
                                chosen = Some(self.route.path[next - 2]);
                            }
                        } else if waiting {
                            if icon_button(ui, Icon::Search, "Search for a destination").clicked() {
                                self.execute(Action::Search, ui.ctx());
                            }
                        } else if icon_button(ui, Icon::Refresh, "Try another destination")
                            .clicked()
                        {
                            self.begin_route(start);
                        }
                        if !stacked {
                            ui.separator();
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add_space(5.);
                                ui.separator();
                                ui.add_space(5.);
                                self.path_content(ui, start, &effective, &mut chosen);
                            });
                        }
                    });
                });
                if stacked {
                    ui.horizontal(|ui| self.path_content(ui, start, &effective, &mut chosen));
                }
                if active && hidden_steps > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{hidden_steps} {} hidden by Timeline or isolation.",
                                if hidden_steps == 1 { "step" } else { "steps" }
                            ))
                            .size(META)
                            .color(tokens().warning),
                        );
                        if ui_button_sized(ui, "Reveal steps", ButtonVariant::Secondary, CONTROL_SM)
                            .clicked()
                        {
                            reveal_hidden = true;
                        }
                    });
                }
                if self.route.job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.small("Finding an alternative…");
                    });
                } else if self.route.failed && active {
                    ui.colored_label(
                        tokens().error,
                        "Alternative path search failed. Showing the shortest path.",
                    );
                } else if self.route.unavailable && active {
                    ui.weak("No alternative found. Showing the shortest path.");
                }
            });
        if reveal_hidden {
            if self.ws.graph.style.mode == graph_tools::Mode::Timeline {
                self.ws.graph.style.progress = 1.;
                self.graph_runtime.playing = false;
            }
            self.graph_runtime.isolate = false;
            self.fit = true;
        }
        if clear {
            self.route = Route::default();
            self.dirty = true;
            self.fit = true;
        } else if let Some(i) = chosen {
            self.select(Some(i), false);
            self.ws.right = true;
            self.ws.inspector = 0;
            self.reader.links = false;
        }
    }

    fn path_options(&mut self, ui: &mut Ui) {
        let policy = &mut self.ws.graph.policy;
        let previous_alternative = self.route.alternative;
        let options = icon_button(ui, Icon::Filter, "Path options");
        if policy.directed || policy.hops > 0 || self.route.alternative {
            ui.painter().circle_filled(
                options.rect.right_top() + vec2(-4., 4.),
                2.5,
                tokens().lavender,
            );
        }
        ui_popup_menu(
            &options,
            Some(228.),
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui_menu_section(ui, "PATH OPTIONS");
                ui_menu_toggle(ui, "Follow link direction", &mut policy.directed);
                ui.add_enabled_ui(self.route.active(), |ui| {
                    ui_menu_toggle(ui, "Find an alternative", &mut self.route.alternative);
                });
                ui_menu_separator(ui);
                ui.horizontal(|ui| {
                    let label = ui.label("Maximum hops");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        squircle::squircle_panel(
                            ui,
                            tokens().input,
                            Stroke::new(1_f32, tokens().strong),
                            radius_sm(),
                            Margin::symmetric(6, 2),
                            |ui| {
                                ui.add(
                                    DragValue::new(&mut policy.hops)
                                        .range(0..=999)
                                        .custom_formatter(|v, _| {
                                            if v == 0. {
                                                "Unlimited".into()
                                            } else {
                                                format!("{v:.0}")
                                            }
                                        }),
                                )
                            },
                        )
                        .inner
                        .labelled_by(label.id)
                        .on_hover_text("Drag or type a number. Zero removes the limit.");
                    });
                });
                ui.small("Enter 0 for unlimited hops. Network filters still apply.");
            },
        );
        // A restored graph configuration or Reset can change the policy with the popup closed.
        if previous_alternative != self.route.alternative || *policy != self.route.policy {
            self.route.policy = *policy;
            self.route.last_visible.clear();
            self.dirty = true;
            self.fit = true;
        }
    }

    fn path_content(
        &self,
        ui: &mut Ui,
        start: usize,
        effective: &[bool],
        chosen: &mut Option<usize>,
    ) {
        if self.route.waiting() {
            ui.add(
                Label::new(
                    RichText::new(format!(
                        "Choose a destination from {}",
                        self.g.nodes[start].title
                    ))
                    .size(LABEL),
                )
                .truncate(),
            )
            .on_hover_text(&self.g.nodes[start].path);
            return;
        }
        if !self.route.active() {
            ui.add(
                Label::new(
                    RichText::new("No path under these filters.")
                        .size(LABEL)
                        .color(tokens().warning),
                )
                .wrap(),
            );
            return;
        }
        let width = ui.available_width();
        let path = &self.route.path;
        let share = width / path.len() as f32;
        // Fit a short path as a unit. Longer paths keep readable names and scroll.
        let max_width = if share >= 112. {
            (share - 58.).min(224.)
        } else {
            (width - 44.).clamp(86., 180.)
        };
        let follow_id = ui.id().with("visible-route-step");
        let selected = self.selected.filter(|&i| self.route.contains(i));
        let reveal = ui.data_mut(|d| {
            let old = d.get_temp::<Option<usize>>(follow_id);
            if old == Some(selected) {
                false
            } else {
                d.insert_temp(follow_id, selected);
                true
            }
        });
        ScrollArea::horizontal()
            .id_salt("route-path")
            .max_width(width)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (k, &i) in path.iter().enumerate() {
                        if k > 0 {
                            let prev = path[k - 1];
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(20., CONTROL), Sense::hover());
                            let stroke = Stroke::new(1.25_f32, tokens().muted);
                            let line = vec2(rect.width(), 0.);
                            if self.g.occurrences.contains_key(&(prev, i)) {
                                ui.painter().arrow(rect.left_center(), line, stroke);
                            }
                            if self.g.occurrences.contains_key(&(i, prev)) {
                                ui.painter().arrow(rect.right_center(), -line, stroke);
                            }
                        }
                        let n = &self.g.nodes[i];
                        let current = selected == Some(i);
                        let step_hidden = !effective.get(i).copied().unwrap_or(true);
                        let ink = if current {
                            tokens().text
                        } else if step_hidden {
                            tokens().muted
                        } else {
                            tokens().secondary
                        };
                        let mut job = text::LayoutJob::simple_singleline(
                            n.title.clone(),
                            if current {
                                medium(LABEL)
                            } else {
                                FontId::proportional(LABEL)
                            },
                            ink,
                        );
                        job.wrap.max_rows = 1;
                        job.wrap.max_width = max_width;
                        job.wrap.break_anywhere = true;
                        let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
                        let (rect, r) = ui.allocate_exact_size(
                            vec2(text.size().x + 32., CONTROL),
                            Sense::click(),
                        );
                        row_fill(ui, &r, current);
                        let dot = rect.left_center() + vec2(11., 0.);
                        if current {
                            ui.painter()
                                .circle_stroke(dot, 6., Stroke::new(1_f32, n.color()));
                        }
                        ui.painter().circle_filled(dot, 3., n.color());
                        ui.painter().galley(
                            rect.left_center() + vec2(23., -text.size().y * 0.5),
                            text,
                            ink,
                        );
                        r.widget_info(|| {
                            WidgetInfo::selected(
                                WidgetType::SelectableLabel,
                                ui.is_enabled(),
                                current,
                                &n.title,
                            )
                        });
                        if current && reveal {
                            r.scroll_to_me(Some(Align::Center));
                        }
                        let tip = if step_hidden {
                            format!("{}\nHidden by active Timeline or isolation", n.path)
                        } else {
                            n.path.clone()
                        };
                        if r.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            *chosen = Some(i);
                        }
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{scan, File};
    fn graph(notes: &[(&str, &str)]) -> Graph {
        let files = notes
            .iter()
            .map(|(p, s)| {
                (
                    p.to_string(),
                    File {
                        stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                        data: Some(scan(s)),
                    },
                )
            })
            .collect();
        Graph::build(&files)
    }
    #[test]
    fn path_bar_honors_restored_limits_with_options_closed() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g = Arc::new(graph(&[
            ("First.md", "[[Middle]]"),
            ("Middle.md", "[[Third]]"),
            ("Third.md", ""),
        ]));
        let visible = [true; 3];
        app.begin_route(0);
        app.finish_route(2);
        app.route.refresh(&app.g, &visible);
        assert_eq!(app.route.path, [0, 1, 2]);
        let draw = |app: &mut App, width: f32| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 300.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(eframe::egui::Frame::NONE)
                        .show(ctx, |ui| {
                            app.route_bar(ui);
                            assert!(ui.min_rect().width() <= width + 1., "{:?}", ui.min_rect());
                        });
                },
            );
        };
        draw(&mut app, 240.);
        app.ws.graph.policy.hops = 1;
        draw(&mut app, 900.);
        app.route.refresh(&app.g, &visible);
        assert!(!app.route.active());
        app.ws.graph.policy.hops = 0;
        draw(&mut app, 240.);
        app.route.refresh(&app.g, &visible);
        assert_eq!(app.route.path, [0, 1, 2]);
    }

    #[test]
    fn directed_hop_limits_and_alternatives() {
        let g = graph(&[
            ("A.md", "[[B]][[C]]"),
            ("B.md", "[[D]]"),
            ("C.md", "[[D]]"),
            ("D.md", ""),
        ]);
        let p = Policy {
            directed: true,
            hops: 2,
        };
        assert_eq!(find(&g, &[true; 4], 0, 3, p, None), [0, 1, 3]);
        assert_eq!(find(&g, &[true; 4], 0, 3, p, Some((0, 1))), [0, 2, 3]);
        assert!(find(&g, &[true; 4], 3, 0, p, None).is_empty());
        assert!(find(&g, &[true; 4], 0, 3, Policy { hops: 1, ..p }, None).is_empty());
    }
    #[test]
    fn shortest_route_respects_filters_and_never_uses_ghosts() {
        let g = graph(&[
            ("A.md", "[[B]] [[Missing]]"),
            ("B.md", "[[C]]"),
            ("C.md", "[[D]]"),
            ("D.md", "[[Missing]]"),
            ("E.md", "[[A]] [[D]]"),
        ]);
        let mut visible = vec![true; g.nodes.len()];
        assert_eq!(shortest(&g, &visible, 0, 3), [0, 4, 3]);
        visible[4] = false;
        assert_eq!(shortest(&g, &visible, 3, 0), [3, 2, 1, 0]);
        visible[1] = false;
        assert!(shortest(&g, &visible, 3, 0).is_empty());
    }
    #[test]
    fn alternative_is_applied_only_to_its_own_snapshot() {
        let g = Arc::new(graph(&[
            ("A.md", "[[B]][[C]]"),
            ("B.md", "[[D]]"),
            ("C.md", "[[D]]"),
            ("D.md", ""),
        ]));
        let ctx = Context::default();
        let mut route = Route {
            start: Some(0),
            end: Some(3),
            alternative: true,
            ..Default::default()
        };
        route.refresh(&g, &[true; 4]);
        assert_eq!(route.path, [0, 1, 3]);
        let start = std::time::Instant::now();
        while route.job.is_some() {
            route.poll(&ctx);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(route.path, [0, 2, 3]);
        route.refresh(&g, &[true, false, true, true]);
        route.rebind(&g, &graph(&[("A.md", "")]));
        assert!(!route.poll(&ctx));
        assert!(!route.active());
    }
    #[test]
    fn reload_rebinds_by_path_and_invalidates_missing_endpoint() {
        let old = graph(&[("B.md", "[[C]]"), ("C.md", "")]);
        let next = Arc::new(graph(&[("A.md", ""), ("B.md", "[[C]]"), ("C.md", "")]));
        let mut route = Route {
            start: Some(0),
            end: Some(1),
            ..Default::default()
        };
        route.rebind(&old, &next);
        route.refresh(&next, &[true; 3]);
        assert!(route.edge(1, 2));
        route.rebind(&next, &graph(&[("B.md", "")]));
        assert!(route.waiting() && !route.active())
    }

    #[test]
    fn hidden_route_steps_are_disclosed_and_revealed() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g = Arc::new(graph(&[("A.md", "[[B]]"), ("B.md", "[[C]]"), ("C.md", "")]));
        app.shown = vec![true; 3];
        app.begin_route(0);
        app.finish_route(2);
        app.route.refresh(&app.g, &app.shown);
        assert_eq!(app.route.path, [0, 1, 2]);
        assert_eq!(app.route.hidden_steps(&[true, false, true]), 1);

        // Isolating node 0 hides node 2 (not adjacent to 0).
        app.graph_runtime.selection.insert(0);
        app.graph_runtime.isolate = true;
        let effective = app.effective_route_visibility();
        assert_eq!(app.route.hidden_steps(&effective), 1);

        // Render route_bar and verify the disclosure and Reveal steps button appear.
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(900., 300.));
        let output = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.route_bar(ui));
            },
        );
        let reveal_pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Reveal steps" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Reveal steps button must be shown when steps are hidden");
        assert!(output.shapes.iter().any(|s| matches!(
            &s.shape,
            Shape::Text(t) if t.galley.text().contains("1 step hidden")
        )));

        // Clicking Reveal steps clears isolation and makes all route steps visible.
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(reveal_pos)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos: reveal_pos,
                    button: PointerButton::Primary,
                    pressed,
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
                    CentralPanel::default().show(ctx, |ui| app.route_bar(ui));
                },
            );
        }
        assert!(!app.graph_runtime.isolate);
        assert_eq!(app.route.hidden_steps(&app.effective_route_visibility()), 0);
    }

    #[test]
    fn alternative_worker_failure_sets_failed_distinctly_from_unavailable() {
        let ctx = Context::default();
        let mut route = Route {
            start: Some(0),
            end: Some(2),
            path: vec![0, 1, 2],
            alternative: true,
            generation: 5,
            job: Some((5, search::Job::new(|_| panic!("route worker failed")))),
            ..Default::default()
        };
        let start = std::time::Instant::now();
        while route.job.is_some() {
            assert!(!route.poll(&ctx));
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert!(route.failed);
        assert!(!route.unavailable);
        assert!(!route.alternative);
    }
}
