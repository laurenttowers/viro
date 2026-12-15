mod analysis;

use super::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    pub style: Style,
    pub policy: route::Policy,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Style {
    pub arrows: bool,
    pub simplify_motion: bool,
    pub radius: f32,
    pub width: f32,
    pub opacity: f32,
    pub threshold: f32,
    pub font: f32,
    pub tags: bool,
    pub outline: f32,
    pub mode: Mode,
    pub progress: f32,
    groups: Vec<(String, [u8; 3])>,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    #[default]
    Links,
    Domains,
    Communities,
    Bridges,
    Timeline,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            arrows: false,
            simplify_motion: true,
            radius: 1.,
            width: 1.,
            opacity: 1.,
            threshold: 1.4,
            font: 11.,
            tags: false,
            outline: 0.,
            mode: Mode::Links,
            progress: 1.,
            groups: vec![],
        }
    }
}

/// What a secondary click on the graph canvas opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Node(usize),
    Canvas,
}
#[derive(Default)]
pub(super) struct CanvasScratch {
    pub visible: Vec<bool>,
    pub pos: Vec<Vec2>,
    pub screen: Vec<Pos2>,
    pub lit: Vec<bool>,
    pub labels: Vec<(bool, bool, bool, usize, usize)>,
    pub occupied: Vec<Rect>,
    pub instances: Vec<[f32; 7]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingFit {
    pub graph_epoch: u64,
    pub mode: Mode,
    pub input_epoch: u64,
}

#[derive(Default)]
pub(super) struct Runtime {
    pub pane: usize,
    pub selection: std::collections::BTreeSet<usize>,
    comparison: Comparison,
    pub history: Vec<usize>,
    pub isolate: bool,
    pub cameras: [Option<(Vec2, f32, bool)>; 8],
    pub tick: Option<u64>,
    pub analysis: analysis::Analysis,
    pub playing: bool,
    pub menu: Option<Menu>,
    pub emphasis: [Option<usize>; 8],
    pub scratch: CanvasScratch,
    pub gpu_slots: [gpu::SlotCache; 8],
    pub graph_epoch: u64,
    pub input_epoch: u64,
    pub pending_fit: Option<PendingFit>,
}

impl Runtime {
    pub(super) fn note_graph_changed(&mut self) {
        self.graph_epoch = self.graph_epoch.wrapping_add(1);
        self.pending_fit = None;
    }
    pub(super) fn record_user_input(&mut self) {
        self.input_epoch = self.input_epoch.wrapping_add(1);
        self.pending_fit = None;
    }
    pub(super) fn arm_lens_fit(&mut self, mode: Mode) {
        self.pending_fit = (mode == Mode::Communities).then_some(PendingFit {
            graph_epoch: self.graph_epoch,
            mode,
            input_epoch: self.input_epoch,
        });
    }
    pub(super) fn take_ready_fit(&mut self, mode: Mode) -> bool {
        let ready = self.pending_fit.is_some_and(|token| {
            token.graph_epoch == self.graph_epoch
                && token.mode == mode
                && token.input_epoch == self.input_epoch
        });
        if ready {
            self.pending_fit = None;
        }
        ready
    }
}

impl App {
    pub(super) fn graph_controls(&mut self, ui: &mut Ui) {
        use graph_controls::section;
        let slider = |ui: &mut Ui,
                      label: &str,
                      value: &mut f32,
                      range: std::ops::RangeInclusive<f32>,
                      suffix: &str| {
            let caption = ui.label(RichText::new(label).size(META).color(tokens().secondary));
            ui_slider_f32(ui, value, range, suffix)
                .labelled_by(caption.id)
                .changed()
        };
        let original = self.forces;
        let mut picked = None;
        section(ui, "Compare", Icon::Graph, |ui| {
            ui.small("Ctrl+click two nodes or add the current selection. Counts use actual links in either direction.");
            ui.horizontal_wrapped(|ui| {
                if let Some(i) = self.selected {
                    if ui_button_sized(ui, "Add selected", ButtonVariant::Secondary, CONTROL_SM)
                        .clicked()
                    {
                        self.graph_runtime.selection.insert(i);
                    }
                }
                if ui_button_sized(ui, "Previous node", ButtonVariant::Ghost, CONTROL_SM).clicked()
                {
                    if let Some(i) = self.graph_runtime.history.pop() {
                        self.select(Some(i), true)
                    }
                }
            });
            let s = &mut self.graph_runtime.selection;
            if s.len() == 2 {
                let a = s.first().copied().unwrap_or_default();
                let b = s.last().copied().unwrap_or_default();
                picked = self.graph_runtime.comparison.show(ui, &self.g, [a, b]);
            } else {
                self.graph_runtime.comparison = Comparison::default();
                ui.label(format!("{} selected", s.len()));
            }
            if !s.is_empty() {
                ui_toggle(ui, &mut self.graph_runtime.isolate, "Isolate neighborhoods");
                if ui_button_sized(ui, "Clear selection", ButtonVariant::Ghost, CONTROL_SM)
                    .clicked()
                {
                    s.clear();
                    self.graph_runtime.comparison = Comparison::default();
                    self.graph_runtime.isolate = false;
                }
            }
        });
        if let Some((id, mark)) = picked {
            self.open_note(id, mark, commands::open_mode(ui.ctx()));
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            section(ui, "Filters", Icon::Filter, |ui| self.graph_filters(ui));
            {
                let style = &mut self.ws.graph.style;
                let runtime = &self.graph_runtime;
                section(ui, "Groups", Icon::Layers, |ui| {
                    ui.small("Enter a search query per group. The first match wins.");
                    if let Some(message) = runtime.analysis.error() {
                        ui.colored_label(tokens().warning, message);
                    }
                    let mut remove = None;
                    for (k, (query, rgb)) in style.groups.iter_mut().enumerate() {
                        ui.push_id(k, |ui| {
                            ui.horizontal(|ui| {
                                ui_color_swatch(ui, rgb);
                                let input_w = (ui.available_width() - CONTROL - 8.).max(60.);
                                ui_text_input(ui, query, "tag:#topic or path:Folder", Some(input_w));
                                if icon_button(ui, Icon::Close, "Remove group").clicked() {
                                    remove = Some(k)
                                }
                            });
                        });
                    }
                    if let Some(k) = remove {
                        style.groups.remove(k);
                    }
                    if ui_icon_text_button(ui, Icon::Plus, "Add group", ButtonVariant::Secondary)
                        .clicked()
                    {
                        style.groups.push((String::new(), [47, 238, 159]));
                    }
                });

                section(ui, "Display", Icon::Eye, |ui| {
                    slider(ui, "Node outline", &mut style.outline, 0.0..=4., " px");
                    ui_toggle(ui, &mut style.arrows, "Directional arrows");
                    ui_toggle(ui, &mut style.simplify_motion, "Simplify dense links in motion")
                        .on_hover_text(
                            "Preview a sample of links when moving a large network. Focused links stay visible. Resting views always draw all visible links.",
                        );
                    ui_toggle(ui, &mut style.tags, "Tag nodes")
                        .on_hover_text("Shows tag associations separately from Markdown links");
                    slider(ui, "Node size", &mut style.radius, 0.2..=3., "×");
                    slider(ui, "Edge width", &mut style.width, 0.2..=4., " px");
                    slider(ui, "Edge opacity", &mut style.opacity, 0.0..=6., "");
                    slider(
                        ui,
                        "Show labels above zoom",
                        &mut style.threshold,
                        0.0..=12.,
                        "",
                    );
                    slider(ui, "Label size", &mut style.font, 8.0..=24., " pt");
                });
            }
            section(ui, "Physics", Icon::Activity, |ui| self.graph_physics(ui));
            let style = &mut self.ws.graph.style;
            let runtime = &mut self.graph_runtime;
            section(ui, "Lenses", Icon::Graph, |ui| {
                let before = style.mode;
                let lens_label = match before {
                    Mode::Links => "Links",
                    Mode::Domains => "Domains",
                    Mode::Communities => "Communities",
                    Mode::Bridges => "Bridges",
                    Mode::Timeline => "Timeline",
                };
                ui_select(
                    ui,
                    "graph lens",
                    lens_label,
                    ui.available_width().min(280.),
                    &mut style.mode,
                    &[
                        (Mode::Links, "Links"),
                        (Mode::Domains, "Domains"),
                        (Mode::Communities, "Communities"),
                        (Mode::Bridges, "Bridges"),
                        (Mode::Timeline, "Timeline"),
                    ],
                );
                if style.mode != before {
                    runtime.record_user_input();
                    self.fit = true;
                    runtime.playing = false;
                    runtime.arm_lens_fit(style.mode);
                }
                match style.mode {
                    Mode::Timeline => {
                        ui.small(
                            "Creation order. Missing dates use modification time as an estimate.",
                        );
                        ui.horizontal(|ui| {
                            if ui_icon_text_button(
                                ui,
                                if runtime.playing {
                                    Icon::Pause
                                } else {
                                    Icon::Play
                                },
                                if runtime.playing { "Pause" } else { "Play" },
                                ButtonVariant::Secondary,
                            )
                            .clicked()
                            {
                                if style.progress >= 1. {
                                    style.progress = 0.;
                                }
                                runtime.playing = !runtime.playing;
                            }
                            ui_slider_f32(ui, &mut style.progress, 0.0..=1., "");
                        });
                        if let Some((stamp, approx)) =
                            runtime.analysis.current_stamp(style.progress)
                        {
                            ui.small(format!(
                                "{} {} UTC",
                                if approx { "Estimated ·" } else { "Created ·" },
                                collections::date(stamp)
                            ));
                        }
                    }
                    Mode::Bridges => {
                        ui.label(
                            "Gold nodes link across domains. Brighter gold spans more domains.",
                        );
                    }
                    Mode::Communities => {
                        ui.label(
                            "Colors group notes by link density. Only Markdown links contribute.",
                        );
                    }
                    _ => {}
                }
                if self.selected.is_some_and(|i| i < self.g.notes) {
                    ui.horizontal_wrapped(|ui| {
                        if ui_button_sized(ui, "Focus", ButtonVariant::Secondary, CONTROL_SM)
                            .clicked()
                        {
                            self.filters.local = true;
                            self.filters.depth = 1;
                            self.route = Default::default();
                            self.fit = true;
                            self.dirty = true;
                        }
                        if ui_button_enabled(
                            ui,
                            self.filters.local && self.filters.depth < 3,
                            "+1 hop",
                            ButtonVariant::Ghost,
                        )
                        .clicked()
                        {
                            self.filters.depth += 1;
                            self.fit = true;
                            self.dirty = true;
                        }
                    });
                }
            });
        });
        if self.forces != original {
            self.send(Cmd::Set(self.forces));
        }
    }
    /// Restore default filters, display style, lens and forces. Node positions are kept.
    pub(super) fn reset_graph(&mut self) {
        self.ws.graph.style = Style::default();
        self.ws.graph.policy = Default::default();
        self.forces = Default::default();
        self.send(Cmd::Set(self.forces));
        self.filters = Default::default();
        self.fit = true;
        self.dirty = true;
        self.graph_runtime.playing = false;
        self.graph_runtime.record_user_input();
    }
    /// Unpin every node, return all nodes to the initial layout, reheat and fit.
    pub(super) fn reset_positions(&mut self) {
        let count = self.frame.pos.len().min(self.g.nodes.len());
        self.frame.pos[..count].copy_from_slice(&layout::seeds(&self.g)[..count]);
        self.frame.pinned.fill(false);
        self.frame.active = true;
        self.send(Cmd::Reset);
        self.pins_dirty = true;
        self.drag = None;
        self.fly = None;
        self.frozen = false;
        self.fit = true;
        self.graph_runtime.record_user_input();
        for camera in self.graph_runtime.cameras.iter_mut().flatten() {
            camera.2 = true;
        }
    }
    /// Context menu for a secondary click on empty graph space.
    pub(super) fn graph_menu(&mut self, ui: &mut Ui) {
        if ui_menu_item(
            ui,
            Some(Icon::Refresh),
            "Reset node positions",
            "",
            false,
            true,
        )
        .on_hover_text("Unpin every node and restart the layout from its default positions")
        .clicked()
        {
            self.reset_positions();
            ui.close();
        }
        ui_menu_separator(ui);
        if ui_menu_item(ui, Some(Icon::Fit), "Fit network", "F", false, true).clicked() {
            self.fit = true;
            ui.close();
        }
        if ui_menu_item(ui, Some(Icon::Activity), "Reheat", "", false, true).clicked() {
            self.frozen = false;
            self.send(Cmd::Heat);
            ui.close();
        }
        if ui_menu_item(
            ui,
            Some(if self.frozen { Icon::Play } else { Icon::Pause }),
            if self.frozen { "Resume" } else { "Freeze" },
            "Space",
            false,
            true,
        )
        .clicked()
        {
            self.execute(Action::Freeze, ui.ctx());
            ui.close();
        }
        ui_menu_separator(ui);
        if ui_menu_item(
            ui,
            Some(Icon::Close),
            "Reset filters & physics",
            "",
            false,
            true,
        )
        .on_hover_text("Restore default filters, display, lens and forces")
        .clicked()
        {
            self.reset_graph();
            ui.close();
        }
    }
}

#[derive(Default)]
struct Comparison {
    graph: std::sync::Weak<Graph>,
    pair: [usize; 2],
    lists: [Vec<usize>; 3],
    expanded: Option<usize>,
}

impl Comparison {
    fn refresh(&mut self, g: &Arc<Graph>, pair: [usize; 2]) {
        let graph = Arc::downgrade(g);
        if self.pair == pair && self.graph.ptr_eq(&graph) {
            return;
        }
        let [left, right] = pair.map(|i| {
            g.nodes[i]
                .neighbors()
                .collect::<std::collections::BTreeSet<_>>()
        });
        self.graph = graph;
        self.pair = pair;
        self.expanded = None;
        self.lists = [
            left.difference(&right).copied().collect(),
            left.intersection(&right).copied().collect(),
            right.difference(&left).copied().collect(),
        ];
        for ids in &mut self.lists {
            ids.sort_unstable_by_key(|&i| (&g.nodes[i].search, i));
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        g: &Arc<Graph>,
        pair: [usize; 2],
    ) -> Option<(usize, Option<usize>)> {
        self.refresh(g, pair);
        let [a, b] = pair.map(|i| &g.nodes[i]);
        for (k, (label, path)) in [
            (format!("A only: {}", a.title), a.path.as_str()),
            ("Shared".to_owned(), "Adjacent to both nodes"),
            (format!("B only: {}", b.title), b.path.as_str()),
        ]
        .into_iter()
        .enumerate()
        {
            let open = self.expanded == Some(k);
            let icon = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            if context_row(ui, icon, &label, "", Some(self.lists[k].len()), open)
                .on_hover_text(path)
                .clicked()
            {
                self.expanded = (!open).then_some(k);
            }
        }
        let k = self.expanded?;
        let ids = &self.lists[k];
        if ids.is_empty() {
            ui.weak("No neighbors in this group.");
            return None;
        }
        let mut picked = None;
        ScrollArea::vertical()
            .id_salt(("compare", pair, k))
            .max_height(210.)
            .show_rows(ui, 42., ids.len(), |ui, range| {
                for &j in &ids[range] {
                    let n = &g.nodes[j];
                    let detail = format!(
                        "A: {}   B: {}   {}",
                        relation(g, pair[0], j),
                        relation(g, pair[1], j),
                        n.path
                    );
                    let action = if j < g.notes {
                        "Open note"
                    } else {
                        "Open first reference in A or B"
                    };
                    let icon = if n.kind == Kind::Ghost {
                        Icon::Warning
                    } else {
                        Icon::Link
                    };
                    if context_row(ui, icon, &n.title, &detail, None, false)
                        .on_hover_text(format!("{}\n{detail}\n{action}", n.title))
                        .clicked()
                    {
                        picked = destination(g, pair, j);
                    }
                }
            });
        picked
    }
}

fn relation(g: &Graph, origin: usize, peer: usize) -> &'static str {
    use crate::graph::PairDirection;
    if origin == peer && g.occurrences.contains_key(&(origin, peer)) {
        return "self";
    }
    match g.pair_direction(origin, peer) {
        PairDirection::Incoming => "in",
        PairDirection::Outgoing => "out",
        PairDirection::Both => "both",
        PairDirection::None => "-",
    }
}

fn destination(g: &Graph, pair: [usize; 2], j: usize) -> Option<(usize, Option<usize>)> {
    if j < g.notes {
        return Some((j, None));
    }
    pair.into_iter().find_map(|i| {
        let pos = *g.occurrences.get(&(i, j))?.first()?;
        Some((i, Some(pos)))
    })
}
#[cfg(test)]
mod tests {
    #[test]
    fn comparison_counts_only_real_unique_neighbors() {
        let files = [
            ("A.md", "[[B]] [[C]] [[B]]"),
            ("B.md", ""),
            ("C.md", ""),
            ("D.md", "[[B]]"),
        ]
        .into_iter()
        .map(|(p, s)| {
            (
                p.into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan(s)),
                },
            )
        })
        .collect();
        let g = Arc::new(Graph::build(&files));
        let mut c = Comparison::default();
        c.refresh(&g, [0, 3]);
        assert_eq!(c.lists, [vec![2], vec![1], vec![]]);
        c.expanded = Some(1);
        c.refresh(&g, [0, 3]);
        assert_eq!(c.expanded, Some(1));
        c.refresh(&g, [3, 0]);
        assert_eq!(c.lists, [vec![], vec![1], vec![2]]);
        assert_eq!(c.expanded, None);
        c.expanded = Some(1);
        c.refresh(&Arc::new(Graph::build(&files)), [3, 0]);
        assert_eq!(c.expanded, None);
    }

    #[test]
    fn comparison_preserves_directions_and_unresolved_source() {
        let files = [("A.md", "[[A]] [[B]] [[Missing]]"), ("B.md", "[[A]]")]
            .into_iter()
            .map(|(p, s)| {
                (
                    p.into(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(s)),
                    },
                )
            })
            .collect();
        let g = Graph::build(&files);
        assert_eq!(relation(&g, 0, 0), "self");
        assert_eq!(relation(&g, 0, 1), "both");
        assert_eq!(relation(&g, 0, 2), "out");
        assert_eq!(relation(&g, 2, 0), "in");
        assert_eq!(destination(&g, [0, 1], 1), Some((1, None)));
        assert_eq!(destination(&g, [0, 1], 2), Some((0, Some(12))));
    }
    use super::*;

    #[test]
    fn bookmarks_restore_graph_view_fields_and_ignore_removed_ones() {
        let mut options = Options::default();
        options.policy.directed = true;
        options.style.groups.push(("tag:rig".into(), [1, 2, 3]));
        let bookmark = options.clone();
        options.policy.directed = false;
        options.style.groups.clear();
        let mut restored: Options = serde_json::from_slice(
            br#"{"style":{"grid":true,"minimap":true,"background":[1,2,3],"mode":"Timeline"},
                "presets":{"Old":{"style":{},"filters":{},"forces":[1,2,3,4],"policy":{}}},
                "study":{"current":{"start":"A"}}}"#,
        )
        .unwrap();
        assert_eq!(restored.style.mode, Mode::Timeline);
        restored = bookmark;
        assert!(restored.policy.directed);
        assert_eq!(restored.style.groups[0].0, "tag:rig");
    }

    #[test]
    fn delayed_communities_fit_fires_once_unless_superseded_by_user_or_graph_change() {
        let mut runtime = Runtime::default();
        // Arming for non-Communities lens is a no-op.
        runtime.arm_lens_fit(Mode::Links);
        assert!(!runtime.take_ready_fit(Mode::Links));

        // Arming for Communities triggers auto-fit once on completion.
        runtime.arm_lens_fit(Mode::Communities);
        assert!(!runtime.take_ready_fit(Mode::Domains));
        assert!(runtime.take_ready_fit(Mode::Communities));
        // Second completion does not refit again.
        assert!(!runtime.take_ready_fit(Mode::Communities));

        // User camera/lens input before completion supersedes pending fit.
        runtime.arm_lens_fit(Mode::Communities);
        runtime.record_user_input();
        assert!(!runtime.take_ready_fit(Mode::Communities));

        // Graph reload before completion supersedes pending fit.
        runtime.arm_lens_fit(Mode::Communities);
        runtime.note_graph_changed();
        assert!(!runtime.take_ready_fit(Mode::Communities));
    }
}
