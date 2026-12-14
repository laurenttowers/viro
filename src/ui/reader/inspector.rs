use super::*;

fn property(ui: &mut Ui, key: &str, add_value: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        let label_width = (width * 0.36).min(120.);
        ui.allocate_ui_with_layout(vec2(label_width, 20.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(label_width);
            ui.add(Label::new(RichText::new(key).size(12.).color(tokens().muted)).wrap());
        });
        ui.vertical(|ui| {
            ui.set_width(ui.available_width().max(24.));
            add_value(ui);
        });
    });
    let x = ui.max_rect().x_range();
    ui.painter().hline(
        x,
        ui.next_widget_position().y - 3.,
        Stroke::new(1_f32, tokens().subtle),
    );
}

/// An inline property edit in progress, kept in egui memory per note.
#[derive(Clone)]
struct PropertyEdit {
    key: String,
    buffer: String,
    focus: bool,
}

enum PropertyOutcome {
    Keep,
    Commit,
    Cancel,
}

fn edit_property(ui: &mut Ui, edit: &mut PropertyEdit) -> PropertyOutcome {
    let r = ui.add(
        TextEdit::singleline(&mut edit.buffer)
            .desired_width(f32::INFINITY)
            .font(TextStyle::Body),
    );
    if std::mem::take(&mut edit.focus) {
        r.request_focus();
        return PropertyOutcome::Keep;
    }
    if r.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            PropertyOutcome::Cancel
        } else {
            PropertyOutcome::Commit
        }
    } else {
        PropertyOutcome::Keep
    }
}

impl App {
    pub(in crate::ui) fn note_properties(&mut self, ui: &mut Ui, i: usize) {
        let graph = self.g.clone();
        let n = &graph.nodes[i];
        ui.visuals_mut().widgets.noninteractive.fg_stroke.color = tokens().text;
        ui.spacing_mut().item_spacing = vec2(8., 10.);
        ui.add_space(4.);
        property(ui, "Domain", |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.), Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.5, n.color());
                ui.add(Label::new(RichText::new(&n.domain).color(tokens().text)).wrap());
            });
        });
        if n.info.modified > 0 {
            property(ui, "Modified", |ui| {
                ui.label(collections::date(n.info.modified));
            });
        }
        property(ui, "References", |ui| {
            ui.label(format!(
                "{} in  ·  {} out",
                n.incoming.len(),
                n.outgoing.len()
            ));
        });
        if self.enabled(Contribution::Words) {
            property(ui, "Reading time", |ui| {
                ui.label(format!(
                    "{} min",
                    n.info.words.div_ceil(self.reading_speed()).max(1)
                ));
            });
        }
        if !n.info.tags.is_empty() {
            property(ui, "Tags", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4., 4.);
                    for tag in &n.info.tags {
                        badge(ui, tag, tokens().lavender);
                    }
                });
            });
        }
        // Show the working draft when one exists, so an edit is visible at once.
        let draft = self.author.draft_text(&n.path).map(str::to_owned);
        let source = draft.as_deref().unwrap_or(&n.info.source);
        let scan = self
            .author
            .can_edit(&n.path)
            .then(|| frontmatter::inspect(source));
        let edit_id = Id::new(("viro-property-edit", &n.path));
        let mut editing = ui.data(|d| d.get_temp::<PropertyEdit>(edit_id));
        let mut editing_seen = false;
        let mut commit = None;
        for (key, value) in search::properties(source) {
            if key == "tags" && !n.info.tags.is_empty() {
                continue;
            }
            let status = scan
                .as_ref()
                .map(|scan| scan.writable(&key).map(|s| s.text.clone()));
            property(ui, &key, |ui| {
                match (&status, editing.as_mut().filter(|e| e.key == key)) {
                    (Some(Ok(current)), Some(edit)) => {
                        editing_seen = true;
                        match edit_property(ui, edit) {
                            PropertyOutcome::Keep => {}
                            PropertyOutcome::Cancel => editing = None,
                            PropertyOutcome::Commit => {
                                if edit.buffer != *current {
                                    commit = Some((key.clone(), edit.buffer.clone()));
                                }
                                editing = None;
                            }
                        }
                        return;
                    }
                    (Some(Ok(current)), _) => {
                        let text = if value.is_empty() {
                            RichText::new("Empty").color(tokens().muted)
                        } else {
                            RichText::new(&value)
                        };
                        let r = ui
                            .add(Label::new(text).wrap().sense(Sense::click()))
                            .on_hover_cursor(CursorIcon::Text)
                            .on_hover_text("Click to edit · Enter to save · Esc to cancel");
                        if r.clicked() {
                            editing_seen = true;
                            editing = Some(PropertyEdit {
                                key: key.clone(),
                                buffer: current.clone(),
                                focus: true,
                            });
                        }
                    }
                    (Some(Err(reason)), _) => {
                        ui.add(Label::new(&value).wrap().selectable(true))
                            .on_hover_text(*reason);
                    }
                    (None, _) => {
                        ui.add(Label::new(&value).wrap().selectable(true));
                    }
                }
                if value.contains("[[") {
                    let key = Id::new("viro-reader-documents");
                    let docs = ui
                        .data(|d| d.get_temp::<Documents>(key))
                        .filter(|d| d.snapshot.ptr_eq(&Arc::downgrade(&graph)))
                        .unwrap_or_else(|| Documents::new(&graph));
                    let index = docs.index.clone();
                    ui.data_mut(|d| d.insert_temp(key, docs));
                    for target in value
                        .split("[[")
                        .skip(1)
                        .filter_map(|s| s.split_once("]]").map(|pair| pair.0))
                    {
                        let path = target.split(['|', '#']).next().unwrap_or("").trim();
                        let Some(j) = index.resolve(i, true, path).filter(|&j| j < graph.notes)
                        else {
                            continue;
                        };
                        if ui.link(&graph.nodes[j].title).clicked() {
                            self.open_note(j, None, commands::open_mode(ui.ctx()))
                        }
                    }
                }
            });
        }
        ui.data_mut(|d| match editing.filter(|_| editing_seen) {
            Some(edit) => d.insert_temp(edit_id, edit),
            None => d.remove::<PropertyEdit>(edit_id),
        });
        if let Some((key, value)) = commit {
            let path = n.path.clone();
            if let Err(e) = self.edit_frontmatter(&path, false, |src| {
                frontmatter::replace_scalar(src, &key, &value)
            }) {
                self.platform.warning(&e);
            }
        }
    }

    pub(in crate::ui) fn note_outline(&mut self, ui: &mut Ui, i: usize) {
        let g = self.g.clone();
        let n = &g.nodes[i];
        let headings = &n.info.headings;
        if headings.is_empty() {
            ui.label(RichText::new("This note has no headings.").color(tokens().secondary));
            return;
        }
        filter_field(ui, &mut self.nav.outline, "Filter headings");
        ui.add_space(4.);
        ui.spacing_mut().item_spacing = vec2(2., 1.);
        let query = self.nav.outline.to_lowercase();
        let mut hidden = usize::MAX;
        let mut count = 0;
        for (k, &pos) in headings.iter().enumerate() {
            let line = n.info.source[pos..].lines().next().unwrap_or_default();
            let title = line.trim_start_matches('#');
            let depth = line.len() - title.len();
            let title = title.trim();
            if depth > hidden && query.is_empty() {
                continue;
            }
            hidden = usize::MAX;
            if !query.is_empty() && !title.to_lowercase().contains(&query) {
                continue;
            }
            count += 1;
            let key = (n.path.clone(), pos);
            let folded = self.ws.folded.contains(&key);
            let can_fold = headings.get(k + 1).is_some_and(|&p| {
                n.info.source[p..]
                    .bytes()
                    .take_while(|&b| b == b'#')
                    .count()
                    > depth
            });
            let active = self.reader.visible_heading == Some(pos);
            let indent = depth.saturating_sub(1).min(5) as f32 * 12.;
            let bg = ui.painter().add(Shape::Noop);
            let row = ui.horizontal(|ui| {
                ui.add_space(indent);
                if can_fold && query.is_empty() {
                    if icon_button(
                        ui,
                        if folded {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        },
                        if folded {
                            "Expand headings"
                        } else {
                            "Collapse headings"
                        },
                    )
                    .clicked()
                        && !self.ws.folded.remove(&key)
                    {
                        self.ws.folded.insert(key);
                    }
                } else {
                    ui.add_space(28.);
                }
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                child.add(
                    Label::new(
                        RichText::new(title)
                            .font(if depth == 1 || active {
                                semibold(13.)
                            } else {
                                FontId::proportional(13.)
                            })
                            .color(if active {
                                tokens().lavender
                            } else if depth == 1 {
                                tokens().text
                            } else {
                                tokens().secondary
                            }),
                    )
                    .selectable(false)
                    .truncate(),
                );
                r.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        active,
                        title,
                    )
                });
                let r = r
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(title);
                if r.clicked() {
                    self.open_note(i, Some(pos), 0)
                }
                studio_context_menu(&r, 252., |ui| {
                    if ui_menu_item(ui, Some(Icon::Link), "Copy heading link", "", false, true)
                        .clicked()
                    {
                        ui.ctx()
                            .copy_text(format!("[[{}#{title}]]", n.path.trim_end_matches(".md")));
                        ui.close()
                    }
                    if ui_menu_item(
                        ui,
                        Some(Icon::Split),
                        "Open section in split",
                        "",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.open_note(i, Some(pos), 2);
                        ui.close();
                    }
                    if ui_menu_item(
                        ui,
                        Some(Icon::Copy),
                        "Copy section Markdown",
                        "",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        let end = headings[k + 1..]
                            .iter()
                            .copied()
                            .find(|&start| {
                                n.info.source[start..]
                                    .bytes()
                                    .take_while(|&b| b == b'#')
                                    .count()
                                    <= depth
                            })
                            .unwrap_or(n.info.source.len());
                        ui.ctx().copy_text(n.info.source[pos..end].to_string());
                        ui.close();
                    }
                    if ui_menu_item(
                        ui,
                        Some(Icon::Bookmark),
                        "Bookmark heading",
                        "",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.ws.bookmarks.push(Bookmark {
                            name: title.into(),
                            page: Place {
                                view: View::Note,
                                path: n.path.clone(),
                                mark: Some(pos),
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                        ui.close()
                    }
                });
                r
            });
            let rect = row.response.rect;
            if active || row.inner.hovered() || row.inner.has_focus() {
                ui.painter().set(
                    bg,
                    squircle::shape(
                        rect,
                        [radius_sm(); 4],
                        if active {
                            tokens().selected
                        } else {
                            tokens().hover
                        },
                        Stroke::NONE,
                    ),
                );
            }
            for d in 0..depth.saturating_sub(1).min(5) {
                ui.painter().vline(
                    rect.left() + 14. + d as f32 * 12.,
                    rect.y_range().expand(0.5),
                    Stroke::new(1_f32, tokens().border),
                );
            }
            if active {
                ui.painter().vline(
                    rect.left() + 1.,
                    rect.y_range().shrink(5.),
                    Stroke::new(2_f32, tokens().accent),
                );
            }
            if folded {
                hidden = depth;
            }
        }
        if count == 0 {
            ui.weak("No matching headings.");
        }
    }
}

#[derive(Default)]
pub(super) struct LinksHeightCache {
    graph: std::sync::Weak<Graph>,
    note: Option<usize>,
    ends: Vec<f32>,
}

impl LinksHeightCache {
    fn ends(&mut self, g: &Arc<Graph>, i: usize, incoming: bool) -> &[f32] {
        let same_graph = self.graph.ptr_eq(&Arc::downgrade(g));
        if !same_graph || self.note != Some(i) {
            self.graph = Arc::downgrade(g);
            self.note = Some(i);
            self.ends.clear();
            let list = if incoming {
                &g.nodes[i].incoming
            } else {
                &g.nodes[i].outgoing
            };
            self.ends.reserve(list.len());
            let mut total = 0_f32;
            for &j in list {
                let occ = if incoming {
                    g.occurrences.get(&(j, i)).map_or(0, Vec::len)
                } else {
                    0
                };
                total += 52. + occ as f32 * 86.;
                self.ends.push(total);
            }
        }
        &self.ends
    }
}

impl App {
    pub(in crate::ui) fn note_links(&mut self, ui: &mut Ui, i: usize, incoming: bool) {
        let g = self.g.clone();
        let n = &g.nodes[i];
        let list = if incoming { &n.incoming } else { &n.outgoing };
        if list.is_empty() {
            ui.label(
                RichText::new(if incoming {
                    "No notes link here yet."
                } else {
                    "This note has no outgoing links."
                })
                .color(tokens().secondary),
            );
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let width = ui.available_width();
        let slot = usize::from(incoming);
        let origin_y = ui.next_widget_position().y;
        let clip = ui.clip_rect();
        let scroll_top = (clip.top() - origin_y).max(0.);
        let scroll_bottom = (clip.bottom() - origin_y).max(0.);
        let (first_group, total_height, prefix_height) = {
            let ends = self.reader.links_cache[slot].ends(&g, i, incoming);
            let total = ends.last().copied().unwrap_or(0.);
            let first = ends.partition_point(|&end| end <= scroll_top);
            let prefix = first.checked_sub(1).map_or(0., |k| ends[k]);
            (first, total, prefix)
        };
        if prefix_height > 0. {
            ui.allocate_space(vec2(0., prefix_height));
        }
        let mut cursor_y = prefix_height;
        for &j in &list[first_group..] {
            if cursor_y > scroll_bottom {
                break;
            }
            let other = &g.nodes[j];
            let positions = g
                .occurrences
                .get(&if incoming { (j, i) } else { (i, j) })
                .map_or(&[][..], Vec::as_slice);
            let group_height = 52.
                + if incoming {
                    positions.len() as f32 * 86.
                } else {
                    0.
                };
            let group_end = cursor_y + group_height;
            let header_visible = cursor_y + 52. > scroll_top && cursor_y <= scroll_bottom;
            let header_rect = if header_visible {
                let (rect, r) = ui.allocate_exact_size(vec2(width, 52.), Sense::click());
                row_fill(ui, &r, false);
                r.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &other.title)
                });
                let mut header = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(6., 4.)))
                        .layout(Layout::top_down(Align::Min)),
                );
                header.spacing_mut().item_spacing = vec2(6., 0.);
                header.horizontal(|ui| {
                    glyph(
                        ui,
                        if other.kind == Kind::Ghost {
                            Icon::Warning
                        } else {
                            Icon::File
                        },
                        other.color(),
                    );
                    ui.add(
                        Label::new(
                            RichText::new(&other.title)
                                .font(semibold(14.))
                                .color(tokens().text),
                        )
                        .truncate()
                        .selectable(false),
                    );
                });
                let folder = other
                    .path
                    .rsplit_once('/')
                    .map_or("Root", |(folder, _)| folder);
                header.add(
                    Label::new(RichText::new(folder).size(12.).color(tokens().muted))
                        .truncate()
                        .selectable(false),
                );
                if r.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_ui(|ui| self.preview(ui, j))
                    .clicked()
                {
                    if j < g.notes {
                        self.open_note(j, None, commands::open_mode(ui.ctx()));
                    } else {
                        if other.kind == Kind::Ghost {
                            self.filters.ghosts = true;
                        }
                        if other.kind == Kind::Attachment {
                            self.filters.attachments = true;
                        }
                        self.show_graph(false);
                        self.jump(j, None)
                    }
                    return;
                }
                rect
            } else {
                ui.allocate_space(vec2(width, 52.)).1
            };
            if incoming && !positions.is_empty() {
                let occ_origin = cursor_y + 52.;
                let first_occ = ((scroll_top - occ_origin).max(0.) / 86.).floor() as usize;
                let first_occ = first_occ.min(positions.len());
                if first_occ > 0 {
                    ui.allocate_space(vec2(0., first_occ as f32 * 86.));
                }
                let mut rendered = first_occ;
                for &pos in &positions[first_occ..] {
                    let occ_y = occ_origin + rendered as f32 * 86.;
                    if occ_y > scroll_bottom {
                        break;
                    }
                    rendered += 1;
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 86.), Sense::click());
                    row_fill(ui, &r, false);
                    let mut body = ui.new_child(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(8., 6.)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    let info = &other.info;
                    let line = info.lines.partition_point(|&start| start <= pos);
                    r.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            ui.is_enabled(),
                            format!("{} · Line {line}", other.title),
                        )
                    });
                    let h = info.headings.partition_point(|&start| start <= pos);
                    let heading = if h == 0 {
                        "Introduction"
                    } else {
                        heading(&info.source[info.headings[h - 1]..])
                    };
                    body.add(
                        Label::new(
                            RichText::new(format!("L{line}  ·  {heading}"))
                                .font(medium(12.))
                                .color(tokens().secondary),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    let excerpt = backlink_excerpt(&info.source, pos, body.available_width());
                    let galley = body.fonts_mut(|f| f.layout_job(excerpt));
                    body.add(Label::new(galley).selectable(false));
                    if r.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&other.path)
                        .clicked()
                    {
                        self.open_note(j, Some(pos), commands::open_mode(ui.ctx()));
                        return;
                    }
                }
                let remaining_occ = positions.len() - rendered;
                if remaining_occ > 0 {
                    ui.allocate_space(vec2(0., remaining_occ as f32 * 86.));
                }
            }
            ui.painter().hline(
                header_rect.x_range(),
                ui.next_widget_position().y,
                Stroke::new(1_f32, tokens().border),
            );
            cursor_y = group_end;
        }
        let trailing = total_height - cursor_y;
        if trailing > 0. {
            ui.allocate_space(vec2(0., trailing));
        }
    }
}

// The index stores the opening bracket's byte offset. Use that exact occurrence
// so repeated references, aliases and multibyte text remain distinguishable.
fn backlink_excerpt(source: &str, pos: usize, width: f32) -> LayoutJob {
    let before = source[..pos].rsplit('\n').next().unwrap_or("");
    let tail = source[pos..].lines().next().unwrap_or("");
    let start = before.char_indices().rev().nth(23).map_or(0, |(p, _)| p);
    let end = if tail.starts_with("[[") {
        tail.find("]]").map(|p| p + 2)
    } else {
        tail.find("](").map(|p| p + 1)
    }
    .unwrap_or(tail.len());
    let mut job = LayoutJob::default();
    let mut add = |s: &str, color: Color32, bg: Color32| {
        job.append(
            s,
            0.,
            TextFormat {
                font_id: FontId::proportional(13.),
                line_height: Some(18.),
                color,
                background: bg,
                ..Default::default()
            },
        );
    };
    if start > 0 {
        add("…", tokens().muted, Color32::TRANSPARENT);
    }
    add(
        before[start..].trim_start(),
        tokens().secondary,
        Color32::TRANSPARENT,
    );
    add(
        &tail[..end].chars().take(132).collect::<String>(),
        tokens().lavender,
        tokens().purple_bg,
    );
    add(
        &tail[end..].chars().take(120).collect::<String>(),
        tokens().secondary,
        Color32::TRANSPARENT,
    );
    job.wrap.max_width = width.max(40.);
    job.wrap.max_rows = 3;
    job
}

#[test]
fn excerpt_highlights_exact_repeated_reference() {
    let src = "Été [[A]] puis [[A]]";
    let job = backlink_excerpt(src, src.rfind("[[").unwrap(), 230.);
    let hit = job
        .sections
        .iter()
        .find(|s| s.format.color == tokens().lavender)
        .unwrap();
    assert_eq!(&job.text[hit.byte_range.clone()], "[[A]]");
    assert_eq!(hit.byte_range.end, src.len());
}
