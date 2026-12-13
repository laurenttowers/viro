//! A directed, stable index beside the spatial force graph.
use super::*;
#[derive(Default)]
pub(super) struct Folio {
    pub active: bool,
    pub path: String,
    query: String,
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
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.);
            if ui
                .selectable_label(!self.folio.active, "Spatial map")
                .clicked()
            {
                self.folio.active = false
            }
            if ui
                .selectable_label(self.folio.active, "Link index")
                .clicked()
            {
                self.folio.active = true;
                self.folio.path = self.g.nodes[i].path.clone();
            }
            if self.folio.active {
                ui.add(
                    TextEdit::singleline(&mut self.folio.query)
                        .hint_text("Filter connections")
                        .desired_width(155.),
                );
            }
        });
        if !self.folio.active {
            return false;
        }
        let g = self.g.clone();
        let node = &g.nodes[i];
        if self.folio.path != node.path {
            self.folio.path.clone_from(&node.path);
            self.folio.query.clear();
        }
        let q = self.folio.query.to_lowercase();
        let mut open = None;
        let pad = (ui.available_width() * 0.05).clamp(8., 44.);
        ui.add_space(19.);
        ui.vertical_centered(|ui| {
            if ui
                .add(
                    Button::new(
                        RichText::new(&node.title)
                            .font(semibold(26.))
                            .color(tokens().lavender),
                    )
                    .frame(false),
                )
                .on_hover_text("Open note")
                .clicked()
            {
                open = Some(i);
            }
        });
        ui.add_space(12.);
        let narrow = ui.available_width() < 460.;
        let mut lists = [Vec::new(), Vec::new()];
        for (side, ids) in [&node.incoming, &node.outgoing].into_iter().enumerate() {
            lists[side].extend(
                ids.iter()
                    .copied()
                    .filter(|&j| g.nodes[j].search.contains(&q)),
            );
            lists[side].sort_unstable_by_key(|&j| (&g.nodes[j].title, &g.nodes[j].path));
        }
        let mut jump = None;
        let height = 42.;
        ui.spacing_mut().item_spacing.y = 0.;
        let count = if narrow {
            lists[0].len() + lists[1].len()
        } else {
            lists[0].len().max(lists[1].len())
        };
        let width = ui.available_width() - 2. * pad;
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.label(format!(
                "{} {}",
                lists[0].len(),
                if lists[0].len() == 1 {
                    "backlink"
                } else {
                    "backlinks"
                }
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(pad);
                ui.label(format!("{} outgoing", lists[1].len()));
            });
        });
        ui.add_space(10.);
        if count == 0 {
            ui.centered_and_justified(|ui| ui.weak("No links in this view."));
        }
        let field = ui.available_rect_before_wrap();
        let center = pos2(
            field.center().x,
            field.top() + (height * count as f32).min(field.height()) * 0.5,
        );
        ScrollArea::vertical()
            .id_salt(("folio", i))
            .show_rows(ui, height, count, |ui, rows| {
                let mut lines = Vec::new();
                for row in rows {
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    for (side, ids) in lists.iter().enumerate() {
                        let start = if narrow && side == 1 {
                            lists[0].len()
                        } else {
                            0
                        };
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
                        let hit = ui
                            .interact(cell, ui.id().with((side, j)), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        let hot = hit.hovered() || hit.has_focus();
                        let weight = ink(ui, hit.id.with("edge"), hot, 0.16);
                        let tone = if n.kind == Kind::Ghost {
                            tokens().warning
                        } else if hot {
                            tokens().lavender
                        } else {
                            tokens().text
                        };
                        let a = if !narrow && side == 0 {
                            Align2::RIGHT_CENTER
                        } else {
                            Align2::LEFT_CENTER
                        };
                        let at = if !narrow && side == 0 {
                            cell.right_center()
                        } else {
                            cell.left_center()
                        };
                        let painter = ui.painter_at(cell);
                        painter.text(at - vec2(0., 8.), a, &n.title, medium(15.), tone);
                        painter.text(
                            at + vec2(0., 9.),
                            a,
                            &n.path,
                            FontId::proportional(12.),
                            tokens().muted,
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
                                self.new_note(&n.path);
                            } else {
                                self.open_external(j, true);
                            }
                        }
                        hit.on_hover_text(if n.kind == Kind::Ghost {
                            "Create this note"
                        } else if j < g.notes {
                            "Open · Shift+click to center here"
                        } else {
                            "Reveal in Explorer"
                        });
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
                    if ui
                        .interact(
                            Rect::from_center_size(center, Vec2::splat(24.)),
                            ui.id().with("center"),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&node.path)
                        .clicked()
                    {
                        open = Some(i);
                    }
                }
            });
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
