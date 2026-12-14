use super::*;
use pulldown_cmark::Alignment;

#[derive(Default)]
pub(super) struct TableLayout {
    widths: Vec<f32>,
    heights: Vec<f32>,
    order: Vec<usize>,
    sort: Option<(usize, bool)>,
}
impl TableLayout {
    fn new(rows: &[Vec<Paragraph>], cols: usize, font: f32, width: f32) -> Self {
        let mut widths: Vec<_> = (0..cols)
            .map(|k| {
                let chars = rows
                    .iter()
                    .filter_map(|row| row.get(k))
                    .map(|c| c.job.text.chars().count())
                    .max()
                    .unwrap_or(0);
                (chars as f32 * font * 0.49 + 24.).clamp(112., 350.)
            })
            .collect();
        let sum: f32 = widths.iter().sum();
        // Give short columns a legible floor, distributing the rest by content.
        let floor = 112. * cols as f32;
        let room = (width - floor).max(0.);
        for w in &mut widths {
            *w = if sum < width {
                *w + (width - sum) / cols as f32
            } else {
                112. + (*w - 112.) * room / (sum - floor).max(1.)
            };
        }
        Self {
            widths,
            heights: vec![0.; rows.len()],
            order: (0..rows.len()).collect(),
            sort: None,
        }
    }
    fn sort_by(&mut self, rows: &[Vec<Paragraph>], sort: Option<(usize, bool)>) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        self.order = (0..rows.len()).collect();
        if let Some((k, desc)) = sort {
            self.order[1..].sort_by(|&a, &b| {
                let cell = |i: usize| rows[i].get(k).map_or("", |c| c.job.text.as_str());
                let (a, b) = (cell(a), cell(b));
                let cmp = match (a.parse::<f64>(), b.parse::<f64>()) {
                    (Ok(a), Ok(b)) => a.total_cmp(&b),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    _ => a.to_lowercase().cmp(&b.to_lowercase()),
                };
                if desc {
                    cmp.reverse()
                } else {
                    cmp
                }
            });
        }
    }
}

impl Page<'_> {
    pub(super) fn table(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        p: &Paragraph,
        align: &[Alignment],
        rows: &[Vec<Paragraph>],
    ) {
        if rows.is_empty() || align.is_empty() {
            return;
        }
        let key = ui.id().with("column");
        let mut sort = ui.data(|d| d.get_temp::<(usize, bool)>(key));
        let mut table = self.layout.rows.remove(&key).unwrap_or_else(|| {
            TableLayout::new(rows, align.len(), self.prefs.size, ui.available_width())
        });
        table.sort_by(rows, sort);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if rows.len() == 2 {
                        "1 row".to_owned()
                    } else {
                        format!("{} rows", rows.len() - 1)
                    })
                    .size(12.)
                    .color(tokens().muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Copy, "Copy as Markdown").clicked() {
                        ui.ctx().copy_text(doc.raw[p.span.clone()].to_owned());
                    }
                    if ui_button_sized(ui, "TSV", ButtonVariant::Secondary, CONTROL_SM)
                        .on_hover_text("Copy tab-separated values")
                        .clicked()
                    {
                        let tsv = table
                            .order
                            .iter()
                            .map(|&i| {
                                rows[i]
                                    .iter()
                                    .map(|c| c.job.text.replace(['\n', '\t'], " "))
                                    .collect::<Vec<_>>()
                                    .join("\t")
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.ctx().copy_text(tsv)
                    }
                    if sort.is_some()
                        && ui_button_sized(ui, "Reset sort", ButtonVariant::Secondary, CONTROL_SM)
                            .clicked()
                    {
                        sort = None;
                    }
                });
            });
            ScrollArea::horizontal().id_salt("grid").show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let top_left = ui.next_widget_position();
                let radius = radius_lg();
                for (r, &i) in table.order.iter().enumerate() {
                    if i > 0 && !self.scroll && skip_height(ui, table.heights[i]) {
                        continue;
                    }
                    let bg = ui.painter().add(Shape::Noop);
                    let row = ui
                        .horizontal_top(|ui| {
                            for (k, (cell, &width)) in rows[i].iter().zip(&table.widths).enumerate()
                            {
                                ui.push_id((i, k), |ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(width, 0.),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            egui_frame(Color32::TRANSPARENT, 8).show(ui, |ui| {
                                                ui.set_width(width - 16.);
                                                let a = match align[k] {
                                                    Alignment::Right => Align::Max,
                                                    Alignment::Center => Align::Center,
                                                    Alignment::None
                                                        if i != 0
                                                            && cell
                                                                .job
                                                                .text
                                                                .parse::<f64>()
                                                                .is_ok() =>
                                                    {
                                                        Align::Max
                                                    }
                                                    _ => Align::Min,
                                                };
                                                let mark = self
                                                    .mark
                                                    .and_then(|m| cell.anchor(&doc.raw, m));
                                                if i == 0 {
                                                    self.table_header(
                                                        ui,
                                                        (doc, cell),
                                                        a,
                                                        k,
                                                        mark,
                                                        &mut sort,
                                                    );
                                                } else if matches!(cell.kind, Block::Text) {
                                                    let mut job = cell.job.clone();
                                                    for s in &mut job.sections {
                                                        s.format.font_id.size =
                                                            s.format.font_id.size.min(14.);
                                                    }
                                                    self.label(
                                                        ui,
                                                        (doc, cell),
                                                        job,
                                                        mark,
                                                        width - 16.,
                                                        a,
                                                    );
                                                } else {
                                                    self.blocks(ui, doc, std::slice::from_ref(cell))
                                                }
                                            });
                                        },
                                    );
                                });
                            }
                        })
                        .response
                        .rect;
                    if rows[i].iter().all(|c| matches!(c.kind, Block::Text)) {
                        table.heights[i] = row.height();
                    }
                    let fill = if i == 0 {
                        tokens().input
                    } else if ui.rect_contains_pointer(row) {
                        tokens().hover
                    } else if r % 2 == 0 {
                        tokens().panel
                    } else {
                        tokens().bg
                    };
                    let top = if r == 0 { radius } else { 0. };
                    let last = r + 1 == table.order.len();
                    let bottom = if last { radius } else { 0. };
                    // Reserve the background before laying out cells so links and selection paint above it.
                    let mut fill_rect = row.shrink2(vec2(0.5, 0.));
                    if r == 0 {
                        fill_rect.min.y += 0.5;
                    }
                    if last {
                        fill_rect.max.y -= 0.5;
                    }
                    ui.painter().set(
                        bg,
                        squircle::shape(fill_rect, [top, top, bottom, bottom], fill, Stroke::NONE),
                    );
                    if !last {
                        ui.painter().hline(
                            row.x_range(),
                            row.bottom(),
                            Stroke::new(
                                1_f32,
                                if i == 0 {
                                    tokens().border
                                } else {
                                    tokens().subtle
                                },
                            ),
                        );
                    }
                    let mut x = row.left();
                    for width in table.widths.iter().take(table.widths.len() - 1) {
                        x += width;
                        ui.painter()
                            .vline(x, row.y_range(), Stroke::new(1_f32, tokens().subtle));
                    }
                }
                let bounds = Rect::from_min_max(
                    top_left,
                    pos2(
                        top_left.x + table.widths.iter().sum::<f32>(),
                        ui.min_rect().bottom(),
                    ),
                );
                paint_squircle_stroke(
                    ui.painter(),
                    bounds,
                    radius,
                    Stroke::new(1_f32, tokens().border),
                );
            });
        });
        ui.data_mut(|d| {
            if let Some(s) = sort {
                d.insert_temp(key, s)
            } else {
                d.remove::<(usize, bool)>(key)
            }
        });
        self.layout.rows.insert(key, table);
    }

    fn table_header(
        &mut self,
        ui: &mut Ui,
        (doc, cell): (&Document, &Paragraph),
        align: Align,
        k: usize,
        mark: Option<usize>,
        sort: &mut Option<(usize, bool)>,
    ) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - CONTROL - 4.).max(32.);
            let mut job = cell.job.clone();
            for s in &mut job.sections {
                s.format.font_id = semibold(14.);
                s.format.color = tokens().text;
            }
            ui.allocate_ui_with_layout(vec2(w, 0.), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                self.label(ui, (doc, cell), job, mark, w, align)
            });
            ui.add_space(4.);
            let (icon, hint) = match *sort {
                Some((j, false)) if j == k => (Icon::ChevronUp, "Ascending · Sort descending"),
                Some((j, true)) if j == k => (Icon::ChevronDown, "Descending · Restore order"),
                _ => (Icon::Sort, "Sort ascending"),
            };
            if icon_button(ui, icon, hint).clicked() {
                *sort = match *sort {
                    Some((j, true)) if j == k => None,
                    _ => Some((k, *sort == Some((k, false)))),
                }
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorting_keeps_headers_and_original_positions() {
        let rows = ["Heading", "11", "2", "alpha"].map(|value| {
            let mut p = Paragraph::default();
            p.job.text = value.into();
            vec![p]
        });
        let mut table = TableLayout::new(&rows, 1, 16., 250.);
        table.sort_by(&rows, Some((0, false)));
        assert_eq!(table.order, [0, 2, 1, 3]);
        table.sort_by(&rows, Some((0, true)));
        assert_eq!(table.order, [0, 3, 1, 2]);
        table.sort_by(&rows, None);
        assert_eq!(table.order, [0, 1, 2, 3]);
    }
    #[test]
    fn table_fit_respects_minimum_column_widths() {
        let rows = [vec![Paragraph::default(), Paragraph::default()]];
        assert_eq!(TableLayout::new(&rows, 2, 16., 300.).widths, [150., 150.]);
        assert_eq!(TableLayout::new(&rows, 2, 16., 140.).widths, [112., 112.]);
    }
}
