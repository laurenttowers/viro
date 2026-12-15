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
    let mut inner = rect.shrink2(vec2(SPACE_MD, 0.));
    if key == "Title" {
        if let Some(path) = cover(app, n).filter(|_| inner.width() > 94.) {
            let area = Rect::from_center_size(inner.left_center() + vec2(18., 0.), vec2(36., 20.));
            reader::thumbnail(ui, app, path, area);
            paint_squircle_stroke(
                ui.painter(),
                area.expand(1.),
                radius_xs(),
                Stroke::new(1_f32, tokens().border),
            );
            inner.min.x += 46.;
        }
        line(ui, inner, &n.title, semibold(13.5), tokens().text, false);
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
        paint_pill(
            ui.painter(),
            pill,
            color.gamma_multiply(0.13),
            Stroke::new(1_f32, color.gamma_multiply(0.18)),
        );
        if key == "Tags"
            && (n.info.tags.len() > 1 || width > inner.width())
            && ui.rect_contains_pointer(pill)
        {
            ui.interact(pill, ui.id().with(("tags", &n.path)), Sense::hover())
                .on_hover_text(n.info.tags.join(", "));
        }
        line(ui, pill.shrink2(vec2(7., 0.)), &label, size, color, false);
    } else {
        line(
            ui,
            inner,
            &value(n, props, key),
            if numeric(key) {
                FontId::monospace(13.)
            } else {
                FontId::proportional(13.)
            },
            tokens().secondary,
            numeric(key),
        );
    }
}
pub(super) fn file_mark(ui: &Ui, center: Pos2, n: &Node) {
    paint_squircle_filled(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(28.)),
        radius_sm(),
        n.color().gamma_multiply(0.14),
    );
    draw_icon(ui, center, Icon::File, n.color());
}
fn card_hover(ui: &Ui, r: &Response) -> f32 {
    let t = tokens();
    ink(
        ui,
        r.id.with("card"),
        r.hovered() || r.has_focus(),
        if t.motion_hover_glow { HOVER_TIME } else { 0. },
    )
}
fn card_edge(hover: f32) -> Stroke {
    let t = tokens();
    Stroke::new(
        1_f32,
        t.border.lerp_to_gamma(t.accent.gamma_multiply(0.55), hover),
    )
}
pub(super) fn card_surface(ui: &Ui, r: &Response, radius: f32) {
    let hover = card_hover(ui, r);
    paint_squircle_elevated(
        ui.painter(),
        r.rect,
        radius,
        tokens().elevated.lerp_to_gamma(tokens().hover, hover),
        card_edge(hover),
    );
}
fn gallery(ui: &Ui, r: &Response, n: &Node, app: &App) {
    let t = tokens();
    let hover = card_hover(ui, r);
    paint_squircle_filled(
        ui.painter(),
        r.rect,
        radius_lg(),
        t.panel.lerp_to_gamma(t.hover, hover),
    );
    let area = r.rect.shrink(1.);
    let picture = area.with_max_y(area.bottom() - 60.);
    let radius = (radius_lg() - 1.).max(0.);
    paint_squircle_corners(
        ui.painter(),
        picture,
        [radius, radius, 0., 0.],
        t.elevated.lerp_to_gamma(t.hover, hover * 0.45),
        Stroke::NONE,
    );
    if !cover(app, n).is_some_and(|path| reader::thumbnail(ui, app, path, picture.shrink(SPACE_SM)))
    {
        let body = picture.shrink(14.);
        let mut job = text::LayoutJob::simple(
            n.info.preview.chars().take(300).collect(),
            FontId::proportional(14.),
            tokens().secondary,
            body.width().max(1.),
        );
        job.wrap.max_rows = 5;
        let text = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter_at(body)
            .galley(body.min, text, tokens().secondary);
    }
    paint_squircle_elevated(
        ui.painter(),
        r.rect,
        radius_lg(),
        Color32::TRANSPARENT,
        card_edge(hover),
    );
    let title = area
        .shrink2(vec2(SPACE_MD, 0.))
        .with_min_y(picture.bottom() + 8.)
        .with_max_y(picture.bottom() + 30.);
    line(ui, title, &n.title, semibold(14.5), tokens().text, false);
    let mut meta = title.translate(vec2(0., 21.));
    if meta.width() > 165. {
        line(
            ui,
            meta,
            &format!("{} words", n.info.words),
            medium(11.5),
            tokens().muted,
            true,
        );
        meta.max.x -= 85.;
    }
    line(
        ui,
        meta,
        &n.path,
        FontId::proportional(12.),
        tokens().muted,
        false,
    );
}
fn list_note(ui: &Ui, rect: Rect, n: &Node, app: &App) {
    let mut text = rect.shrink2(vec2(SPACE_MD, 0.));
    file_mark(ui, text.left_center() + vec2(14., 0.), n);
    text.min.x += 40.;
    if text.width() > 320. {
        line(
            ui,
            text,
            &format!("{} words", n.info.words),
            medium(12.),
            tokens().muted,
            true,
        );
        text.max.x -= 100.;
        if text.width() > 380. && !n.info.tags.is_empty() {
            cell(
                ui,
                text.with_min_x(text.right() - 145.),
                n,
                "Tags",
                &[],
                app,
            );
            text.max.x -= 145.;
        }
    }
    text.min.y += 10.;
    text.max.y -= 30.;
    line(ui, text, &n.title, semibold(14.), tokens().text, false);
    line(
        ui,
        text.translate(vec2(0., 20.)),
        &n.path,
        FontId::proportional(12.),
        tokens().muted,
        false,
    );
}

fn frozen_divider(ui: &Ui, rect: Rect, edge: f32) {
    let p = ui.painter_at(rect);
    for (i, alpha) in [22, 15, 10, 6, 3].into_iter().enumerate() {
        p.vline(
            edge + i as f32 + 0.5,
            rect.y_range(),
            Stroke::new(1_f32, Color32::from_black_alpha(alpha)),
        );
    }
    p.vline(
        edge - 0.5,
        rect.y_range(),
        Stroke::new(1_f32, tokens().strong),
    );
}

impl App {
    pub(super) fn table(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.;
        let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::hover());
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
        let (header, _) = ui.allocate_exact_size(vec2(width, 38.), Sense::hover());
        let radius = (radius_lg() - 1.).max(0.);
        paint_squircle_corners(
            ui.painter(),
            band,
            [radius, radius, 0., 0.],
            tokens().panel.lerp_to_gamma(tokens().elevated, 0.55),
            Stroke::NONE,
        );
        let mut x = header.left();
        let mut move_to = None;
        let mut remove = None;
        let len = c.columns.len();
        let clip = ui.clip_rect();
        let frozen = c.projection.freeze && offset > 0.;
        let frozen_edge = band.left() + c.columns[0].1;
        for (k, (key, w)) in c.columns.iter_mut().enumerate() {
            let mut rect = Rect::from_min_size(pos2(x, header.top()), vec2(*w, header.height()));
            x = rect.right();
            if frozen {
                if k == 0 {
                    rect = rect.translate(vec2(offset, 0.));
                } else if k == 1 {
                    ui.set_clip_rect(clip.with_min_x(frozen_edge));
                }
            }
            let p = ui.painter();
            let handle = Rect::from_center_size(rect.right_center(), vec2(8., rect.height()));
            rect.max.x -= 4.;
            let r = ui
                .interact(rect, ui.id().with(("key", k)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{key} · Click to sort, right-click for options"));
            let hover = ink(
                ui,
                r.id.with("header"),
                r.hovered(),
                if tokens().motion_hover_glow {
                    HOVER_TIME
                } else {
                    0.
                },
            );
            if hover > 0. {
                paint_squircle_filled(
                    p,
                    rect.shrink(3.),
                    radius_sm(),
                    tokens().hover.gamma_multiply(hover),
                );
            }
            let selected = c.sort == *key;
            let color = if selected {
                tokens().lavender
            } else {
                tokens().muted
            };
            let mut inner = rect.shrink2(vec2(SPACE_MD, 0.));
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
            line(ui, inner, display, medium(12.5), color, numeric(key));
            if r.clicked() {
                c.reverse = selected && !c.reverse;
                c.sort = key.clone();
            }
            studio_context_menu(&r, 236., |ui| {
                ui_menu_section(ui, "DISPLAY NAME");
                let mut alias = c.projection.aliases.get(key).cloned().unwrap_or_default();
                if ui_text_input(ui, &mut alias, key, None).changed() {
                    if alias.is_empty() {
                        c.projection.aliases.remove(key);
                    } else {
                        c.projection
                            .aliases
                            .insert(key.clone(), alias.chars().take(60).collect());
                    }
                }
                ui_menu_section(ui, "WIDTH");
                ui_slider_f32(ui, w, 60.0..=600., " px");
                ui_menu_separator(ui);
                if ui_menu_item(ui, Some(Icon::Back), "Move left", "", false, k > 0).clicked() {
                    move_to = Some((k, k - 1));
                    ui.close();
                }
                if ui_menu_item(
                    ui,
                    Some(Icon::Forward),
                    "Move right",
                    "",
                    false,
                    k + 1 < len,
                )
                .clicked()
                {
                    move_to = Some((k, k + 1));
                    ui.close();
                }
                if ui_menu_item(ui, Some(Icon::Eye), "Hide column", "", false, len > 1).clicked() {
                    remove = Some(k);
                    ui.close();
                }
            });
            let resize = ui
                .interact(handle, ui.id().with(("resize", k)), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            p.vline(
                handle.center().x,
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
        ui.set_clip_rect(clip);
        if frozen {
            frozen_divider(ui, band, frozen_edge);
        }
        ui.painter().hline(
            band.x_range(),
            band.bottom() - 0.5,
            Stroke::new(1_f32, tokens().border),
        );
        if let Some((a, b)) = move_to {
            c.columns.swap(a, b);
        }
        if let Some(a) = remove {
            c.columns.remove(a);
        }
    }
    pub(super) fn records(&mut self, ui: &mut Ui, mode: usize) -> f32 {
        let g = self.g.clone();
        let height = [60., 190., 42.][mode];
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
        let viewport_left = ui.available_rect_before_wrap().left();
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
                            let band =
                                Rect::from_center_size(row.center(), vec2(row.width() - 8., 34.));
                            paint_squircle_filled(
                                ui.painter(),
                                band,
                                radius_sm(),
                                tokens().elevated,
                            );
                            let inner = band
                                .intersect(
                                    ui.clip_rect()
                                        .with_min_y(band.top())
                                        .with_max_y(band.bottom()),
                                )
                                .shrink2(vec2(SPACE_SM, 0.));
                            let text = count.to_string();
                            let font = medium(11.5);
                            let pw = (ui
                                .painter()
                                .layout_no_wrap(text.clone(), font.clone(), tokens().muted)
                                .size()
                                .x
                                + 16.)
                                .max(24.);
                            let pill = Rect::from_center_size(
                                inner.right_center() - vec2(pw * 0.5, 0.),
                                vec2(pw, 20.),
                            );
                            paint_pill(ui.painter(), pill, tokens().input, Stroke::NONE);
                            ui.painter().text(
                                pill.center(),
                                Align2::CENTER_CENTER,
                                text,
                                font,
                                tokens().muted,
                            );
                            line(
                                ui,
                                inner.with_max_x(pill.left() - SPACE_SM),
                                label,
                                semibold(13.),
                                tokens().secondary,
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
                        r.widget_info(|| {
                            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &n.title)
                        });
                        if mode != 1 {
                            let mut inset = r.clone();
                            inset.rect = rect.shrink2(vec2(4., 2.));
                            row_fill(ui, &inset, false);
                            if !r.hovered() {
                                ui.painter().hline(
                                    rect.shrink(SPACE_MD).x_range(),
                                    rect.bottom() - 0.5,
                                    Stroke::new(1_f32, tokens().subtle),
                                );
                            }
                        }
                        if mode == 2 {
                            let mut x = rect.left();
                            let clip = ui.clip_rect();
                            let frozen = self.ws.db.projection.freeze && x < viewport_left;
                            for (index, (key, w)) in self.ws.db.columns.iter().enumerate() {
                                let left = if frozen && index == 0 {
                                    viewport_left
                                } else {
                                    x
                                };
                                let cell_rect =
                                    Rect::from_min_size(pos2(left, rect.top()), vec2(*w, height));
                                cell(ui, cell_rect, n, key, &self.library.properties[i], self);
                                if frozen && index == 0 {
                                    ui.set_clip_rect(
                                        clip.with_min_x(clip.left().max(cell_rect.right())),
                                    );
                                }
                                x += *w;
                            }
                            if frozen {
                                ui.set_clip_rect(clip);
                                frozen_divider(ui, rect, viewport_left + self.ws.db.columns[0].1);
                            }
                        } else if mode == 1 {
                            gallery(ui, &r, n, self);
                        } else {
                            list_note(ui, rect, n, self);
                        }
                        let r = r.on_hover_ui(|ui| self.preview(ui, i));
                        studio_context_menu(&r, 248., |ui| self.note_menu(ui, i));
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
