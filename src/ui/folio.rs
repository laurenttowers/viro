//! A directed, stable index beside the spatial force graph.
use super::*;
#[derive(Default)]
pub(super) struct Folio {
    pub active: bool,
    pub path: String,
    query: String,
    cached_graph: std::sync::Weak<Graph>,
    cached_path: String,
    sorted: [Vec<usize>; 2],
    filtered_query: String,
    filtered: [Vec<usize>; 2],
    filtered_valid: bool,
}

impl Folio {
    fn lists(&mut self, g: &Arc<Graph>, i: usize) -> &[Vec<usize>; 2] {
        let node = &g.nodes[i];
        let graph_matches = self.cached_graph.ptr_eq(&Arc::downgrade(g));
        if !graph_matches || self.cached_path != node.path {
            self.cached_graph = Arc::downgrade(g);
            self.cached_path.clone_from(&node.path);
            for (side, ids) in [&node.incoming, &node.outgoing].into_iter().enumerate() {
                self.sorted[side].clear();
                self.sorted[side].extend_from_slice(ids);
                self.sorted[side].sort_unstable_by_key(|&j| (&g.nodes[j].title, &g.nodes[j].path));
            }
            self.filtered_valid = false;
        }
        let q = self.query.to_lowercase();
        if q.is_empty() {
            return &self.sorted;
        }
        if !self.filtered_valid || self.filtered_query != q {
            self.filtered_query = q;
            for side in 0..2 {
                self.filtered[side].clear();
                self.filtered[side].extend(
                    self.sorted[side]
                        .iter()
                        .copied()
                        .filter(|&j| g.nodes[j].search.contains(&self.filtered_query)),
                );
            }
            self.filtered_valid = true;
        }
        &self.filtered
    }
}

impl App {
    pub(super) fn connections(&mut self) {
        if let Some(i) = self.selected.filter(|&i| i < self.g.notes) {
            let path = self.g.nodes[i].path.clone();
            self.show_graph(true);
            self.folio = Folio {
                path,
                active: true,
                ..Default::default()
            };
        }
    }
    pub(super) fn show_folio(&mut self, ui: &mut Ui) -> bool {
        let Some(i) = self.selected.filter(|&i| i < self.g.notes) else {
            return false;
        };
        if self.drawing_other || !self.filters.local {
            return false;
        }
        let g = self.g.clone();
        let node = &g.nodes[i];
        let mut reset_scroll = self.folio.path != node.path;
        if reset_scroll {
            self.folio.path.clone_from(&node.path);
            self.folio.query.clear();
        }
        let narrow = ui.available_width() < 520.;
        let pad = if narrow { SPACE_MD } else { SPACE_XL };
        ui.add_space(SPACE_SM);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_SM;
            ui.add_space(SPACE_SM);
            ui_segmented(
                ui,
                "folio-mode",
                &mut self.folio.active,
                &[(false, "Spatial map"), (true, "Link index")],
            );
            if self.folio.active && !narrow {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(SPACE_SM);
                    if ui
                        .add_enabled_ui(!self.folio.query.is_empty(), |ui| {
                            icon_button(ui, Icon::Close, "Clear filter")
                        })
                        .inner
                        .clicked()
                    {
                        self.folio.query.clear();
                        reset_scroll = true;
                    }
                    let width = ui.available_width().min(260.);
                    reset_scroll |=
                        ui_text_input(ui, &mut self.folio.query, "Filter connections", Some(width))
                            .changed();
                });
            }
        });
        if !self.folio.active {
            return false;
        }
        if narrow {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - CONTROL_SM - SPACE_MD).max(1.);
                reset_scroll |=
                    ui_text_input(ui, &mut self.folio.query, "Filter connections", Some(width))
                        .changed();
                if ui
                    .add_enabled_ui(!self.folio.query.is_empty(), |ui| {
                        icon_button(ui, Icon::Close, "Clear filter")
                    })
                    .inner
                    .clicked()
                {
                    self.folio.query.clear();
                    reset_scroll = true;
                }
            });
        }
        let mut open = None;
        let mut jump = None;
        ui.add_space(SPACE_SM);
        let extra = f32::from(tokens().font_delta).max(0.);
        let (hero, title_hit) =
            ui.allocate_exact_size(vec2(ui.available_width(), 60. + 3. * extra), Sense::click());
        row_fill(ui, &title_hit, false);
        title_hit.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled(),
                format!("Open {} ({})", node.title, node.path),
            )
        });
        let cut = hero.center().y + 5.;
        let title_box = hero.shrink2(vec2(pad, 0.));
        ellipsis(
            ui,
            title_box.with_max_y(cut),
            &node.title,
            semibold(24.),
            tokens().lavender,
            Align::Center,
        );
        ellipsis(
            ui,
            title_box.with_min_y(cut),
            &node.path,
            medium(12.5),
            tokens().secondary,
            Align::Center,
        );
        if title_hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("Open {}", node.path))
            .clicked()
        {
            open = Some(i);
        }
        let filtering = !self.folio.query.is_empty();
        let lists = self.folio.lists(&g, i);
        let [in_len, out_len] = [lists[0].len(), lists[1].len()];
        let count = if narrow {
            in_len + out_len
        } else {
            in_len.max(out_len)
        };
        let height = 52. + 3. * extra;
        let width = (ui.available_width() - 2. * pad).max(0.);
        let summary = |name: &str, shown: usize, total: usize| {
            if filtering {
                format!("{name}  {shown} of {total}")
            } else {
                format!("{name}  {total}")
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.add_space(pad);
            ui.label(
                RichText::new(summary("Backlinks", in_len, node.incoming.len()))
                    .font(medium(12.5))
                    .color(tokens().secondary),
            );
            if narrow {
                ui.add_space(SPACE_SM);
                ui.label(
                    RichText::new(summary("Outgoing", out_len, node.outgoing.len()))
                        .font(medium(12.5))
                        .color(tokens().secondary),
                );
            } else {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(pad);
                    ui.label(
                        RichText::new(summary("Outgoing", out_len, node.outgoing.len()))
                            .font(medium(12.5))
                            .color(tokens().secondary),
                    );
                });
            }
        });
        ui.add_space(SPACE_XS);
        if count == 0 {
            let empty = node.incoming.is_empty() && node.outgoing.is_empty();
            ui_empty_state(
                ui,
                Icon::Link,
                if empty {
                    "No connections yet"
                } else {
                    "No matching connections"
                },
                if empty {
                    "Add a link in this note or link to it from another note."
                } else {
                    "Try a shorter name or clear the filter."
                },
                |ui| {
                    if ui_button(ui, "Open note", ButtonVariant::Secondary).clicked() {
                        open = Some(i);
                    }
                },
            );
            if let Some(j) = open {
                self.open_note(j, None, 0);
            }
            return true;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let field = ui.available_rect_before_wrap();
        let center = pos2(
            field.center().x,
            field.top() + (height * count as f32).min(field.height()) * 0.5,
        );
        let mut new_note = None;
        let mut external = None;
        let mut scroll = ScrollArea::vertical().id_salt(("folio", &node.path, narrow));
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, height, count, |ui, rows| {
            let mut lines = Vec::new();
            for row in rows {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                for (side, ids) in lists.iter().enumerate() {
                    let start = if narrow && side == 1 { in_len } else { 0 };
                    let Some(&j) = row.checked_sub(start).and_then(|k| ids.get(k)) else {
                        continue;
                    };
                    let n = &g.nodes[j];
                    let sign = if side == 0 { -1. } else { 1. };
                    let x = if narrow {
                        r.left() + pad + 12.
                    } else {
                        r.center().x + width * 0.15 * sign
                    };
                    let p = pos2(x, r.center().y);
                    let cell = if narrow || side == 1 {
                        r.with_min_x(x + 8.).with_max_x(r.right() - pad)
                    } else {
                        r.with_min_x(r.left() + pad).with_max_x(x - 8.)
                    };
                    let pair = if side == 0 { (j, i) } else { (i, j) };
                    let refs = g.occurrences.get(&pair).map_or(0, Vec::len);
                    let reciprocal = i != j && g.occurrences.contains_key(&(pair.1, pair.0));
                    let direction = if side == 0 { "Backlink" } else { "Outgoing" };
                    let relation = if i == j {
                        " · self"
                    } else if reciprocal {
                        " · mutual"
                    } else {
                        ""
                    };
                    let action = match n.kind {
                        Kind::Ghost => "Create this note",
                        Kind::Attachment => "Reveal in Explorer",
                        Kind::Note => "Open note · Shift+click to center here",
                    };
                    let detail = format!(
                        "{direction}{relation} · {refs} {}",
                        if refs == 1 { "reference" } else { "references" }
                    );
                    let cell = cell.shrink2(vec2(0., 2.));
                    if !cell.is_positive() {
                        continue;
                    }
                    let hit = ui
                        .interact(
                            cell,
                            ui.id().with(("folio-row", &node.path, side, &n.path)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    hit.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Link,
                            ui.is_enabled(),
                            format!("{detail}: {} ({}). {action}", n.title, n.path),
                        )
                    });
                    row_fill(ui, &hit, false);
                    let hot = hit.hovered() || hit.has_focus();
                    let weight = ink(ui, hit.id.with("edge"), hot, 0.16);
                    let tone = if n.kind == Kind::Ghost {
                        tokens().warning
                    } else {
                        tokens().text.lerp_to_gamma(tokens().lavender, weight)
                    };
                    let align = if !narrow && side == 0 {
                        Align::Max
                    } else {
                        Align::Min
                    };
                    let content = cell.shrink2(vec2(SPACE_SM, 0.));
                    let split = cell.center().y + 1.;
                    let label = if refs > 1 {
                        format!("{refs}×  {}", n.title)
                    } else {
                        n.title.clone()
                    };
                    ellipsis(
                        ui,
                        content.with_max_y(split),
                        &label,
                        semibold(14.5),
                        tone,
                        align,
                    );
                    let qualifier = if n.kind == Kind::Ghost {
                        " · unresolved"
                    } else if n.kind == Kind::Attachment {
                        " · attachment"
                    } else {
                        relation
                    };
                    let context = if narrow {
                        format!("{direction}{qualifier} · {}", n.path)
                    } else if qualifier.is_empty() {
                        n.path.clone()
                    } else {
                        format!("{} · {}", qualifier.trim_start_matches(" · "), n.path)
                    };
                    ellipsis(
                        ui,
                        content.with_min_y(split),
                        &context,
                        medium(12.),
                        tokens().secondary,
                        align,
                    );
                    ui.painter().circle_filled(p, 2.5 + weight * 1.5, tone);
                    if !narrow {
                        lines.push((p, weight, side));
                    }
                    if hit.clicked() {
                        if j < g.notes {
                            if ui.input(|i| i.modifiers.shift) {
                                jump = Some(j)
                            } else {
                                open = Some(j)
                            }
                        } else if n.kind == Kind::Ghost {
                            new_note = Some(n.path.clone());
                        } else {
                            external = Some(j);
                        }
                    }
                    hit.on_hover_text(format!("{}\n{detail}\n{action}", n.path));
                }
            }
            if !narrow {
                let focus = lines.iter().map(|v| v.1).fold(0_f32, f32::max);
                for (p, weight, side) in lines {
                    let color = if side == 0 {
                        tokens().secondary
                    } else {
                        tokens().lavender
                    };
                    let alpha = 0.57 - 0.40 * focus + 0.83 * weight;
                    let dx = vec2((p.x - center.x) * 0.54, 0.);
                    ui.painter()
                        .add(epaint::CubicBezierShape::from_points_stroke(
                            [center, center + dx, p - dx, p],
                            false,
                            Color32::TRANSPARENT,
                            Stroke::new(1. + 0.9 * weight, color.gamma_multiply(alpha)),
                        ));
                }
                ui.painter().circle_filled(center, 7., tokens().bg);
                ui.painter().circle_filled(center, 4., tokens().lavender);
                let center_hit = ui
                    .interact(
                        Rect::from_center_size(center, Vec2::splat(24.)),
                        ui.id().with("center"),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(&node.path);
                center_hit.widget_info(|| {
                    WidgetInfo::labeled(
                        WidgetType::Button,
                        ui.is_enabled(),
                        format!("Open {} ({})", node.title, node.path),
                    )
                });
                if center_hit.clicked() {
                    open = Some(i);
                }
            }
        });
        if let Some(path) = new_note {
            self.new_note(&path);
        }
        if let Some(j) = external {
            self.open_external(j, true);
        }
        if let Some(j) = open {
            self.open_note(j, None, 0)
        }
        if let Some(j) = jump {
            self.select(Some(j), false);
            self.fit = true;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph_with_links(extra: Option<(&str, &str)>) -> Arc<Graph> {
        let mut raw = vec![
            ("Hub.md", "[[Zeta]] [[Alpha]]"),
            ("Alpha.md", "[[Hub]]"),
            ("Beta.md", "[[Hub]]"),
            ("Zeta.md", ""),
        ];
        if let Some(item) = extra {
            raw.push(item);
        }
        let files = raw
            .into_iter()
            .map(|(path, source)| {
                (
                    path.into(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(source)),
                    },
                )
            })
            .collect();
        Arc::new(Graph::build(&files))
    }

    #[test]
    fn folio_cache_preserves_directed_order_and_updates_on_query_or_graph_change() {
        let g1 = graph_with_links(None);
        let hub1 = g1.path_id("Hub.md").unwrap();
        let mut folio = Folio::default();
        let lists = folio.lists(&g1, hub1);
        let titles = |g: &Graph, ids: &[usize]| {
            ids.iter()
                .map(|&j| g.nodes[j].title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&g1, &lists[0]), vec!["Alpha", "Beta"]);
        assert_eq!(titles(&g1, &lists[1]), vec!["Alpha", "Zeta"]);

        // Query filters both directions in cached sorted order without dropping either side.
        folio.query = "a".into();
        let filtered = folio.lists(&g1, hub1);
        assert_eq!(titles(&g1, &filtered[0]), vec!["Alpha", "Beta"]);
        assert_eq!(titles(&g1, &filtered[1]), vec!["Alpha", "Zeta"]);
        folio.query = "zeta".into();
        let filtered = folio.lists(&g1, hub1);
        assert!(filtered[0].is_empty());
        assert_eq!(titles(&g1, &filtered[1]), vec!["Zeta"]);

        // Graph swap invalidates both sorted and filtered caches.
        folio.query.clear();
        let g2 = graph_with_links(Some(("Gamma.md", "[[Hub]]")));
        let hub2 = g2.path_id("Hub.md").unwrap();
        let updated = folio.lists(&g2, hub2);
        assert_eq!(titles(&g2, &updated[0]), vec!["Alpha", "Beta", "Gamma"]);
        assert_eq!(titles(&g2, &updated[1]), vec!["Alpha", "Zeta"]);
    }
}
