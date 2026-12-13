use super::*;

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Search,
    Library,
    Folder,
    FolderOpen,
    File,
    Book,
    Bookmark,
    History,
    Tag,
    Graph,
    Database,
    Canvas,
    Activity,
    Settings,
    Back,
    Forward,
    ChevronDown,
    ChevronUp,
    ChevronRight,
    Expand,
    Collapse,
    Plus,
    Minus,
    Close,
    More,
    Copy,
    Pin,
    Split,
    Horizontal,
    Filter,
    Sort,
    Eye,
    Code,
    Link,
    External,
    Warning,
    Info,
    Check,
    Refresh,
    Clock,
    Layers,
    Fit,
    Pause,
    Play,
    Inspector,
}

pub fn draw_icon(ui: &Ui, c: Pos2, icon: Icon, color: Color32) {
    draw_scaled(ui, c, icon, color, 1.);
}
pub(super) fn draw_scaled(ui: &Ui, c: Pos2, icon: Icon, color: Color32, scale: f32) {
    let p = ui.painter();
    let s = Stroke::new(1.25_f32, color);
    let v = |x: f32, y: f32| c + vec2(x, y) * scale;
    let line = |points: &[(i8, i8)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| v(x as f32, y as f32)).collect(),
            s,
        ));
    };
    let ring = |x, y, r| {
        p.circle_stroke(v(x, y), r * scale, s);
    };
    let dot = |x, y| {
        p.circle_filled(v(x, y), 1.15 * scale, color);
    };
    let square = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(v(x, y), vec2(w, h) * scale),
            2.,
            s,
            StrokeKind::Middle,
        );
    };
    use Icon::*;
    match icon {
        Search => {
            ring(-1., -1., 5.2);
            line(&[(3, 3), (7, 7)])
        }
        Library => {
            for x in [-6, -3, 0] {
                line(&[(x, -6), (x, 6)])
            }
            line(&[(3, -6), (6, 6)])
        }
        Folder | FolderOpen => {
            line(&[(-7, 4), (-7, -5), (-2, -5), (0, -3), (6, -3), (6, 0)]);
            if matches!(icon, FolderOpen) {
                line(&[(-7, 5), (-5, 0), (7, 0), (5, 5), (-7, 5)])
            } else {
                line(&[(-7, 4), (-6, 5), (5, 5), (6, 4), (6, 0)])
            }
        }
        File => {
            line(&[(-5, 7), (-5, -7), (1, -7), (5, -3), (5, 7), (-5, 7)]);
            line(&[(1, -7), (1, -3), (5, -3)]);
            line(&[(-2, 1), (2, 1)]);
            line(&[(-2, 4), (1, 4)])
        }
        Book => line(&[
            (0, 6),
            (-3, 5),
            (-7, 5),
            (-7, -6),
            (-3, -6),
            (0, -5),
            (3, -6),
            (7, -6),
            (7, 5),
            (3, 5),
            (0, 6),
            (0, -5),
        ]),
        Bookmark => line(&[(-5, 7), (-5, -6), (5, -6), (5, 7), (0, 4), (-5, 7)]),
        History | Clock => {
            ring(0., 0., 6.);
            line(&[(0, -3), (0, 0), (3, 2)]);
            if matches!(icon, History) {
                line(&[(-7, -6), (-7, -2), (-3, -2)])
            }
        }
        Tag => {
            line(&[(-6, -6), (0, -6), (7, 1), (1, 7), (-6, 0), (-6, -6)]);
            dot(-2.5, -2.5)
        }
        Graph => {
            for (x, y) in [(-5., 4.), (5., 4.), (0., -5.)] {
                ring(x, y, 2.)
            }
            line(&[(-4, 2), (-1, -3)]);
            line(&[(4, 2), (1, -3)]);
            line(&[(-3, 4), (3, 4)])
        }
        Database => {
            p.add(Shape::ellipse_stroke(v(0., -4.5), vec2(6., 2.2), s));
            line(&[(-6, -4), (-6, 5), (-3, 6), (0, 7), (3, 6), (6, 5), (6, -4)]);
            line(&[(-6, 0), (-3, 1), (3, 1), (6, 0)])
        }
        Canvas => {
            square(-7., -6., 8., 6.);
            square(0., 1., 7., 6.);
            line(&[(-4, 0), (-4, 4), (0, 4)])
        }
        Activity => line(&[(-7, 0), (-4, 0), (-2, -6), (2, 6), (4, 0), (7, 0)]),
        Settings => {
            ring(0., 0., 2.);
            p.add(Shape::closed_line(
                (0..32)
                    .map(|i| {
                        c + Vec2::angled(i as f32 * std::f32::consts::PI / 16.)
                            * if i % 4 < 2 { 6.9 } else { 5.3 }
                    })
                    .collect(),
                s,
            ));
        }
        Back | Forward => {
            let d = if matches!(icon, Back) { 1 } else { -1 };
            line(&[(-d, -5), (-6 * d, 0), (-d, 5)]);
            line(&[(-6 * d, 0), (6 * d, 0)])
        }
        ChevronUp => line(&[(-4, 2), (0, -2), (4, 2)]),
        ChevronDown => line(&[(-4, -2), (0, 2), (4, -2)]),
        ChevronRight => line(&[(-2, -4), (2, 0), (-2, 4)]),
        Expand | Collapse | Inspector | Split | Horizontal => {
            square(-7., -6., 14., 12.);
            match icon {
                Horizontal => line(&[(-7, 0), (7, 0)]),
                Split => line(&[(0, -6), (0, 6)]),
                Inspector => line(&[(2, -6), (2, 6)]),
                _ => {
                    line(&[(-2, -6), (-2, 6)]);
                    let d = if matches!(icon, Expand) { 1 } else { -1 };
                    line(&[(2 - d, -2), (2 + d, 0), (2 - d, 2)])
                }
            }
        }
        Plus | Minus => {
            line(&[(-5, 0), (5, 0)]);
            if matches!(icon, Plus) {
                line(&[(0, -5), (0, 5)])
            }
        }
        Close => {
            line(&[(-4, -4), (4, 4)]);
            line(&[(-4, 4), (4, -4)])
        }
        More => {
            for x in [-5., 0., 5.] {
                dot(x, 0.)
            }
        }
        Copy => {
            square(-2., -2., 9., 9.);
            line(&[(-5, 3), (-6, 3), (-6, -6), (3, -6), (3, -5)])
        }
        Pin => {
            line(&[
                (-3, -6),
                (3, -6),
                (3, -1),
                (5, 2),
                (-5, 2),
                (-3, -1),
                (-3, -6),
            ]);
            line(&[(0, 2), (0, 7)])
        }
        Filter => {
            line(&[(-7, -4), (7, -4)]);
            line(&[(-5, 0), (5, 0)]);
            line(&[(-2, 4), (2, 4)])
        }
        Sort => {
            line(&[(-6, 2), (-3, 5), (0, 2)]);
            line(&[(-3, 5), (-3, -6)]);
            line(&[(1, -3), (4, -6), (7, -3)]);
            line(&[(4, -6), (4, 5)])
        }
        Eye => {
            line(&[
                (-7, 0),
                (-4, -3),
                (0, -4),
                (4, -3),
                (7, 0),
                (4, 3),
                (0, 4),
                (-4, 3),
                (-7, 0),
            ]);
            ring(0., 0., 1.7)
        }
        Code => {
            line(&[(-4, -4), (-7, 0), (-4, 4)]);
            line(&[(4, -4), (7, 0), (4, 4)]);
            line(&[(-2, 6), (2, -6)])
        }
        Link => {
            line(&[(-1, -2), (3, -6), (6, -6), (7, -3), (3, 1)]);
            line(&[(1, 2), (-3, 6), (-6, 6), (-7, 3), (-3, -1)]);
            line(&[(-3, 3), (3, -3)])
        }
        External => {
            line(&[(-1, -5), (-6, -5), (-6, 6), (5, 6), (5, 1)]);
            line(&[(1, -6), (6, -6), (6, -1)]);
            line(&[(-1, 1), (6, -6)])
        }
        Warning => {
            line(&[(0, -7), (7, 6), (-7, 6), (0, -7)]);
            line(&[(0, -2), (0, 1)]);
            dot(0., 3.6)
        }
        Info => {
            ring(0., 0., 6.5);
            dot(0., -3.);
            line(&[(0, -1), (0, 4)])
        }
        Check => line(&[(-6, 0), (-2, 4), (6, -5)]),
        Refresh => {
            line(&[(6, -6), (6, -2), (2, -2)]);
            line(&[
                (6, -2),
                (3, -5),
                (-2, -6),
                (-6, -2),
                (-6, 2),
                (-2, 6),
                (2, 6),
                (6, 2),
            ])
        }
        Layers => {
            line(&[(-7, -2), (0, -6), (7, -2), (0, 2), (-7, -2)]);
            line(&[(-7, 2), (0, 6), (7, 2)])
        }
        Fit => {
            for x in [-1, 1] {
                for y in [-1, 1] {
                    line(&[(x * 3, y * 6), (x * 6, y * 6), (x * 6, y * 3)])
                }
            }
        }
        Pause => {
            for x in [-3, 3] {
                line(&[(x, -6), (x, 6)])
            }
        }
        Play => line(&[(-4, -6), (6, 0), (-4, 6), (-4, -6)]),
    }
}
pub fn glyph(ui: &mut Ui, icon: Icon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(ICON_SIZE), Sense::hover());
    draw_icon(ui, rect.center(), icon, color)
}
pub fn row_fill(ui: &Ui, r: &Response, active: bool) {
    let t = ink(ui, r.id.with("over"), r.hovered(), HOVER_TIME);
    let fill = if r.is_pointer_button_down_on() {
        tokens().pressed
    } else if active {
        tokens().selected
    } else {
        tokens().hover.gamma_multiply(t)
    };
    let radius = tokens().radius.min(ROW_RADIUS);
    ui.painter().rect_filled(r.rect, radius, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect,
            radius,
            Stroke::new(1_f32, tokens().accent),
            StrokeKind::Inside,
        );
    }
}
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(CONTROL), Sense::click());
    row_fill(ui, &r, false);
    draw_icon(
        ui,
        rect.center(),
        icon,
        if r.hovered() {
            tokens().text
        } else {
            tokens().secondary
        },
    );
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), tip));
    r.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
}
pub fn icon_menu(ui: &mut Ui, icon: Icon, tip: &str, items: impl FnOnce(&mut Ui)) {
    let response = icon_button(ui, icon, tip);
    Popup::menu(&response).show(items);
}
pub fn badge(ui: &mut Ui, text: &str, color: Color32) {
    egui_frame(color.gamma_multiply(0.12), 0)
        .stroke(Stroke::new(1_f32, color.gamma_multiply(0.18)))
        .corner_radius(tokens().radius.min(9))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.add(Label::new(RichText::new(text).color(color).font(medium(11.5))).truncate());
        });
}
pub fn page_mark(ui: &mut Ui, icon: Icon) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.), Sense::hover());
    ui.painter()
        .rect_filled(rect, tokens().radius.min(10), tokens().purple_bg);
    draw_icon(ui, rect.center(), icon, tokens().lavender);
}

pub fn brand(ui: &mut Ui, size: f32) {
    let dark = ui.visuals().dark_mode;
    let hero = size >= 60.;
    let id = Id::new(("viro-mark", dark, hero));
    let tex = ui.data_mut(|data| data.get_temp::<TextureHandle>(id));
    let tex = tex.unwrap_or_else(|| {
        let tex = ui.ctx().load_texture(
            if dark { "Viro" } else { "Viro-light" },
            ColorImage::from_rgba_unmultiplied(
                [128, 128],
                &if hero {
                    crate::mark::engraved(128, dark)
                } else {
                    crate::mark::glyph_pixels(128, dark)
                },
            ),
            TextureOptions::LINEAR,
        );
        ui.data_mut(|data| data.insert_temp(id, tex.clone()));
        tex
    });
    ui.image((tex.id(), Vec2::splat(size)));
}
pub fn caption(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(medium(11.)).color(tokens().muted));
}
pub fn field(ui: &mut Ui, text: &mut String, hint: &str, id: Id) -> Response {
    search_input(ui, text, hint, id, false)
}

/// Single-line filters share the search frame. Keep a clear action inside a populated
/// filter so clearing text cannot be mistaken for clearing a collection selection.
pub(super) fn filter_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    search_input(ui, text, hint, ui.next_auto_id().with(hint), true)
}

pub(super) fn edit_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let id = ui.next_auto_id().with(hint);
    let edge = if ui.memory(|m| m.has_focus(id)) {
        tokens().accent
    } else {
        tokens().strong
    };
    egui_frame(tokens().input, 0)
        .stroke(Stroke::new(1_f32, edge))
        .inner_margin(Margin::symmetric(7, 4))
        .corner_radius(tokens().radius.min(7))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(text)
                    .id(id)
                    .font(FontId::proportional(LABEL))
                    .frame(false)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner
}

fn search_input(ui: &mut Ui, text: &mut String, hint: &str, id: Id, clearable: bool) -> Response {
    let focus = ui.memory(|m| m.has_focus(id));
    let w = ui.available_width();
    egui_frame(tokens().input, 0)
        .stroke(Stroke::new(
            1_f32,
            if focus {
                tokens().accent
            } else {
                tokens().border
            },
        ))
        .corner_radius(tokens().radius.min(11))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.set_width((w - 20.).max(30.));
            ui.horizontal(|ui| {
                glyph(ui, Icon::Search, tokens().muted);
                let clear = clearable && !text.is_empty() && ui.available_width() >= 78.;
                // TextEdit's desired width excludes its own margins.
                let margin = Margin::symmetric(4, 2);
                let reserve = if clear {
                    CONTROL + ui.spacing().item_spacing.x
                } else {
                    0.
                };
                let width = ui.available_width() - margin.sum().x - reserve;
                let mut syntax = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
                    let mut job = text::LayoutJob::default();
                    let font = FontId::proportional(18.);
                    for word in text.as_str().split_inclusive(char::is_whitespace) {
                        let len = word
                            .find(':')
                            .filter(|&i| {
                                matches!(
                                    &word[..i],
                                    "tag"
                                        | "task"
                                        | "task-todo"
                                        | "task-done"
                                        | "file"
                                        | "path"
                                        | "alias"
                                        | "heading"
                                        | "section"
                                        | "block"
                                        | "line"
                                        | "content"
                                        | "code"
                                        | "match-case"
                                        | "ignore-case"
                                )
                            })
                            .map_or(0, |i| i + 1);
                        for (part, color) in [
                            (&word[..len], tokens().lavender),
                            (&word[len..], tokens().text),
                        ] {
                            if !part.is_empty() {
                                job.append(part, 0., TextFormat::simple(font.clone(), color));
                            }
                        }
                    }
                    if job.sections.is_empty() {
                        job =
                            text::LayoutJob::simple_singleline(String::new(), font, tokens().text);
                    }
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let mut edit = TextEdit::singleline(text);
                if id == Id::new("note search") {
                    edit = edit.font(FontId::proportional(18.)).layouter(&mut syntax);
                }
                let mut response = ui.add(
                    edit.id(id)
                        .frame(false)
                        .margin(margin)
                        .hint_text(hint)
                        .desired_width(width.max(1.)),
                );
                if clear && icon_button(ui, Icon::Close, "Clear text").clicked() {
                    text.clear();
                    response.mark_changed();
                    response.request_focus();
                }
                response
            })
            .inner
        })
        .inner
}
pub(super) fn context_heading(ui: &mut Ui, title: &str, actions: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(CONTROL);
        ui.add_space(7.);
        caption(ui, title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            actions(ui);
        });
    });
}

pub(super) fn context_hint(ui: &mut Ui, hint: &str) {
    egui_frame(Color32::TRANSPARENT, 7).show(ui, |ui| {
        ui.add(
            Label::new(
                RichText::new(hint)
                    .font(FontId::proportional(META))
                    .color(tokens().muted),
            )
            .wrap(),
        );
    });
}

/// Reserve the trailing column before truncating the label or its secondary line.
pub(super) fn context_row(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    count: Option<usize>,
    active: bool,
) -> Response {
    let height = if subtitle.is_empty() { 28. } else { 42. };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return r;
    }
    row_fill(ui, &r, active);
    let ink = if active || r.hovered() {
        tokens().text
    } else {
        tokens().secondary
    };
    draw_icon(
        ui,
        rect.left_center() + vec2(16., 0.),
        icon,
        if active {
            tokens().lavender
        } else {
            tokens().muted
        },
    );
    let mut text = rect.with_min_x(rect.left() + 28.);
    if let Some(n) = count {
        let bounds = ui.painter().text(
            rect.right_center() - vec2(9., 0.),
            Align2::RIGHT_CENTER,
            n.to_string(),
            FontId::proportional(META),
            if active {
                tokens().secondary
            } else {
                tokens().muted
            },
        );
        text.max.x = bounds.left() - 4.;
    }
    if !subtitle.is_empty() {
        search::draw(ui, text, 21., subtitle, tokens().muted, META, 1);
    }
    search::draw(
        ui,
        text,
        if subtitle.is_empty() { 5. } else { 2. },
        title,
        ink,
        LABEL,
        1,
    );
    r.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, title)
    });
    r.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn nav_row(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    hint: &str,
    active: bool,
    height: f32,
) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    row_fill(ui, &r, active);
    let wide = rect.width() > 120.;
    let c = if active || r.hovered() {
        tokens().text
    } else {
        tokens().secondary
    };
    let center = if wide {
        rect.left_center() + vec2(17., 0.)
    } else {
        rect.center()
    };
    if active {
        ui.painter()
            .circle_filled(center, 11., tokens().accent.gamma_multiply(0.13));
    }
    draw_icon(ui, center, icon, if active { tokens().lavender } else { c });
    let mut truncated = false;
    if wide {
        let label_rect = ui
            .painter()
            .with_clip_rect(ui.clip_rect().intersect(rect.shrink2(vec2(6., 0.))))
            .text(
                rect.left_center() + vec2(36., 0.),
                Align2::LEFT_CENTER,
                label,
                if active {
                    medium(13.)
                } else {
                    FontId::proportional(13.)
                },
                c,
            );
        truncated = label_rect.right() > rect.right() - 6.;
        let font = FontId::proportional(META);
        if !hint.is_empty()
            && ui
                .painter()
                .layout_no_wrap(hint.into(), font.clone(), tokens().muted)
                .size()
                .x
                + label_rect.right()
                + 18.
                <= rect.right()
        {
            ui.painter().text(
                rect.right_center() - vec2(10., 0.),
                Align2::RIGHT_CENTER,
                hint,
                font,
                tokens().muted,
            );
        }
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let r = r.on_hover_cursor(CursorIcon::PointingHand);
    if wide && !truncated {
        r
    } else if hint.is_empty() {
        r.on_hover_text(label)
    } else {
        r.on_hover_text(format!("{label}   {hint}"))
    }
}

/// Keep frequent choices one click away while they fit on the current toolbar line.
pub(super) fn view_choices<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &'static str,
    value: &mut T,
    options: &[(T, &str)],
    tip: &str,
) -> bool {
    let font = TextStyle::Button.resolve(ui.style());
    let gap = ui.spacing().item_spacing.x + 2. * ui.spacing().button_padding.x;
    let needed = options
        .iter()
        .map(|(_, name)| {
            ui.painter()
                .layout_no_wrap((*name).into(), font.clone(), tokens().text)
                .size()
                .x
                + gap
        })
        .sum::<f32>();
    let selected = options
        .iter()
        .find(|(v, _)| v == value)
        .map_or(tip, |v| v.1);
    let mut changed = false;
    let mut choices = |ui: &mut Ui| {
        for &(option, label) in options {
            let active = *value == option;
            let response = ui.add(
                Button::new(RichText::new(label).color(if active {
                    tokens().lavender
                } else {
                    tokens().secondary
                }))
                .frame_when_inactive(false),
            );
            active_rule(ui, &response, active);
            if response.clicked() {
                *value = option;
                changed |= !active;
                ui.close_kind(UiKind::Popup);
            }
        }
    };
    if ui.available_size_before_wrap().x >= needed {
        choices(ui);
    } else {
        ComboBox::from_id_salt(id)
            .selected_text(selected)
            .width(114.)
            .show_ui(ui, choices)
            .response
            .on_hover_text(tip);
    }
    changed
}
