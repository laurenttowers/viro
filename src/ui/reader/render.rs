use super::*;

mod table;
use regex::Regex;
use table::TableLayout;

// Keep only measurements for the current pane. Reuse them to cull complete
// offscreen sections while preserving scroll height and heading tracking.
#[derive(Default)]
pub(super) struct LayoutCache {
    doc: std::sync::Weak<Document>,
    metrics: [f32; 11],
    source: bool,
    heights: Vec<f32>,
    rows: std::collections::HashMap<Id, TableLayout>,
}
impl LayoutCache {
    pub fn prepare(&mut self, ui: &Ui, prefs: &Preferences, doc: &Arc<Document>, source: bool) {
        let metrics = [
            ui.available_width(),
            ui.ctx().pixels_per_point(),
            prefs.size,
            prefs.line,
            prefs.gap,
            prefs.face as u8 as f32,
            prefs.tracking,
            f32::from(prefs.weight),
            prefs.heading_scale,
            u8::from(prefs.wrap) as f32,
            u8::from(prefs.numbers) as f32,
        ];
        let current = Arc::downgrade(doc);
        if !self.doc.ptr_eq(&current) || self.metrics != metrics || self.source != source {
            self.heights.clear();
            self.rows.clear();
            self.doc = current;
            self.metrics = metrics;
            self.source = source;
        }
    }
    pub fn measure(&mut self, index: usize, height: f32) {
        if self.heights.len() <= index {
            self.heights.resize(index + 1, 0.);
        }
        self.heights[index] = height;
    }
    pub fn skip(&self, ui: &mut Ui, index: usize) -> bool {
        self.heights.get(index).is_some_and(|&h| skip_height(ui, h))
    }
}
pub(super) fn skip_height(ui: &mut Ui, h: f32) -> bool {
    let top = ui.next_widget_position().y;
    if h > 0. && (top > ui.clip_rect().bottom() + 100. || top + h < ui.clip_rect().top() - 100.) {
        ui.allocate_space(vec2(0., h));
        true
    } else {
        false
    }
}

pub(super) struct Page<'a> {
    pub layout: &'a mut LayoutCache,
    pub app: &'a App,
    pub prefs: &'a Preferences,
    pub mark: Option<usize>,
    pub scroll: bool,
    pub pattern: Option<&'a Regex>,
    pub visible: Option<usize>,
    pub next: Option<(usize, Option<usize>, u8)>,
    pub toggle: Option<usize>,
    pub edit_revision: Option<u64>,
}
impl Paragraph {
    // Plain paragraphs have inline anchors but no enclosing Markdown span.
    pub(super) fn source_start(&self) -> Option<usize> {
        if self.span.is_empty() {
            self.anchors.first().map(|(span, _)| span.start)
        } else {
            Some(self.span.start)
        }
    }

    pub(super) fn anchor(&self, raw: &str, offset: usize) -> Option<usize> {
        if !raw.is_char_boundary(offset) {
            return None;
        }
        if let Some((span, index)) = self.anchors.iter().find(|(span, _)| span.contains(&offset)) {
            let advance = if raw[span.clone()].starts_with(['[', '!']) {
                0
            } else {
                raw[span.start..offset].chars().count()
            };
            return Some((*index + advance).min(self.chars));
        }
        self.span.contains(&offset).then_some(0)
    }
}
impl Page<'_> {
    fn click(&mut self, r: &Response, id: usize, offset: Option<usize>) {
        let middle = r.middle_clicked();
        if r.clicked() || middle {
            let mode = r.ctx.input(|i| {
                if i.modifiers.shift {
                    2
                } else if i.modifiers.command || middle {
                    1
                } else {
                    0
                }
            });
            self.next = Some((id, offset, mode))
        }
    }
    fn preview_target(&self, ui: &mut Ui, doc: &Document, id: usize, offset: Option<usize>) {
        let n = &self.app.g.nodes[id];
        let Some(excerpt) = fragment_excerpt(doc, id, &n.info.source, offset) else {
            self.app.preview(ui, id);
            return;
        };
        let origin = if id == doc.id {
            "Shown source"
        } else {
            "Indexed source"
        };
        ui.set_max_width(328.);
        ui.add(Label::new(RichText::new(&n.title).font(semibold(15.))).truncate());
        ui.add(
            Label::new(
                RichText::new(format!("{origin}  /  {}", n.path))
                    .size(12.)
                    .color(tokens().muted),
            )
            .truncate(),
        );
        ui.add_space(4.);
        ui.add(Label::new(RichText::new(excerpt).size(13.).color(tokens().secondary)).wrap());
    }

    fn label(
        &mut self,
        ui: &mut Ui,
        (doc, p): (&Document, &Paragraph),
        mut job: LayoutJob,
        mark: Option<usize>,
        width: f32,
        align: Align,
    ) {
        for s in &mut job.sections {
            s.format.font_id.size *= self.prefs.size / 16.;
            if s.format.font_id.family == FontFamily::Proportional {
                let size = s.format.font_id.size;
                s.format.font_id = match self.prefs.weight {
                    1 => semibold(size),
                    2 => FontId::new(size, FontFamily::Name("bold".into())),
                    _ => self.prefs.face.font(ui, size),
                };
            }
            s.format.extra_letter_spacing = self.prefs.tracking;
            let line = if p.heading.is_some() {
                s.format.font_id.size *= self.prefs.heading_scale;
                if width.is_finite() {
                    s.format.font_id.size = s
                        .format
                        .font_id
                        .size
                        .min((width * 0.09).max(1.5 * self.prefs.size));
                }
                s.format.extra_letter_spacing -= s.format.font_id.size * 0.022;
                1.26
            } else {
                self.prefs.line
            };
            s.format.line_height = Some(s.format.font_id.size * line);
        }
        if let Some(re) = self.pattern {
            find::highlight(&mut job, re)
        }
        job.wrap.max_width = width.max(24.);
        job.wrap.break_anywhere = false;
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let pad = if width.is_finite() {
            (width - galley.size().x).max(0.) * align.to_factor()
        } else {
            0.
        };
        let label = Label::new(galley.clone())
            .selectable(true)
            .sense(Sense::click());
        let response = if pad > 0. {
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.add(label)
            })
            .inner
        } else {
            ui.add(label)
        };
        if let Some(index) = mark {
            let caret = galley
                .pos_from_cursor(eframe::egui::text::CCursor::new(index))
                .translate(response.rect.min.to_vec2());
            let row = Rect::from_x_y_ranges(response.rect.x_range(), caret.y_range());
            ui.painter()
                .rect_filled(row, 2., Color32::from_rgba_unmultiplied(255, 196, 72, 45));
            ui.painter().vline(
                row.left(),
                row.y_range(),
                Stroke::new(2_f32, tokens().warning),
            );
            if self.scroll {
                ui.scroll_to_rect(row, Some(Align::Center))
            }
        }
        if let Some(task) = &p.task {
            let caret = galley.pos_from_cursor(eframe::egui::text::CCursor::new(task.character));
            let size = self.prefs.size;
            let center = response.rect.min + caret.center().to_vec2() + vec2(size * 0.5, 0.);
            let rect = Rect::from_center_size(center, Vec2::splat(size * 0.91));
            let interactive = task.editable && self.edit_revision.is_some() && ui.is_enabled();
            let hit = if interactive {
                let hit = ui
                    .interact(
                        rect.expand(3.),
                        response.id.with(("task", self.edit_revision, task.offset)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                hit.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Checkbox, true, task.done, p.job.text.trim())
                });
                if hit.clicked() {
                    self.toggle = Some(task.offset);
                }
                hit.hovered() || hit.has_focus()
            } else {
                false
            };
            let ink = tokens().lavender;
            if hit {
                ui.painter()
                    .rect_filled(rect.expand(3.), 5., tokens().purple_bg);
            }
            if task.done {
                ui.painter().rect_filled(rect, 3., ink);
                let d = size * 0.3;
                ui.painter().add(Shape::line(
                    vec![
                        center + vec2(-d, 0.),
                        center + vec2(-0.25 * d, 0.7 * d),
                        center + vec2(d, -0.72 * d),
                    ],
                    Stroke::new(size * 0.1, tokens().bg),
                ));
            } else {
                ui.painter().rect_stroke(
                    rect,
                    3.,
                    Stroke::new(if hit { 2.0_f32 } else { 1.35 }, ink),
                    StrokeKind::Inside,
                );
            }
        }
        // Keep pointer selection on the label while giving each link a Tab stop.
        for (k, (range, id)) in p.links.iter().enumerate() {
            let start = galley.pos_from_cursor(eframe::egui::text::CCursor::new(range.start));
            let end = galley.pos_from_cursor(eframe::egui::text::CCursor::new(range.end));
            let rect = start.union(end).translate(response.rect.min.to_vec2());
            let link = ui.interact(
                rect,
                response.id.with(("link", k)),
                Sense::focusable_noninteractive(),
            );
            link.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Link, true, &self.app.g.nodes[*id].title)
            });
            if link.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    2.,
                    Stroke::new(1_f32, tokens().accent),
                    StrokeKind::Outside,
                );
                if p.fragments[k].is_some() && ui.is_rect_visible(rect) && !response.hovered() {
                    link.show_tooltip_ui(|ui| self.preview_target(ui, doc, *id, p.fragments[k]));
                }
                if ui.input(|input| input.key_pressed(Key::Enter)) {
                    self.next = Some((*id, p.fragments[k], commands::open_mode(ui.ctx())));
                }
            }
        }
        if let Some(pos) = response.hover_pos() {
            let local = pos - response.rect.min;
            let mut start = 0;
            for row in &galley.rows {
                if row.rect().contains(local.to_pos2()) {
                    let x = local.x - row.pos.x;
                    if let Some((k, (_, id))) =
                        p.links.iter().enumerate().find(|(_, (range, _))| {
                            range.end > start
                                && range.start < start + row.glyphs.len()
                                && x >= row.x_offset(range.start.saturating_sub(start))
                                && x < row.x_offset(range.end - start)
                        })
                    {
                        let range = &p.links[k].0;
                        let left = response.rect.left() + row.pos.x;
                        ui.painter().hline(
                            left + row.x_offset(range.start.saturating_sub(start))
                                ..=left + row.x_offset(range.end - start),
                            response.rect.top() + row.max_y() - 2.,
                            Stroke::new(1_f32, tokens().lavender),
                        );
                        self.click(&response, *id, p.fragments[k]);
                        response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(|ui| self.preview_target(ui, doc, *id, p.fragments[k]));
                    }
                    break;
                }
                start += row.char_count_including_newline();
            }
        }
    }
    fn quote(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        p: &Paragraph,
        kind: &str,
        fold: Option<bool>,
        body: &[Paragraph],
    ) {
        let conflict = kind == "warning" && p.job.text.starts_with("Orin conflict");
        let (icon, color) = match kind {
            _ if conflict => (Icon::Warning, tokens().warning),
            "warning" | "caution" | "attention" => (Icon::Warning, tokens().warning),
            "failure" | "fail" | "danger" | "error" | "bug" | "missing" => {
                (Icon::Warning, tokens().error)
            }
            "success" | "check" | "done" => (Icon::Check, tokens().success),
            "tip" | "hint" | "important" | "summary" | "tldr" | "abstract" => {
                (Icon::Info, tokens().success)
            }
            "question" | "help" | "faq" => (Icon::Info, tokens().warning),
            "todo" => (Icon::Check, tokens().info),
            "example" => (Icon::Code, tokens().lavender),
            "quote" | "cite" | "" => (Icon::Book, tokens().secondary),
            "info" => (Icon::Info, tokens().info),
            _ => (Icon::Info, tokens().lavender),
        };
        let selected = self.scroll && self.mark.is_some_and(|m| p.span.contains(&m));
        let key = ui.id().with("fold");
        let mut open = selected
            || ui
                .data(|d| d.get_temp::<bool>(key))
                .unwrap_or(fold.unwrap_or(true));
        let response = egui_frame(color.gamma_multiply(0.065), 12)
            .corner_radius(8)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.;
                if !kind.is_empty() {
                    ui.horizontal(|ui| {
                        glyph(ui, icon, color);
                        let width = (ui.available_width() - 32.).max(40.);
                        ui.allocate_ui_with_layout(
                            vec2(width, 24.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let mut job = p.job.clone();
                                for section in &mut job.sections {
                                    section.format.font_id = semibold(15.);
                                    if section.format.color != tokens().lavender {
                                        section.format.color = color
                                    }
                                }
                                self.label(ui, (doc, p), job, None, width, Align::Min);
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(
                                ui,
                                if open {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                if open {
                                    "Collapse callout"
                                } else {
                                    "Expand callout"
                                },
                            )
                            .clicked()
                            {
                                open = !open;
                            }
                        });
                    });
                }
                if open {
                    self.blocks(ui, doc, body);
                    if conflict {
                        if let Some(i) = self.app.g.nodes[..self.app.g.notes]
                            .iter()
                            .position(|n| n.path.eq_ignore_ascii_case("_meta/Conflicts.md"))
                        {
                            let r = ui.link("Inspect conflict register");
                            self.click(&r, i, None)
                        }
                    }
                }
            })
            .response;
        ui.data_mut(|d| d.insert_temp(key, open));
        ui.painter().vline(
            response.rect.left() + 1.,
            response.rect.y_range().shrink(6.),
            Stroke::new(2_f32, color.gamma_multiply(0.75)),
        );
        if selected
            && !body
                .iter()
                .any(|b| self.mark.is_some_and(|m| b.anchor(&doc.raw, m).is_some()))
        {
            response.scroll_to_me(Some(Align::Center))
        }
    }
    fn code(&mut self, ui: &mut Ui, (doc, p): (&Document, &Paragraph), mark: Option<usize>) {
        let Block::Code {
            language: lang,
            syntax,
        } = &p.kind
        else {
            return;
        };
        let prefs = self.prefs;
        let key = ui.id().with(("code", prefs.numbers, prefs.wrap));
        let (mut open, mut numbers, mut wrap) =
            ui.data(|d| d.get_temp(key))
                .unwrap_or((true, prefs.numbers, prefs.wrap));
        if self.scroll && mark.is_some() {
            open = true;
        }
        egui_frame(tokens().panel, 0)
            .stroke(Stroke::new(1_f32, tokens().border))
            .corner_radius(8)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(4., 8.);
                ui.horizontal(|ui| {
                    if icon_button(
                        ui,
                        if open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        if open { "Collapse code" } else { "Expand code" },
                    )
                    .clicked()
                    {
                        open = !open;
                    }
                    let compact = ui.available_width() < 235.;
                    let w = (ui.available_width() - if compact { 70. } else { 154. }).max(24.);
                    ui.allocate_ui_with_layout(
                        vec2(w, 24.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(if lang.is_empty() { "Code" } else { lang })
                                        .font(medium(13.))
                                        .color(tokens().secondary),
                                )
                                .truncate(),
                            );
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Copy, "Copy code").clicked() {
                            ui.ctx().copy_text(p.job.text.clone())
                        }
                        if compact {
                            let more = icon_button(ui, Icon::More, "Code options");
                            ui_popup_menu(
                                &more,
                                Some(200.),
                                PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui_menu_toggle(ui, "Line numbers", &mut numbers);
                                    ui_menu_toggle(ui, "Wrap code", &mut wrap);
                                },
                            );
                        } else {
                            if ui_chip_button(ui, "Wrap", wrap).clicked() {
                                wrap = !wrap;
                            }
                            if ui_chip_button(ui, "Lines", numbers).clicked() {
                                numbers = !numbers;
                            }
                        }
                    });
                });
                if open {
                    ui.painter().hline(
                        ui.max_rect().x_range(),
                        ui.next_widget_position().y - 4.,
                        Stroke::new(1_f32, tokens().border),
                    );
                    let job = syntax[usize::from(numbers)]
                        .get_or_init(|| code::syntax(lang, &p.job.text, numbers))
                        .clone();
                    let mark = mark.map(|m| {
                        if numbers {
                            let lines =
                                p.job.text.chars().take(m).filter(|&c| c == '\n').count() + 1;
                            m + lines * (p.job.text.lines().count().to_string().len() + 3)
                        } else {
                            m
                        }
                    });
                    if wrap {
                        self.label(ui, (doc, p), job, mark, ui.available_width(), Align::Min)
                    } else {
                        ScrollArea::horizontal().id_salt("lines").show(ui, |ui| {
                            self.label(ui, (doc, p), job, mark, f32::INFINITY, Align::Min)
                        });
                    }
                }
            });
        ui.data_mut(|d| d.insert_temp(key, (open, numbers, wrap)));
    }
    pub fn document(&mut self, ui: &mut Ui, doc: &Document) {
        self.document_with_source(ui, doc, false);
    }

    pub(super) fn document_with_source(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        split: bool,
    ) -> Option<usize> {
        let mut jump = None;
        let revision = self.edit_revision.filter(|_| split);
        let secondary = revision.is_some() && ui.input(|i| i.pointer.secondary_clicked());
        let reveal = reveal_path(doc, self.mark.filter(|_| self.scroll));
        let mut hidden = None;
        for (k, p) in doc.paragraphs.iter().enumerate() {
            if let Some(pos) = p.heading {
                let depth = heading_depth(doc, pos);
                if hidden.is_some_and(|d| depth > d) {
                    continue;
                }
                let id = ui.id().with(("fold", doc.id, pos));
                let mut folded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                if folded && reveal.contains(&pos) {
                    folded = false;
                }
                // A fold affordance lives in the margin and must not advance the
                // reading cursor or change the next heading's alignment.
                let center = ui.next_widget_position()
                    + vec2(-12., 8. + self.prefs.size * self.prefs.heading_scale * 0.9);
                let rect = Rect::from_center_size(center, vec2(21., 22.));
                let fold = ui
                    .interact(rect, id, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if fold.hovered() || fold.has_focus() {
                    ui.painter().rect_filled(rect, 4., tokens().hover);
                }
                draw_icon(
                    ui,
                    center,
                    if folded {
                        Icon::ChevronRight
                    } else {
                        Icon::ChevronDown
                    },
                    tokens().secondary,
                );
                if fold
                    .on_hover_text(if folded {
                        "Expand section"
                    } else {
                        "Collapse section"
                    })
                    .clicked()
                {
                    folded = !folded;
                }
                ui.data_mut(|d| d.insert_temp(id, folded));
                hidden = folded.then_some(depth);
            } else if hidden.is_some() {
                continue;
            }
            if let Some(pos) = p.heading {
                if ui.next_widget_position().y <= ui.clip_rect().top() + 30. {
                    self.visible = Some(pos)
                }
            }
            // Embedded media can finish decoding and change its height off screen.
            let dynamic = matches!(p.kind, Block::Embed { .. } | Block::Quote { .. });
            if !dynamic && !self.scroll && self.layout.skip(ui, k) {
                continue;
            }
            let r = ui.push_id(k, |ui| self.block(ui, doc, p));
            self.layout.measure(k, r.response.rect.height());
            // Observe the outer block without overlaying a click target on selectable
            // labels, task boxes or links. Embedded notes use the parent's embed span.
            if let Some(revision) = revision {
                let Some(offset) = p.source_start().filter(|&m| doc.raw.is_char_boundary(m)) else {
                    continue;
                };
                let id = ui.id().with(("edit-source", doc.id, revision, offset));
                let clicked =
                    secondary && ui.is_enabled() && ui.rect_contains_pointer(r.response.rect);
                if clicked || Popup::is_id_open(ui.ctx(), id) {
                    Popup::context_menu(&r.response)
                        .id(id)
                        .open_memory(clicked.then_some(SetOpenCommand::Bool(true)))
                        .show(|ui| {
                            if ui.button("Edit source here").clicked() {
                                jump = Some(offset);
                                ui.close();
                            }
                        });
                }
            }
        }
        jump
    }
    pub fn blocks(&mut self, ui: &mut Ui, doc: &Document, blocks: &[Paragraph]) {
        for (k, p) in blocks.iter().enumerate() {
            ui.push_id(k, |ui| self.block(ui, doc, p));
        }
    }
    fn block(&mut self, ui: &mut Ui, doc: &Document, p: &Paragraph) {
        let mark = self.mark.and_then(|m| p.anchor(&doc.raw, m));
        if p.heading.is_some() {
            ui.add_space(8.);
        }
        match &p.kind {
            Block::Cell(parts) => self.blocks(ui, doc, parts),
            Block::Text => self.label(
                ui,
                (doc, p),
                p.job.clone(),
                mark,
                ui.available_width(),
                Align::Min,
            ),
            Block::Rule => {
                let rule = ui.separator();
                if self.scroll && mark.is_some() {
                    rule.scroll_to_me(Some(Align::Center));
                }
            }
            Block::Quote { kind, fold, body } => self.quote(ui, doc, p, kind, *fold, body),
            Block::Code { .. } => self.code(ui, (doc, p), mark),
            Block::Table { align, rows } => self.table(ui, doc, p, align, rows),
            Block::Embed {
                attachment,
                target,
                label,
                fragment,
                content,
            } => {
                if self.scroll && mark.is_some() {
                    ui.scroll_to_cursor(Some(Align::Center))
                }
                if let Some(path) = attachment {
                    media::show_path(ui, self.app, path);
                    return;
                }
                match target {
                    Some(j) if *j < self.app.g.notes => {
                        egui_frame(tokens().panel, 12).show(ui, |ui| {
                            let r = ui.link(label);
                            self.click(&r, *j, section(&self.app.g, *j, fragment).map(|r| r.start));
                            if let Some(child) = content {
                                let saved = (self.mark.take(), self.pattern.take(), self.visible);
                                self.blocks(ui, child, &child.paragraphs);
                                (self.mark, self.pattern, self.visible) = saved
                            } else {
                                ui.weak(
                                    "Section unavailable, recursive link or embed limit reached",
                                );
                            }
                        });
                    }
                    Some(j) => media::show(ui, self.app, *j),
                    None => {
                        egui_frame(tokens().panel, 8)
                            .corner_radius(8)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    glyph(ui, Icon::Warning, tokens().warning);
                                    ui.add(
                                        Label::new(format!("Attachment unavailable · {label}"))
                                            .wrap()
                                            .selectable(true),
                                    );
                                });
                                ui.weak(
                                    "Check the link in the source note or refresh the space index.",
                                );
                            });
                    }
                }
            }
        }
    }
}

fn heading_depth(doc: &Document, pos: usize) -> usize {
    doc.raw[pos..].bytes().take_while(|&b| b == b'#').count()
}

fn reveal_path(doc: &Document, mark: Option<usize>) -> Vec<usize> {
    let Some(mark) = mark.filter(|&m| m < doc.raw.len() && doc.raw.is_char_boundary(m)) else {
        return Vec::new();
    };
    let mut path = Vec::new();
    let mut depth = usize::MAX;
    for pos in doc.paragraphs.iter().rev().filter_map(|p| p.heading) {
        if pos <= mark {
            let level = heading_depth(doc, pos);
            if level < depth {
                path.push(pos);
                depth = level;
            }
        }
    }
    path
}

fn fragment_excerpt(
    doc: &Document,
    target: usize,
    indexed: &str,
    offset: Option<usize>,
) -> Option<String> {
    let source = if target == doc.id {
        doc.raw.as_str()
    } else {
        indexed
    };
    let start = offset?;
    let tail = source.get(start..)?;
    let end = tail.char_indices().nth(240).map_or(tail.len(), |(i, _)| i);
    let mut lines = tail[..end].lines();
    let mut excerpt = lines.next()?.trim().to_owned();
    for line in lines.map(str::trim).filter(|s| !s.is_empty()).take(3) {
        let rest = line.trim_start_matches('#');
        if rest.len() != line.len() && (rest.is_empty() || rest.starts_with([' ', '\t'])) {
            break;
        }
        if !excerpt.is_empty() {
            excerpt.push('\n');
        }
        excerpt.push_str(line);
    }
    (!excerpt.is_empty()).then_some(excerpt)
}

#[test]
fn jumps_reveal_only_the_target_branch() {
    let raw = "intro\n## A\n### Old\n## B\n### New\n#### Deep\nénd\n## C";
    let [a, old, b, new, deep, c] =
        ["## A", "### Old", "## B", "### New", "#### Deep", "## C"].map(|s| raw.find(s).unwrap());
    let doc = Document {
        id: 0,
        raw: raw.to_owned(),
        paragraphs: [a, old, b, new, deep, c]
            .into_iter()
            .map(|pos| Paragraph {
                heading: Some(pos),
                ..Default::default()
            })
            .collect(),
    };
    let at = raw.find('é').unwrap();
    assert_eq!(reveal_path(&doc, Some(at)), [deep, new, b]);
    assert_eq!(reveal_path(&doc, Some(c)), [c]);
    assert_eq!(reveal_path(&doc, Some(old)), [old, a]);
    for miss in [None, Some(0), Some(at + 1), Some(raw.len())] {
        assert!(reveal_path(&doc, miss).is_empty());
    }
}

#[test]
fn fragment_excerpt_uses_displayed_snapshot_and_bounds() {
    let doc = Document {
        id: 2,
        raw: "## Changed\n\nDraft text\n## Next\nNot here".into(),
        paragraphs: Vec::new(),
    };
    let saved = "## Old\nSaved";
    assert_eq!(
        fragment_excerpt(&doc, 2, saved, Some(0)).as_deref(),
        Some("## Changed\nDraft text")
    );
    assert_eq!(
        fragment_excerpt(&doc, 3, saved, Some(0)).as_deref(),
        Some(saved)
    );
    for offset in [None, Some(1), Some(2), Some(99)] {
        assert!(fragment_excerpt(&doc, 3, "é", offset).is_none());
    }
    let long = "é".repeat(300);
    assert_eq!(
        fragment_excerpt(&doc, 3, &long, Some(0))
            .unwrap()
            .chars()
            .count(),
        240
    );
}
