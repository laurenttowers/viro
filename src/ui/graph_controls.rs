use super::*;
use crate::graph::color;
use eframe::egui::collapsing_header::CollapsingState;

pub(super) fn section(ui: &mut Ui, title: &str, icon: Icon, body: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("graph", title));
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 29.), Sense::click());
    if response.clicked() {
        state.toggle(ui);
    }
    row_fill(ui, &response, false);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    let active = state.is_open();
    draw_icon(
        ui,
        rect.left_center() + vec2(14., 0.),
        icon,
        if active {
            tokens().lavender
        } else {
            tokens().muted
        },
    );
    ui.painter().text(
        rect.left_center() + vec2(32., 0.),
        Align2::LEFT_CENTER,
        title,
        medium(13.),
        if active {
            tokens().text
        } else {
            tokens().secondary
        },
    );
    draw_icon(
        ui,
        rect.right_center() - vec2(14., 0.),
        if active {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        tokens().muted,
    );
    response.on_hover_cursor(CursorIcon::PointingHand);
    state.show_body_unindented(ui, |ui| {
        squircle_panel(
            ui,
            tokens().panel,
            Stroke::new(1_f32, tokens().border),
            radius_md(),
            Margin::same(8),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.;
                body(ui);
            },
        );
    });
}

pub(super) fn domain(ui: &mut Ui, label: &str, enabled: &mut bool) -> bool {
    ui.horizontal(|ui| {
        let changed = ui_checkbox(ui, enabled, "").changed();
        let (dot, _) = ui.allocate_exact_size(vec2(8., 12.), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.5, color(label));
        let text = RichText::new(label).size(13.).color(if *enabled {
            tokens().text
        } else {
            tokens().muted
        });
        let r = ui
            .add(Label::new(text).truncate().sense(Sense::click()))
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label);
        if r.clicked() {
            *enabled ^= true;
            true
        } else {
            changed
        }
    })
    .inner
}

impl App {
    pub(super) fn preview(&self, ui: &mut Ui, i: usize) {
        let n = &self.g.nodes[i];
        ui.set_max_width(328.);
        ui.spacing_mut().item_spacing.y = 5.;
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(8., 12.), Sense::hover());
            ui.painter().circle_filled(dot.center(), 3.5, n.color());
            ui.add(
                Label::new(RichText::new(&n.domain).size(12.).color(tokens().secondary)).truncate(),
            );
        });
        ui.label(
            RichText::new(&n.title)
                .font(semibold(16.))
                .color(tokens().text),
        );
        ui.label(RichText::new(&n.path).size(12.).color(tokens().muted));
        if !n.info.preview.is_empty() {
            ui.add_space(3.);
            let mut summary = n.info.preview.chars();
            let mut excerpt: String = summary.by_ref().take(220).collect();
            if summary.next().is_some() {
                excerpt.push('…');
            }
            ui.label(RichText::new(excerpt).size(13.).color(tokens().secondary));
        }
        if !n.info.tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for tag in n.info.tags.iter().take(3) {
                    let mut text: String = tag.chars().take(24).collect();
                    if text.len() < tag.len() {
                        text.push('…');
                    }
                    badge(ui, &text, tokens().lavender);
                }
                if n.info.tags.len() > 3 {
                    ui.small(format!("+{}", n.info.tags.len() - 3));
                }
            });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            glyph(ui, Icon::Link, tokens().muted);
            ui.label(
                RichText::new(format!(
                    "{} incoming   ·   {} outgoing",
                    n.incoming.len(),
                    n.outgoing.len()
                ))
                .size(12.)
                .color(tokens().secondary),
            );
            if n.info.conflict.is_some() {
                badge(ui, "Conflict", tokens().warning);
            }
        });
    }

    pub(super) fn graph_filters(&mut self, ui: &mut Ui) {
        self.semantic_suggestions(ui);
        let filters = &mut self.filters;
        if filters.local {
            let depth = ui.label("Map depth");
            if ui_slider_usize(ui, &mut filters.depth, 1..=3, "")
                .labelled_by(depth.id)
                .changed()
            {
                self.dirty = true;
                self.fit = true;
            }
            ui.horizontal_wrapped(|ui| {
                badge(ui, "Incoming", tokens().info);
                badge(ui, "Outgoing", tokens().success);
                badge(ui, "Both", tokens().lavender);
            });
        }
        self.dirty |= filter_field(ui, &mut filters.tag, "Filter by #tag").changed();
        for d in &self.g.domains {
            let mut on = !filters.hidden.contains(d);
            if domain(ui, d, &mut on) {
                if on {
                    filters.hidden.remove(d);
                } else {
                    filters.hidden.insert(d.clone());
                }
                self.dirty = true;
            }
        }
        ui.separator();
        self.dirty |= ui_toggle(ui, &mut filters.attachments, "Attachments").changed();
        self.dirty |= ui_toggle(ui, &mut filters.ghosts, "Unresolved links").changed();
        self.dirty |= ui_toggle(ui, &mut filters.orphans, "Orphan notes").changed();
        let max = self
            .g
            .nodes
            .iter()
            .map(|n| n.degree())
            .max()
            .unwrap_or(1)
            .max(1);
        let caption = ui.label(
            RichText::new("Minimum links")
                .size(META)
                .color(tokens().secondary),
        );
        self.dirty |= ui_slider_usize_log(ui, &mut filters.min, 0..=max, "")
            .labelled_by(caption.id)
            .changed();
    }

    pub(super) fn graph_physics(&mut self, ui: &mut Ui) {
        let caption = ui.label(
            RichText::new("Repulsion")
                .size(META)
                .color(tokens().secondary),
        );
        ui_slider_f32(ui, &mut self.forces.repel, 0.1..=100., "").labelled_by(caption.id);
        let caption = ui.label(
            RichText::new("Distance")
                .size(META)
                .color(tokens().secondary),
        );
        ui_slider_f32(ui, &mut self.forces.distance, 5.0..=300., "").labelled_by(caption.id);
        let caption = ui.label(
            RichText::new("Link strength")
                .size(META)
                .color(tokens().secondary),
        );
        ui_slider_f32(ui, &mut self.forces.strength, 0.0..=0.2, "").labelled_by(caption.id);
        let caption = ui.label(
            RichText::new("Center force")
                .size(META)
                .color(tokens().secondary),
        );
        ui_slider_f32(ui, &mut self.forces.center, 0.0..=0.1, "").labelled_by(caption.id);
        ui.horizontal_wrapped(|ui| {
            if ui_button(ui, "Reheat", ButtonVariant::Secondary).clicked() {
                self.frozen = false;
                self.send(Cmd::Heat);
            }
            if ui_button(
                ui,
                if self.frozen { "Resume" } else { "Freeze" },
                ButtonVariant::Ghost,
            )
            .clicked()
            {
                self.execute(Action::Freeze, ui.ctx());
            }
        });
    }
}

impl App {
    fn graph_scope(&mut self) {
        if self.selected.is_some() || self.filters.local {
            self.route = Default::default();
            self.filters.local ^= true;
            self.dirty = true;
            self.fit = true;
        }
    }

    fn zoom_graph(&mut self, zoom: f32) {
        self.fit = false;
        self.fly = None;
        self.graph_runtime.record_user_input();
        self.zoom = zoom.clamp(0.0001, 12.);
    }

    pub(super) fn graph_toolbar(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.height() < 44. || rect.width() < 52. {
            return;
        }
        let compact = rect.width() < 202.;
        let show_zoom = rect.width() >= 260.;
        let width = if compact {
            34.
        } else if show_zoom {
            226.
        } else {
            174.
        };
        let bottom = rect.bottom() - if rect.height() > 96. { 16. } else { 4. };
        let bounds = Rect::from_center_size(pos2(rect.center().x, bottom - 17.), vec2(width, 34.));
        paint_squircle_elevated(
            ui.painter(),
            bounds,
            radius_md(),
            tokens().elevated,
            Stroke::new(1_f32, tokens().border),
        );
        ui.interact(bounds, ui.id().with("graph-bar"), Sense::click_and_drag());
        let mut row = ui.new_child(
            UiBuilder::new()
                .id_salt("graph-tools")
                .max_rect(bounds.shrink(4.))
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 2.;
        let can_focus = self.filters.local || self.selected.is_some();
        let scope = if self.filters.local {
            "Show network"
        } else {
            "Show map"
        };
        let playback = if self.frozen {
            "Resume simulation"
        } else {
            "Freeze simulation"
        };
        if !compact {
            if icon_button(&mut row, Icon::Minus, "Zoom out   −").clicked() {
                self.zoom_graph(self.zoom / 1.25);
            }
            if show_zoom {
                let (label, r) = row.allocate_exact_size(vec2(50., 26.), Sense::click());
                paint_squircle_filled(row.painter(), label, radius_sm(), tokens().input);
                r.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, row.is_enabled(), "Reset zoom to 100%")
                });
                row_fill(&row, &r, false);
                row.painter().text(
                    label.center(),
                    Align2::CENTER_CENTER,
                    if self.zoom < 0.01 {
                        format!("{:.1}%", self.zoom * 100.)
                    } else {
                        format!("{:.0}%", self.zoom * 100.)
                    },
                    medium(12.),
                    tokens().secondary,
                );
                if r.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Reset to 100%")
                    .clicked()
                {
                    self.zoom_graph(1.);
                }
            }
            if icon_button(&mut row, Icon::Plus, "Zoom in   +").clicked() {
                self.zoom_graph(self.zoom * 1.25);
            }
            if icon_button(&mut row, Icon::Fit, "Fit network   F").clicked() {
                self.fit = true;
            }
            if icon_button(
                &mut row,
                if self.frozen { Icon::Play } else { Icon::Pause },
                &format!("{playback}   Space"),
            )
            .clicked()
            {
                self.execute(Action::Freeze, ui.ctx());
            }
            let toggle = row
                .add_enabled_ui(can_focus, |ui| {
                    icon_button(
                        ui,
                        if self.filters.local {
                            Icon::Layers
                        } else {
                            Icon::Graph
                        },
                        &format!("{scope}   L"),
                    )
                })
                .inner;
            if toggle
                .on_disabled_hover_text("Select a node for a map")
                .clicked()
            {
                self.graph_scope();
            }
        }
        icon_menu(&mut row, Icon::More, "Network options", |ui| {
            ui.set_width(240.);
            if compact {
                for (icon, title, zoom) in [
                    (Icon::Plus, "Zoom in", self.zoom * 1.25),
                    (Icon::Minus, "Zoom out", self.zoom / 1.25),
                ] {
                    if ui_menu_item(ui, Some(icon), title, "", false, true).clicked() {
                        self.zoom_graph(zoom);
                    }
                }
                if ui_menu_item(ui, Some(Icon::Fit), "Fit network", "F", false, true).clicked() {
                    self.fit = true;
                }
                if ui_menu_item(
                    ui,
                    Some(if self.frozen { Icon::Play } else { Icon::Pause }),
                    playback,
                    self.ws.keys.binding(Action::Freeze),
                    false,
                    true,
                )
                .clicked()
                {
                    self.execute(Action::Freeze, ui.ctx());
                }
                if ui_menu_item(ui, Some(Icon::Graph), scope, "L", false, can_focus).clicked() {
                    self.graph_scope();
                }
                ui_menu_separator(ui);
            }
            if ui_menu_item(
                ui,
                Some(Icon::Settings),
                "Network controls",
                self.ws.keys.binding(Action::GraphSettings),
                false,
                true,
            )
            .clicked()
            {
                self.execute(Action::GraphSettings, ui.ctx());
                self.nav_popup = true;
            }
            if ui_menu_item(
                ui,
                Some(Icon::Refresh),
                "Reset node positions",
                "",
                false,
                true,
            )
            .on_hover_text("Also on right-click in empty network space")
            .clicked()
            {
                self.reset_positions();
            }
        });
    }
}
