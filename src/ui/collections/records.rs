use super::*;

fn numeric(key: &str) -> bool {
    matches!(key, "Words" | "Incoming" | "Outgoing" | "Degree")
}
pub(super) fn line(ui: &Ui, rect: Rect, s: &str, font: FontId, color: Color32, right: bool) {
    if !ui.is_rect_visible(rect) || rect.width() < 4. {
        return;
    }
    let mut job = text::LayoutJob::simple_singleline(s.to_string(), font, color);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = ui.fonts_mut(|f| f.layout_job(job));
    let x = if right {
        rect.right() - text.size().x
    } else {
        rect.left()
    };
    ui.painter_at(rect)
        .galley(pos2(x, rect.center().y - text.size().y * 0.5), text, color);
}
fn cover<'a>(app: &'a App, n: &Node) -> Option<&'a str> {
    n.outgoing
        .iter()
        .map(|&i| &app.g.nodes[i])
        .find(|node| {
            node.kind == Kind::Attachment
                && matches!(
                    node.search.rsplit('.').next(),
                    Some("png" | "svg" | "jpg" | "jpeg" | "webp" | "gif")
                )
        })
        .map(|node| node.path.as_str())
}
fn cell(ui: &Ui, rect: Rect, n: &Node, key: &str, props: &[(String, String)], app: &App) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let mut inner = rect.shrink2(vec2(10., 0.));
    if key == "Title" {
        if let Some(path) = cover(app, n).filter(|_| inner.width() > 94.) {
            let area = Rect::from_center_size(inner.left_center() + vec2(18., 0.), vec2(36., 20.));
            reader::thumbnail(ui, app, path, area);
            inner.min.x += 46.;
        }
        line(ui, inner, &n.title, medium(14.), tokens().text, false);
    } else if key == "Tags" || key == "Conflict" {
        let (label, color) = if key == "Conflict" {
            if n.info.conflict.is_none() {
                return;
            }
            ("Conflict".to_string(), tokens().warning)
        } else {
            let Some(tag) = n.info.tags.first() else {
                return;
            };
            (
                if n.info.tags.len() > 1 {
                    format!("{}  +{}", tag, n.info.tags.len() - 1)
                } else {
                    tag.to_owned()
                },
                tokens().lavender,
            )
        };
        let size = FontId::proportional(12.);
        let width = ui
            .painter()
            .layout_no_wrap(label.clone(), size.clone(), color)
            .size()
            .x
            + 14.;
        let pill = Rect::from_min_size(
            inner.left_center() - vec2(0., 10.),
            vec2(width.min(inner.width()), 20.),
        );
        ui.painter()
            .rect_filled(pill, 5., color.gamma_multiply(0.09));
        line(ui, pill.shrink2(vec2(7., 0.)), &label, size, color, false);
    } else {
        line(
            ui,
            inner,
            &value(n, props, key),
            FontId::proportional(13.),
            tokens().secondary,
            numeric(key),
        );
    }
}
fn card(ui: &Ui, rect: Rect, n: &Node, is_card: bool, hovered: bool, app: &App) {
    if is_card {
        let area = rect.shrink2(vec2(5., 0.));
        let picture = area.with_max_y(area.bottom() - 49.);
        let title = area
            .with_min_y(picture.bottom() + 4.)
            .with_max_y(picture.bottom() + 27.);
        if !cover(app, n).is_some_and(|path| reader::thumbnail(ui, app, path, picture)) {
            ui.painter().rect_filled(picture, 2., tokens().panel);
            let body = picture.shrink(14.);
            let mut job = text::LayoutJob::simple(
                n.info.preview.chars().take(300).collect(),
                FontId::proportional(15.),
                tokens().secondary,
                body.width().max(1.),
            );
            job.wrap.max_rows = 4;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter_at(body)
                .galley(body.min, galley, tokens().secondary);
        }
        line(
            ui,
            title,
            &n.title,
            semibold(16.),
            if hovered {
                tokens().lavender
            } else {
                tokens().text
            },
            false,
        );
        line(
            ui,
            title.translate(vec2(0., 20.)),
            &n.path,
            FontId::proportional(12.),
            tokens().muted,
            false,
        );
        if hovered {
            ui.painter().hline(
                picture.x_range(),
                picture.bottom(),
                Stroke::new(2_f32, tokens().accent),
            );
        }
        return;
    }
    let p = ui.painter();
    if hovered {
        p.rect_filled(rect, 4., tokens().hover);
    } else {
        p.hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1_f32, tokens().subtle),
        );
    }
    let mut text = rect.shrink2(vec2(12., 0.));
    let y = rect.top() + 17.;
    p.circle_filled(pos2(text.left() + 4., y), 3.5, n.color());
    text.min.x += 16.;
    if text.width() > 430. {
        line(
            ui,
            text,
            &format!("{} words", n.info.words),
            FontId::proportional(12.),
            tokens().muted,
            true,
        );
        text.max.x -= 100.;
    }
    text.min.y = y - 10.;
    text.max.y = y + 10.;
    line(ui, text, &n.title, semibold(14.), tokens().text, false);
    line(
        ui,
        text.translate(vec2(0., 19.)),
        &n.path,
        FontId::proportional(12.),
        tokens().muted,
        false,
    );
}

impl App {
    pub(super) fn table(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.;
        let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::hover());
        let offset = self.records(ui, 2);
        let mut header_ui =
            ui.new_child(UiBuilder::new().max_rect(band.translate(vec2(-offset, 0.))));
        header_ui.set_clip_rect(ui.clip_rect().intersect(band));
        let ui = &mut header_ui;
        let c = &mut self.ws.db;
        let width = c
            .columns
            .iter()
            .map(|(_, w)| *w)
            .sum::<f32>()
            .max(ui.available_width());
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.;
        let (header, _) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(header, 6., tokens().elevated);
        let mut x = header.left();
        let mut move_to = None;
        let mut remove = None;
        let len = c.columns.len();
        for (k, (key, w)) in c.columns.iter_mut().enumerate() {
            let mut rect = Rect::from_min_size(pos2(x, header.top()), vec2(*w, header.height()));
            x = rect.right();
            let handle = Rect::from_center_size(rect.right_center(), vec2(8., rect.height()));
            rect.max.x -= 4.;
            let r = ui
                .interact(rect, ui.id().with(("key", k)), Sense::click())
                .on_hover_text(format!("{key} · Click to sort, right-click for options"));
            if r.hovered() {
                p.rect_filled(rect, 6., tokens().hover);
            }
            let selected = c.sort == *key;
            let color = if selected {
                tokens().lavender
            } else {
                tokens().secondary
            };
            let mut inner = rect.shrink2(vec2(8., 0.));
            if selected {
                let pos = inner.right_center() - vec2(4., 0.);
                let dy = if c.reverse { -2. } else { 2. };
                p.add(Shape::line(
                    vec![pos + vec2(-3., dy), pos - vec2(0., dy), pos + vec2(3., dy)],
                    Stroke::new(1.4_f32, color),
                ));
                inner.max.x -= 14.;
            }
            let display = c
                .projection
                .aliases
                .get(key)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(key);
            line(ui, inner, display, medium(13.), color, numeric(key));
            if r.clicked() {
                c.reverse = selected && !c.reverse;
                c.sort = key.clone();
            }
            r.context_menu(|ui| {
                ui.label("Display name");
                ui.add(
                    TextEdit::singleline(c.projection.aliases.entry(key.clone()).or_default())
                        .char_limit(60)
                        .hint_text(key.as_str()),
                );
                ui.add(Slider::new(w, 60.0..=600.).text("Width"));
                if ui.add_enabled(k > 0, Button::new("Move left")).clicked() {
                    move_to = Some((k, k - 1));
                    ui.close();
                }
                if ui
                    .add_enabled(k + 1 < len, Button::new("Move right"))
                    .clicked()
                {
                    move_to = Some((k, k + 1));
                    ui.close();
                }
                if ui
                    .add_enabled(len > 1, Button::new("Hide column"))
                    .clicked()
                {
                    remove = Some(k);
                    ui.close();
                }
            });
            let resize = ui
                .interact(handle, ui.id().with(("resize", k)), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            p.vline(
                x,
                handle.shrink(7.).y_range(),
                Stroke::new(
                    1_f32,
                    if resize.hovered() || resize.dragged() {
                        tokens().accent
                    } else {
                        tokens().border
                    },
                ),
            );
            if resize.dragged() {
                *w = (*w + resize.drag_delta().x).clamp(60., 600.);
            }
        }
        if c.projection.freeze && offset > 0. {
            let (key, w) = &c.columns[0];
            let rect = Rect::from_min_size(band.min, vec2(*w, band.height()));
            p.rect_filled(rect, 0., tokens().elevated);
            line(
                ui,
                rect.shrink2(vec2(8., 0.)),
                c.projection
                    .aliases
                    .get(key)
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or(key),
                medium(13.),
                tokens().text,
                false,
            );
        }
        if let Some((a, b)) = move_to {
            c.columns.swap(a, b);
        }
        if let Some(a) = remove {
            c.columns.remove(a);
        }
    }
    pub(super) fn records(&mut self, ui: &mut Ui, mode: usize) -> f32 {
        let g = self.g.clone();
        let height = [55., 178., 38.][mode];
        let cols = if mode == 1 {
            (ui.available_width() / 260.).floor().max(1.) as usize
        } else {
            1
        };
        let grouped = mode != 1 && self.ws.db.group != 0;
        let count = self.library.rows.len().div_ceil(cols)
            + if grouped {
                self.library.groups.len()
            } else {
                0
            };
        ui.spacing_mut().item_spacing.y = if mode == 1 { 8. } else { 0. };
        ScrollArea::new([mode == 2, true])
            .id_salt(("records", mode))
            .auto_shrink([false, false])
            .show_rows(ui, height, count, |ui, range| {
                if mode == 2 {
                    ui.set_min_width(self.ws.db.columns.iter().map(|(_, w)| *w).sum::<f32>());
                }
                for j in range {
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    let first = if grouped {
                        // Each previous group contributes one extra virtual header row.
                        let low = self
                            .library
                            .groups
                            .partition_point(|&(header, _)| header <= j);
                        let (header, count) = self.library.groups[low - 1];
                        if j == header {
                            let n = &g.nodes[self.library.rows[j + 1 - low]];
                            let label = group(n, self.ws.db.group);
                            ui.painter().rect_filled(row, 5., tokens().panel);
                            line(
                                ui,
                                row.shrink2(vec2(10., 0.)),
                                &format!("{label}   ·   {count}"),
                                semibold(13.),
                                tokens().lavender,
                                false,
                            );
                            continue;
                        }
                        j - low
                    } else {
                        j * cols
                    };
                    let width = (row.width() - 8. * (cols - 1) as f32) / cols as f32;
                    for col in 0..cols {
                        let Some(&i) = self.library.rows.get(first + col) else {
                            break;
                        };
                        let n = &g.nodes[i];
                        let rect = Rect::from_min_size(
                            row.min + vec2((width + 8.) * col as f32, 0.),
                            vec2(width, height),
                        );
                        let r = ui
                            .interact(rect, ui.id().with(("note", i)), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if mode == 2 {
                            if r.hovered() {
                                ui.painter().rect_filled(rect, 4., tokens().hover);
                            }
                            ui.painter().hline(
                                rect.x_range(),
                                rect.bottom(),
                                Stroke::new(1_f32, tokens().subtle),
                            );
                            let mut x = rect.left();
                            for (key, w) in &self.ws.db.columns {
                                let cell_rect =
                                    Rect::from_min_size(pos2(x, rect.top()), vec2(*w, height));
                                cell(ui, cell_rect, n, key, &self.library.properties[i], self);
                                x += *w;
                            }
                            if self.ws.db.projection.freeze && rect.left() < ui.clip_rect().left() {
                                let (key, w) = &self.ws.db.columns[0];
                                let r = Rect::from_min_size(
                                    pos2(ui.clip_rect().left(), rect.top()),
                                    vec2(*w, height),
                                );
                                ui.painter().rect_filled(r, 0., tokens().panel);
                                cell(ui, r, n, key, &self.library.properties[i], self);
                            }
                        } else {
                            card(ui, rect, n, mode == 1, r.hovered() || r.has_focus(), self);
                        }
                        let r = r.on_hover_ui(|ui| self.preview(ui, i));
                        r.context_menu(|ui| self.note_menu(ui, i));
                        if r.clicked() {
                            if n.info.conflict.is_some() && self.ws.db.category == 3 {
                                self.ws.inspector = 8;
                                self.ws.right = true;
                            }
                            self.open_note(i, None, commands::open_mode(ui.ctx()));
                            return;
                        }
                    }
                }
            })
            .state
            .offset
            .x
    }
}
