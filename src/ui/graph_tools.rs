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
pub(super) struct Runtime {
    pub pane: usize,
    pub selection: std::collections::BTreeSet<usize>,
    pub history: Vec<usize>,
    pub isolate: bool,
    pub cameras: [Option<(Vec2, f32, bool)>; 8],
    pub tick: Option<u64>,
    pub analysis: analysis::Analysis,
    pub playing: bool,
    pub menu: Option<Menu>,
    pub emphasis: [Option<usize>; 8],
}

impl App {
    pub(super) fn graph_controls(&mut self, ui: &mut Ui) {
        use graph_controls::{section, slider};
        let original = self.forces;
        section(ui, "Compare", Icon::Graph, |ui| {
            ui.small("Ctrl+click two nodes or add the current selection. Counts use actual links in either direction.");
            if let Some(i) = self.selected {
                if ui.button("Add selected").clicked() {
                    self.graph_runtime.selection.insert(i);
                }
            }
            if ui.button("Previous node").clicked() {
                if let Some(i) = self.graph_runtime.history.pop() {
                    self.select(Some(i), true)
                }
            }
            let s = &mut self.graph_runtime.selection;
            if s.len() == 2 {
                let a = s.first().copied().unwrap_or_default();
                let b = s.last().copied().unwrap_or_default();
                let an = &self.g.nodes[a];
                let bn = &self.g.nodes[b];
                let (left, shared, right) = compare(&self.g, a, b);
                ui.label(format!("{} only · {left}", an.title));
                ui.label(format!("Shared · {shared}"));
                ui.label(format!("{} only · {right}", bn.title));
            } else {
                ui.label(format!("{} selected", s.len()));
            }
            if !s.is_empty() {
                ui.checkbox(&mut self.graph_runtime.isolate, "Isolate neighborhoods");
                if ui.button("Clear selection").clicked() {
                    s.clear();
                    self.graph_runtime.isolate = false;
                }
            }
        });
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
                        ui.horizontal(|ui| {
                            ui.color_edit_button_srgb(rgb);
                            ui.add(
                                TextEdit::singleline(query)
                                    .desired_width((ui.available_width() - 36.).max(50.)),
                            );
                            if icon_button(ui, Icon::Close, "Remove group").clicked() {
                                remove = Some(k)
                            }
                        });
                    }
                    if let Some(k) = remove {
                        style.groups.remove(k);
                    }
                    if ui.button("Add group").clicked() {
                        style.groups.push((String::new(), [47, 238, 159]));
                    }
                });

                section(ui, "Display", Icon::Eye, |ui| {
                    slider(
                        ui,
                        "Node outline",
                        Slider::new(&mut style.outline, 0.0..=4.),
                    );
                    ui.checkbox(&mut style.arrows, "Directional arrows");
                    ui.checkbox(&mut style.simplify_motion, "Simplify dense links in motion").on_hover_text(
                        "Preview a sample of links when moving a large network. Focused links stay visible. Resting views always draw all visible links."
                    );
                    ui.checkbox(&mut style.tags, "Tag nodes")
                        .on_hover_text("Shows tag associations separately from Markdown links");
                    slider(ui, "Node size", Slider::new(&mut style.radius, 0.2..=3.));
                    slider(ui, "Edge width", Slider::new(&mut style.width, 0.2..=4.));
                    slider(
                        ui,
                        "Edge opacity",
                        Slider::new(&mut style.opacity, 0.0..=6.),
                    );
                    slider(
                        ui,
                        "Show labels above zoom",
                        Slider::new(&mut style.threshold, 0.0..=12.),
                    );
                    slider(ui, "Label size", Slider::new(&mut style.font, 8.0..=24.));
                });
            }
            section(ui, "Physics", Icon::Activity, |ui| self.graph_physics(ui));
            let style = &mut self.ws.graph.style;
            let runtime = &mut self.graph_runtime;
            section(ui, "Lenses", Icon::Graph, |ui| {
                let before = style.mode;
                ComboBox::from_id_salt("graph lens")
                    .width(ui.available_width().min(280.))
                    .selected_text(format!("{before:?}"))
                    .show_ui(ui, |ui| {
                        for m in [
                            Mode::Links,
                            Mode::Domains,
                            Mode::Communities,
                            Mode::Bridges,
                            Mode::Timeline,
                        ] {
                            ui.selectable_value(&mut style.mode, m, format!("{m:?}"));
                        }
                    });
                if style.mode != before {
                    self.fit = true;
                    runtime.playing = false;
                }
                match style.mode {
                    Mode::Timeline => {
                        ui.small(
                            "Creation order. Missing dates use modification time as an estimate.",
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .small_button(if runtime.playing { "Pause" } else { "Play" })
                                .clicked()
                            {
                                if style.progress >= 1. {
                                    style.progress = 0.;
                                }
                                runtime.playing = !runtime.playing;
                            }
                            ui.spacing_mut().slider_width = ui.available_width().max(36.);
                            ui.add(Slider::new(&mut style.progress, 0.0..=1.).show_value(false));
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
                        if ui.button("Focus").clicked() {
                            self.filters.local = true;
                            self.filters.depth = 1;
                            self.route = Default::default();
                            self.fit = true;
                            self.dirty = true;
                        }
                        if ui
                            .add_enabled(
                                self.filters.local && self.filters.depth < 3,
                                Button::new("+1 hop"),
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
        for camera in self.graph_runtime.cameras.iter_mut().flatten() {
            camera.2 = true;
        }
    }
    /// Context menu for a secondary click on empty graph space.
    pub(super) fn graph_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(200.);
        if ui
            .button("Reset node positions")
            .on_hover_text("Unpin every node and restart the layout from its default positions")
            .clicked()
        {
            self.reset_positions();
            ui.close();
        }
        ui.separator();
        if ui.button("Fit network").clicked() {
            self.fit = true;
            ui.close();
        }
        if ui.button("Reheat").clicked() {
            self.frozen = false;
            self.send(Cmd::Heat);
            ui.close();
        }
        if ui
            .button(if self.frozen { "Resume" } else { "Freeze" })
            .clicked()
        {
            self.execute(Action::Freeze, ui.ctx());
            ui.close();
        }
        ui.separator();
        if ui
            .button("Reset filters & physics")
            .on_hover_text("Restore default filters, display, lens and forces")
            .clicked()
        {
            self.reset_graph();
            ui.close();
        }
    }
}

fn compare(g: &Graph, a: usize, b: usize) -> (usize, usize, usize) {
    let neighbors = |i: usize| {
        g.nodes[i]
            .neighbors()
            .collect::<std::collections::BTreeSet<_>>()
    };
    let left = neighbors(a);
    let right = neighbors(b);
    let shared = left.intersection(&right).count();
    (left.len() - shared, shared, right.len() - shared)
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
        let g = Graph::build(&files);
        assert_eq!(compare(&g, 0, 3), (1, 1, 0));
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
}
