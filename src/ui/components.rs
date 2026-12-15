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
    let t = tokens();
    let over = hover_amount(ui, r);
    let selected = ink(ui, r.id.with("selected"), active, HOVER_TIME);
    let fill = if r.enabled() && r.is_pointer_button_down_on() {
        t.pressed
    } else {
        t.hover
            .gamma_multiply(over)
            .lerp_to_gamma(t.selected, selected)
    };
    if fill != Color32::TRANSPARENT {
        paint_squircle_filled(ui.painter(), r.rect, radius_sm(), fill);
    }
    focus_ring(ui, r, radius_sm());
}
fn pointer(r: Response) -> Response {
    if r.enabled() {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

pub(super) fn ellipsis(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align,
) {
    if !rect.is_positive() {
        return;
    }
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('\u{2026}');
    job.wrap.break_anywhere = true;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let pos = Align2([align, Align::Center])
        .align_size_within_rect(galley.size(), rect)
        .min;
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(rect))
        .galley(pos, galley, color);
}
fn hover_amount(ui: &Ui, r: &Response) -> f32 {
    ink(
        ui,
        r.id.with("over"),
        r.enabled() && (r.hovered() || r.dragged()),
        if tokens().motion_hover_glow {
            HOVER_TIME
        } else {
            0.
        },
    )
}
fn focus_ring(ui: &Ui, r: &Response, radius: f32) {
    if r.has_focus() {
        paint_squircle_stroke(
            ui.painter(),
            r.rect,
            radius,
            Stroke::new(1_f32, tokens().accent),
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
        tokens()
            .secondary
            .lerp_to_gamma(tokens().text, hover_amount(ui, &r)),
    );
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), tip));
    pointer(r).on_hover_text(tip)
}
pub fn icon_menu(ui: &mut Ui, icon: Icon, tip: &str, items: impl FnOnce(&mut Ui)) {
    let response = icon_button(ui, icon, tip);
    ui_popup_menu(&response, None, PopupCloseBehavior::CloseOnClick, items);
}
pub fn badge(ui: &mut Ui, text: &str, color: Color32) {
    pill_panel(
        ui,
        color.gamma_multiply(0.11),
        Stroke::new(1_f32, color.gamma_multiply(0.14)),
        Margin::symmetric(9, 2),
        |ui| {
            ui.add(Label::new(RichText::new(text).color(color).font(medium(11.5))).truncate());
        },
    );
}
pub fn page_mark(ui: &mut Ui, icon: Icon) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.), Sense::hover());
    paint_squircle_elevated(
        ui.painter(),
        rect,
        radius_md(),
        tokens().purple_bg,
        Stroke::new(1_f32, tokens().accent.gamma_multiply(0.22)),
    );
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
    ui_text_input(ui, text, hint, None)
}

fn input_panel(
    ui: &mut Ui,
    id: Id,
    margin: Margin,
    radius: f32,
    body: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    let t = tokens();
    let panel = squircle_panel(ui, t.input, Stroke::NONE, radius, margin, body);
    let edit = panel.inner;
    let over = ink(
        ui,
        id.with("field-surface"),
        edit.enabled() && panel.response.contains_pointer(),
        if t.motion_hover_glow { HOVER_TIME } else { 0. },
    );
    let focused = edit.enabled() && edit.has_focus();
    paint_squircle_stroke(
        ui.painter(),
        panel.response.rect,
        radius,
        theme::field_edge(t, over, false, focused),
    );
    edit
}

fn search_syntax(ui: &Ui, text: &dyn TextBuffer, _: f32) -> std::sync::Arc<Galley> {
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
        job = text::LayoutJob::simple_singleline(String::new(), font, tokens().text);
    }
    ui.fonts_mut(|f| f.layout_job(job))
}
fn search_input(ui: &mut Ui, text: &mut String, hint: &str, id: Id, clearable: bool) -> Response {
    let w = ui.available_width();
    input_panel(ui, id, Margin::symmetric(10, 4), radius_sm(), |ui| {
        ui.set_width((w - 20.).max(30.));
        ui.horizontal(|ui| {
            ui.set_min_height(CONTROL_MD - 8.);
            glyph(
                ui,
                Icon::Search,
                if ui.memory(|m| m.has_focus(id)) {
                    tokens().lavender
                } else {
                    tokens().muted
                },
            );
            let clear = clearable && !text.is_empty() && ui.available_width() >= 78.;
            // TextEdit's desired width excludes its own margins.
            let margin = Margin::symmetric(4, 2);
            let reserve = if clear {
                20. + ui.spacing().item_spacing.x
            } else {
                0.
            };
            let width = ui.available_width() - margin.sum().x - reserve;
            let mut syntax = search_syntax;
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
            if clear {
                let (btn_rect, btn) = ui.allocate_exact_size(Vec2::splat(20.), Sense::click());
                let over = hover_amount(ui, &btn);
                if over > 0. {
                    paint_pill(
                        ui.painter(),
                        btn_rect,
                        tokens().hover.gamma_multiply(over),
                        Stroke::NONE,
                    );
                }
                draw_scaled(
                    ui,
                    btn_rect.center(),
                    Icon::Close,
                    tokens().muted.lerp_to_gamma(tokens().text, over),
                    0.82,
                );
                btn.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear text"));
                if pointer(btn).on_hover_text("Clear text").clicked() {
                    text.clear();
                    response.mark_changed();
                    response.request_focus();
                }
            }
            response
        })
        .inner
    })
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
    let ink = tokens().secondary.lerp_to_gamma(
        tokens().text,
        if active { 1. } else { hover_amount(ui, &r) },
    );
    draw_icon(
        ui,
        rect.left_center() + vec2(16., 0.),
        icon,
        if active {
            tokens().lavender
        } else {
            tokens()
                .muted
                .lerp_to_gamma(tokens().text, hover_amount(ui, &r))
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
    pointer(r)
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
    let c = tokens().secondary.lerp_to_gamma(
        tokens().text,
        if active { 1. } else { hover_amount(ui, &r) },
    );
    let center = if wide {
        rect.left_center() + vec2(17., 0.)
    } else {
        rect.center()
    };
    if active {
        paint_squircle_filled(
            ui.painter(),
            Rect::from_center_size(center, Vec2::splat(22.)),
            radius_sm(),
            tokens().accent.gamma_multiply(0.13),
        );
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
    let r = pointer(r);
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
    if ui.available_size_before_wrap().x
        >= options
            .iter()
            .map(|(_, label)| label_width(ui, label, semibold(13.)) + 20.)
            .sum::<f32>()
            + 6.
    {
        return ui_segmented(ui, id, value, options);
    }
    let selected = options
        .iter()
        .find(|(v, _)| v == value)
        .map_or(tip, |v| v.1);
    ui_select(ui, id, selected, 114., value, options)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
    Subtle,
}

fn label_width(ui: &Ui, label: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(label.into(), font, tokens().text)
        .size()
        .x
}

fn control_edge(t: Tokens, over: f32, focused: bool) -> Color32 {
    if focused {
        t.accent
    } else {
        theme::control_border(t).lerp_to_gamma(t.secondary, over)
    }
}

fn studio_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    variant: ButtonVariant,
    height: f32,
    menu: bool,
) -> Response {
    let t = tokens();
    let pad = if height <= CONTROL_SM {
        SPACE_SM
    } else {
        SPACE_MD
    };
    let lead = if icon.is_some() {
        ICON_SIZE + if label.is_empty() { 0. } else { SPACE_SM }
    } else {
        0.
    };
    let trail = if menu { 20. } else { 0. };
    let primary = variant == ButtonVariant::Primary;
    let font = if primary { semibold(13.) } else { medium(13.) };
    let width = (label_width(ui, label, font.clone()) + trail + lead + 2. * pad).ceil();
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let over = hover_amount(ui, &r);
    let open = menu && r.enabled() && Popup::menu(&r).is_open();
    let over = over.max(ink(ui, r.id.with("open"), open, HOVER_TIME));
    let (base, hot, edge, color) = match variant {
        ButtonVariant::Primary => {
            let fill = theme::primary_fill(t);
            let rim = if ui.visuals().dark_mode
                && !(t.text == Color32::WHITE && t.muted == Color32::WHITE)
            {
                t.lavender.gamma_multiply(0.38)
            } else {
                Color32::TRANSPARENT
            };
            let on = theme::on_accent(fill);
            let hot = if fill == t.lavender {
                fill.lerp_to_gamma(on, 0.10)
            } else {
                fill.lerp_to_gamma(t.lavender, 0.10)
            };
            (fill, hot, rim, on)
        }
        ButtonVariant::Danger => (
            t.error.gamma_multiply(0.10),
            t.error.gamma_multiply(0.2),
            t.error.gamma_multiply(0.45),
            t.error,
        ),
        ButtonVariant::Secondary => (
            t.elevated,
            t.hover,
            control_edge(t, over, r.has_focus() || open),
            t.text,
        ),
        ButtonVariant::Ghost => (
            Color32::TRANSPARENT,
            t.hover,
            Color32::TRANSPARENT,
            t.secondary.lerp_to_gamma(t.text, over),
        ),
        ButtonVariant::Subtle => (t.purple_bg, t.selected, Color32::TRANSPARENT, t.lavender),
    };
    let radius = if height <= CONTROL_MD {
        radius_sm()
    } else {
        radius_md()
    };
    let fill = if r.enabled() && r.is_pointer_button_down_on() {
        if primary {
            base.lerp_to_gamma(Color32::BLACK, 0.08)
        } else {
            hot.lerp_to_gamma(color, 0.13)
        }
    } else {
        base.lerp_to_gamma(hot, over)
    };
    let paint = if matches!(variant, ButtonVariant::Primary | ButtonVariant::Secondary) {
        paint_squircle_elevated
    } else {
        paint_squircle
    };
    paint(ui.painter(), rect, radius, fill, Stroke::new(1_f32, edge));
    focus_ring(ui, &r, radius);
    if let Some(icon) = icon {
        draw_icon(
            ui,
            rect.left_center() + vec2(pad + ICON_SIZE / 2., 0.),
            icon,
            color,
        );
    }
    ui.painter().text(
        rect.center() + vec2((lead - trail) / 2., 0.),
        Align2::CENTER_CENTER,
        label,
        font,
        color,
    );
    if menu {
        draw_scaled(
            ui,
            rect.right_center() - vec2(pad + 6., 0.),
            Icon::ChevronDown,
            color.gamma_multiply(0.68 + 0.32 * over),
            0.78,
        );
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, r.enabled(), label));
    pointer(r)
}
pub(super) fn ui_button(ui: &mut Ui, label: &str, variant: ButtonVariant) -> Response {
    ui_button_sized(ui, label, variant, CONTROL_MD)
}
pub(super) fn ui_button_enabled(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    variant: ButtonVariant,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| ui_button(ui, label, variant))
        .inner
}
pub(super) fn ui_button_sized(
    ui: &mut Ui,
    label: &str,
    variant: ButtonVariant,
    height: f32,
) -> Response {
    studio_button(ui, None, label, variant, height, false)
}
pub(super) fn ui_icon_text_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    variant: ButtonVariant,
) -> Response {
    studio_button(ui, Some(icon), label, variant, CONTROL_MD, false)
}
pub(super) fn ui_chip_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(
        vec2(label_width(ui, label, medium(12.5)) + 20., CONTROL_SM),
        Sense::click(),
    );
    let t = tokens();
    let hover = hover_amount(ui, &r);
    let (fill, edge) = if active {
        (t.purple_bg, t.accent.gamma_multiply(0.35))
    } else {
        (
            t.elevated.lerp_to_gamma(t.hover, hover),
            theme::control_border(t).lerp_to_gamma(t.secondary, hover),
        )
    };
    paint_pill(
        ui.painter(),
        rect,
        if r.enabled() && r.is_pointer_button_down_on() {
            t.pressed
        } else {
            fill
        },
        Stroke::new(1_f32, edge),
    );
    if r.has_focus() {
        paint_pill(
            ui.painter(),
            rect.expand(1.),
            Color32::TRANSPARENT,
            Stroke::new(1_f32, t.accent),
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        medium(12.5),
        if active {
            tokens().lavender
        } else {
            tokens().secondary
        },
    );
    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, r.enabled(), active, label));
    pointer(r)
}
pub(super) fn ui_dismissible_chip(ui: &mut Ui, label: &str, color: Color32) -> Response {
    let (rect, r) = ui.allocate_exact_size(
        vec2(label_width(ui, label, medium(12.5)) + 38., CONTROL_SM),
        Sense::click(),
    );
    let hover = hover_amount(ui, &r);
    paint_pill(
        ui.painter(),
        rect,
        color.gamma_multiply(0.13 + 0.10 * hover),
        Stroke::new(1_f32, color.gamma_multiply(0.22)),
    );
    if r.has_focus() {
        paint_pill(
            ui.painter(),
            rect.expand(1.),
            Color32::TRANSPARENT,
            Stroke::new(1_f32, tokens().accent),
        );
    }
    ui.painter().text(
        rect.left_center() + vec2(11., 0.),
        Align2::LEFT_CENTER,
        label,
        medium(12.5),
        color,
    );
    draw_scaled(
        ui,
        rect.right_center() - vec2(14., 0.),
        Icon::Close,
        color,
        0.85,
    );
    r.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, r.enabled(), format!("Remove {label}"))
    });
    pointer(r)
}

fn paint_switch(ui: &Ui, track: Rect, amount: f32, hover: f32) {
    let t = tokens();
    let active = theme::primary_fill(t);
    let edge = theme::switch_edge(t)
        .lerp_to_gamma(t.secondary, hover)
        .lerp_to_gamma(t.lavender.gamma_multiply(0.35), amount);
    let p = ui.painter();
    paint_pill(
        p,
        track,
        t.input.lerp_to_gamma(active, amount),
        Stroke::new(1_f32, edge),
    );
    let inset = track.height() * 0.5;
    let center = track.left_center() + vec2(inset + (track.width() - track.height()) * amount, 0.);
    let radius = inset - 3.;
    let dark = ui.visuals().dark_mode;
    p.circle_filled(
        center + vec2(0., 1.),
        radius + 0.2,
        Color32::from_black_alpha(if dark { 48 } else { 36 }),
    );
    let off_thumb = if dark { t.secondary } else { Color32::WHITE };
    p.circle_filled(
        center,
        radius,
        off_thumb.lerp_to_gamma(theme::on_accent(active), amount),
    );
}

fn binary_control(ui: &mut Ui, value: &mut bool, label: &str, switch: bool) -> Response {
    let t = tokens();
    let size = if switch {
        vec2(36., 20.)
    } else {
        Vec2::splat(18.)
    };
    let text_width = if label.is_empty() {
        0.
    } else {
        SPACE_SM + label_width(ui, label, medium(13.5))
    };
    let (rect, mut r) =
        ui.allocate_exact_size(vec2(size.x + text_width, CONTROL_SM), Sense::click());
    if r.clicked() {
        *value = !*value;
        r.mark_changed();
    }
    let amount = ink_value(ui, r.id.with("thumb"), f32::from(*value), 0.16);
    let hover = hover_amount(ui, &r);
    let track = Rect::from_center_size(rect.left_center() + vec2(size.x / 2., 0.), size);
    let focus = Stroke::new(1_f32, t.accent);
    if switch {
        paint_switch(ui, track, amount, hover);
        if r.has_focus() {
            paint_pill(ui.painter(), track.expand(2.), Color32::TRANSPARENT, focus);
        }
    } else {
        let active = theme::primary_fill(t);
        let edge = t
            .muted
            .lerp_to_gamma(t.secondary, hover)
            .lerp_to_gamma(active, amount);
        paint_squircle(
            ui.painter(),
            track,
            radius_xs(),
            t.input.lerp_to_gamma(active, amount),
            Stroke::new(1_f32, edge),
        );
        if amount > 0. {
            draw_scaled(
                ui,
                track.center(),
                Icon::Check,
                theme::on_accent(active).gamma_multiply(amount),
                0.85,
            );
        }
        if r.has_focus() {
            paint_squircle_stroke(ui.painter(), track.expand(2.), radius_xs(), focus);
        }
    }
    ui.painter().text(
        track.right_center() + vec2(SPACE_SM, 0.),
        Align2::LEFT_CENTER,
        label,
        medium(13.5),
        t.text,
    );
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, r.enabled(), *value, label));
    pointer(r)
}
pub(super) fn ui_toggle(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    binary_control(ui, value, label, true)
}
pub(super) fn ui_checkbox(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    binary_control(ui, value, label, false)
}

pub(super) fn ui_segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    if options.is_empty() {
        return false;
    }
    let id = ui.make_persistent_id(id);
    let widths: Vec<_> = options
        .iter()
        .map(|(_, label)| label_width(ui, label, semibold(13.)) + 20.)
        .collect();
    let natural = widths.iter().sum::<f32>();
    let width = natural.min((ui.available_width() - 6.).max(0.));
    let (_, rect) = ui.allocate_space(vec2(width + 6., CONTROL_MD));
    let t = tokens();
    let dark = ui.visuals().dark_mode;
    let inner_r = (radius_md() - 3.).max(0.);
    paint_squircle(
        ui.painter(),
        rect,
        radius_md(),
        if dark { t.bg } else { t.sidebar },
        Stroke::new(1_f32, theme::control_border(t)),
    );
    let old = *value;
    let pill = ui.painter().add(Shape::Noop);
    let mut x = 0.;
    let mut target = None;
    for (i, &(option, label)) in options.iter().enumerate() {
        let start = x;
        x += widths[i] * width / natural;
        let segment = Rect::from_min_max(
            rect.min + vec2(3. + start, 3.),
            rect.left_bottom() + vec2(3. + x, -3.),
        );
        let mut r = pointer(ui.interact(segment, id.with(i), Sense::click()));
        if r.clicked() && *value != option {
            *value = option;
            r.mark_changed();
        }
        let active = *value == option;
        let over = hover_amount(ui, &r);
        if !active && over > 0. {
            paint_squircle_filled(ui.painter(), r.rect, inner_r, t.hover.gamma_multiply(over));
        }
        focus_ring(ui, &r, inner_r);
        if active {
            target = Some((start, x));
        }
        ellipsis(
            ui,
            r.rect.shrink2(vec2(3., 0.)),
            label,
            if active { semibold(13.) } else { medium(13.) },
            if active {
                t.text
            } else {
                t.secondary.lerp_to_gamma(t.text, over)
            },
            Align::Center,
        );
        r.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, r.enabled(), active, label)
        });
    }
    if let Some((start, end)) = target {
        let left = ink_value(ui, id.with("pill_left"), start, 0.18).clamp(0., width);
        let right = ink_value(ui, id.with("pill_right"), end, 0.18).clamp(left, width);
        let bounds = Rect::from_min_max(
            rect.min + vec2(3. + left, 3.),
            rect.left_bottom() + vec2(3. + right, -3.),
        );
        let fill = if dark {
            t.elevated.lerp_to_gamma(t.hover, 0.7)
        } else {
            Color32::WHITE
        };
        let radii = [inner_r; 4];
        let face = squircle::shape(bounds, radii, fill, theme::active_rim(t, dark));
        let shape = if dark {
            Shape::Vec(vec![face, squircle::sheen_shape(bounds, inner_r)])
        } else {
            let shadow = squircle::shape(
                bounds.translate(vec2(0., 1.)),
                radii,
                Color32::from_black_alpha(24),
                Stroke::NONE,
            );
            Shape::Vec(vec![shadow, face])
        };
        ui.painter().set(pill, shape);
    }
    old != *value
}

pub(super) fn popup_frame() -> eframe::egui::Frame {
    eframe::egui::Frame::popup(&Style::default())
        .fill(tokens().elevated)
        .stroke(Stroke::new(1_f32, tokens().strong))
        .corner_radius(radius_md() as u8)
        .inner_margin(6)
}
fn studio_popup(popup: Popup<'_>, width: f32, body: impl FnOnce(&mut Ui)) {
    popup
        .frame(eframe::egui::Frame::NONE)
        .width(width)
        .show(|ui| {
            let style = popup_frame();
            squircle_floating_panel(
                ui,
                style.fill,
                style.stroke,
                radius_md(),
                style.inner_margin,
                |ui| {
                    ui.set_width((width - style.inner_margin.sum().x).max(1.));
                    ui.spacing_mut().item_spacing.y = SPACE_XS;
                    body(ui);
                },
            );
        });
}
pub(super) fn ui_popup_menu(
    r: &Response,
    width: Option<f32>,
    behavior: PopupCloseBehavior,
    body: impl FnOnce(&mut Ui),
) {
    studio_popup(
        Popup::menu(r).close_behavior(behavior),
        width.unwrap_or_else(|| r.rect.width().max(224.)),
        body,
    );
}
pub(super) fn studio_context_menu(r: &Response, width: f32, body: impl FnOnce(&mut Ui)) {
    studio_popup(Popup::context_menu(r), width, body);
}
pub(super) fn ui_modal<R>(
    ctx: &Context,
    id: Id,
    title: &str,
    width: f32,
    body: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<R> {
    Modal::new(id)
        .frame(eframe::egui::Frame::NONE)
        .show(ctx, |ui| {
            let t = tokens();
            squircle_floating_panel(
                ui,
                t.elevated,
                Stroke::new(1_f32, t.strong),
                radius_lg(),
                Margin::same(18),
                |ui| {
                    ui.set_width(width.min((ctx.content_rect().width() - 48.).max(1.)));
                    ui.spacing_mut().item_spacing.y = SPACE_MD;
                    ui.label(RichText::new(title).font(semibold(18.)).color(t.text));
                    body(ui)
                },
            )
            .inner
        })
}
const BOTTOM_BAR_MARGIN: Margin = Margin::symmetric(12, 6);
/// Frame for a bottom bar panel. Its fill comes from [`bottom_bar_fill`], so the bar
/// takes the window's corner shape where it meets the window's corners.
pub(super) fn bottom_bar_frame() -> eframe::egui::Frame {
    eframe::egui::Frame::NONE.inner_margin(BOTTOM_BAR_MARGIN)
}
/// Paints a bottom bar's fill. Call it first inside a panel framed by [`bottom_bar_frame`].
pub(super) fn bottom_bar_fill(ui: &Ui) {
    let rect = ui.max_rect() + BOTTOM_BAR_MARGIN;
    ui.painter()
        .with_clip_rect(rect)
        .add(chrome::pane_fill(ui.ctx(), rect, 0., tokens().panel));
}
fn color_swatch(ui: &mut Ui, color: &mut Color32, alpha: color_picker::Alpha) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(CONTROL_MD), Sense::click());
    let r = pointer(r);
    let t = tokens();
    paint_squircle(
        ui.painter(),
        rect,
        radius_sm(),
        *color,
        Stroke::new(
            1_f32,
            t.strong.lerp_to_gamma(t.accent, hover_amount(ui, &r)),
        ),
    );
    focus_ring(ui, &r, radius_sm());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, r.enabled(), "Choose color"));
    let mut changed = false;
    ui_popup_menu(
        &r,
        Some(304.),
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            changed = color_picker::color_picker_color32(ui, color, alpha);
        },
    );
    changed
}
pub(super) fn ui_color_swatch(ui: &mut Ui, rgb: &mut [u8; 3]) -> bool {
    let mut color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let changed = color_swatch(ui, &mut color, color_picker::Alpha::Opaque);
    if changed {
        *rgb = [color.r(), color.g(), color.b()];
    }
    changed
}
pub(super) fn ui_color_swatch_rgba(ui: &mut Ui, color: &mut Color32) -> bool {
    color_swatch(ui, color, color_picker::Alpha::OnlyBlend)
}
pub(super) fn ui_menu_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    variant: ButtonVariant,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    ui_menu_button_open_close(
        ui,
        icon,
        label,
        variant,
        PopupCloseBehavior::CloseOnClick,
        add_contents,
    )
}
pub(super) fn ui_menu_button_open_close(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    variant: ButtonVariant,
    close_behavior: PopupCloseBehavior,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    let r = studio_button(ui, icon, label, variant, CONTROL_MD, true);
    ui_popup_menu(&r, None, close_behavior, add_contents);
    r
}
pub(super) fn ui_menu_item(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    shortcut: &str,
    active: bool,
    enabled: bool,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_MD), Sense::click());
        row_fill(ui, &r, active);
        let t = tokens();
        let color = if active { t.lavender } else { t.text };
        let mut bounds = rect.shrink2(vec2(9., 0.));
        if let Some(icon) = icon {
            draw_icon(ui, bounds.left_center() + vec2(8., 0.), icon, color);
            bounds.min.x += SPACE_XL;
        }
        if active {
            draw_scaled(
                ui,
                bounds.right_center() - vec2(8., 0.),
                Icon::Check,
                color,
                0.85,
            );
            bounds.max.x -= 22.;
        }
        if !shortcut.is_empty() {
            let key = ui.painter().text(
                bounds.right_center(),
                Align2::RIGHT_CENTER,
                shortcut,
                medium(11.5),
                t.muted,
            );
            bounds.max.x = key.left() - 8.;
        }
        ellipsis(ui, bounds, label, medium(13.5), color, Align::Min);
        r.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, r.enabled(), active, label)
        });
        pointer(r)
    })
    .inner
}
pub(super) fn ui_menu_toggle(ui: &mut Ui, label: &str, value: &mut bool) -> Response {
    ui_menu_toggle_icon(ui, None, label, value)
}
pub(super) fn ui_menu_toggle_icon(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    value: &mut bool,
) -> Response {
    let (rect, mut r) =
        ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_MD), Sense::click());
    if r.clicked() {
        *value = !*value;
        r.mark_changed();
    }
    row_fill(ui, &r, false);
    let t = tokens();
    let mut bounds = rect.shrink2(vec2(9., 0.));
    if let Some(icon) = icon {
        draw_icon(ui, bounds.left_center() + vec2(8., 0.), icon, t.text);
        bounds.min.x += SPACE_XL;
    }
    let track = Rect::from_center_size(bounds.right_center() - vec2(15., 0.), vec2(30., 17.));
    ellipsis(
        ui,
        bounds.with_max_x(track.left() - 8.),
        label,
        medium(13.5),
        t.text,
        Align::Min,
    );
    let amount = ink_value(ui, r.id.with("thumb"), f32::from(*value), 0.16);
    paint_switch(ui, track, amount, hover_amount(ui, &r));
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, r.enabled(), *value, label));
    pointer(r)
}
pub(super) fn ui_menu_section(ui: &mut Ui, title: &str) {
    ui.add_space(SPACE_XS);
    ui.horizontal(|ui| {
        ui.add_space(SPACE_SM);
        caption(ui, &title.to_uppercase());
    });
}
pub(super) fn ui_menu_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1_f32, tokens().border),
    );
}
pub(super) fn ui_text_input(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    width: Option<f32>,
) -> Response {
    let id = ui.next_auto_id().with(hint);
    let w = width.unwrap_or_else(|| ui.available_width());
    input_panel(ui, id, Margin::symmetric(8, 4), radius_sm(), |ui| {
        ui.add(
            TextEdit::singleline(text)
                .id(id)
                .frame(false)
                .margin(Margin::ZERO)
                .font(FontId::proportional(LABEL))
                .hint_text(hint)
                .min_size(vec2(0., CONTROL_MD - 8.))
                .vertical_align(Align::Center)
                .desired_width((w - 16.).max(1.)),
        )
    })
}
pub(super) fn ui_search_hero(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    id: Id,
    right_slot: impl FnOnce(&mut Ui),
) -> Response {
    input_panel(ui, id, Margin::symmetric(10, 6), radius_md(), |ui| {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), CONTROL_HERO - 12.),
            Layout::right_to_left(Align::Center),
            |ui| {
                right_slot(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    glyph(
                        ui,
                        Icon::Search,
                        if ui.memory(|m| m.has_focus(id)) {
                            tokens().lavender
                        } else {
                            tokens().muted
                        },
                    );
                    ui.add(
                        TextEdit::singleline(text)
                            .frame(false)
                            .id(id)
                            .font(FontId::proportional(18.))
                            .layouter(&mut search_syntax)
                            .hint_text(hint)
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner
            },
        )
        .inner
    })
}
pub(super) fn ui_select<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    current: &str,
    width: f32,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let old = *value;
    ui_select_menu(ui, id, current, width, |ui| {
        for &(option, label) in options {
            if ui_menu_item(ui, None, label, "", option == *value, true).clicked() {
                *value = option;
                ui.close();
            }
        }
    });
    old != *value
}
pub(super) fn ui_select_menu(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    current: &str,
    width: f32,
    add_items: impl FnOnce(&mut Ui),
) -> Response {
    let (_, rect) = ui.allocate_space(vec2(width.max(44.), CONTROL_MD));
    let r = pointer(ui.interact(rect, ui.make_persistent_id(id), Sense::click()));
    let t = tokens();
    let hover = hover_amount(ui, &r);
    let open = r.enabled() && Popup::menu(&r).is_open();
    let focused = r.enabled() && r.has_focus();
    paint_squircle(
        ui.painter(),
        rect,
        radius_sm(),
        t.input,
        theme::field_edge(t, hover, open, focused),
    );
    draw_icon(
        ui,
        rect.right_center() - vec2(15., 0.),
        Icon::ChevronDown,
        t.secondary,
    );
    ellipsis(
        ui,
        rect.with_min_x(rect.left() + 10.)
            .with_max_x(rect.right() - 28.),
        current,
        medium(13.),
        t.text,
        Align::Min,
    );
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, r.enabled(), current));
    ui_popup_menu(&r, None, PopupCloseBehavior::CloseOnClick, add_items);
    r
}

fn slider_to_fraction(v: f64, a: f64, b: f64, log: bool) -> f64 {
    if a == b || !a.is_finite() || !b.is_finite() || !v.is_finite() {
        return 0.;
    }
    let v = v.clamp(a.min(b), a.max(b));
    if log && a > 0. && b > 0. {
        (v.ln() - a.ln()) / (b.ln() - a.ln())
    } else if log && a >= 0. && b >= 0. {
        (v.ln_1p() - a.ln_1p()) / (b.ln_1p() - a.ln_1p())
    } else {
        (v - a) / (b - a)
    }
}

fn slider_from_fraction(fraction: f64, a: f64, b: f64, log: bool) -> f64 {
    let fraction = fraction.clamp(0., 1.);
    if log && a > 0. && b > 0. {
        (a.ln() + (b.ln() - a.ln()) * fraction).exp()
    } else if log && a >= 0. && b >= 0. {
        (a.ln_1p() + (b.ln_1p() - a.ln_1p()) * fraction).exp_m1()
    } else {
        a + (b - a) * fraction
    }
}

fn studio_slider<N: eframe::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    step: Option<f64>,
    log: bool,
    suffix: &str,
) -> Response {
    let t = tokens();
    let (a, b) = (range.start().to_f64(), range.end().to_f64());
    let step = step.filter(|s| s.is_finite() && *s > 0.);
    let log = log && a >= 0. && b >= 0. && a != b;
    let precision = step.map_or(2, |s| {
        (0..=8)
            .find(|&d| (s * 10_f64.powi(d)).fract().abs() < 1e-8)
            .unwrap_or(8) as usize
    });
    let format_value = |n: f64| {
        if N::INTEGRAL || precision == 0 {
            format!("{n:.0}{suffix}")
        } else {
            let number = format!("{n:.precision$}");
            format!(
                "{}{suffix}",
                number.trim_end_matches('0').trim_end_matches('.')
            )
        }
    };
    let font = FontId::monospace(12.);
    // Reserve fractional width even when the endpoints display as integers.
    let pill_width = [a, b]
        .into_iter()
        .map(|n| {
            let digits = if N::INTEGRAL { 0 } else { precision };
            ui.painter()
                .layout_no_wrap(format!("{n:.digits$}{suffix}"), font.clone(), t.text)
                .size()
                .x
                + 16.
        })
        .fold(42., f32::max);
    let width = ui.available_width().min(240.).max(pill_width + 44.);
    let (id, rect) = ui.allocate_space(vec2(width, CONTROL_MD));
    let pill = Rect::from_center_size(
        rect.right_center() - vec2(pill_width / 2., 0.),
        vec2(pill_width, 24.),
    );
    let track = Rect::from_min_max(
        rect.left_center() + vec2(8., -2.),
        pill.left_center() - vec2(16., -2.),
    );
    // Keep the value pill out of the drag target even when a drag crosses it.
    let mut r = ui.interact(
        rect.with_max_x(track.right() + 8.),
        id,
        Sense::click_and_drag(),
    );
    let mut next = value.to_f64();
    if let Some(pos) = r
        .interact_pointer_pos()
        .filter(|_| r.enabled() && (r.clicked() || r.is_pointer_button_down_on() || r.dragged()))
    {
        let fraction = f64::from(((pos.x - track.left()) / track.width()).clamp(0., 1.));
        next = slider_from_fraction(fraction, a, b, log);
        r.request_focus();
    } else if r.enabled() && r.has_focus() {
        let step = if let Some(step) = step {
            step * (b - a).signum()
        } else if N::INTEGRAL {
            (b - a).signum()
        } else {
            (b - a) / 100.
        };
        ui.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                next += step;
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                next -= step;
            }
            if input.consume_key(Modifiers::NONE, Key::Home) {
                next = a;
            }
            if input.consume_key(Modifiers::NONE, Key::End) {
                next = b;
            }
        });
    }
    if next != value.to_f64() && a.is_finite() && b.is_finite() && next.is_finite() {
        if let Some(step) = step {
            if next != b {
                next = a + ((next - a) / step).round() * step;
            }
        }
        let n =
            N::from_f64(if N::INTEGRAL { next.round() } else { next }.clamp(a.min(b), a.max(b)));
        if n != *value {
            *value = n;
            r.mark_changed();
        }
    }
    let fraction = slider_to_fraction(value.to_f64(), a, b, log) as f32;
    let center = track.left_center() + vec2(track.width() * fraction, 0.);
    let p = ui.painter();
    let active = theme::primary_fill(t).lerp_to_gamma(t.lavender, 0.35);
    paint_pill(
        p,
        track,
        t.strong.lerp_to_gamma(t.muted, 0.35),
        Stroke::NONE,
    );
    paint_pill(p, track.with_max_x(center.x), active, Stroke::NONE);
    let radius = 6.5 + 1.2 * hover_amount(ui, &r);
    p.circle_filled(
        center + vec2(0., 1.),
        radius + 0.5,
        Color32::from_black_alpha(48),
    );
    p.circle_filled(center, radius, Color32::WHITE);
    p.circle_stroke(center, radius - 0.75, Stroke::new(1.5_f32, active));
    paint_squircle(
        ui.painter(),
        pill,
        radius_sm(),
        t.input,
        Stroke::new(
            1_f32,
            if r.enabled() && r.dragged() {
                t.accent
            } else {
                theme::control_border(t)
            },
        ),
    );
    ui.painter().text(
        pill.center(),
        Align2::CENTER_CENTER,
        format_value(value.to_f64()),
        font,
        t.text,
    );
    focus_ring(ui, &r, radius_sm());
    r.widget_info(|| WidgetInfo::slider(r.enabled(), value.to_f64(), suffix));
    pointer(r)
}

pub(super) fn ui_slider_f64(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: Option<f64>,
    suffix: &str,
) -> Response {
    studio_slider(ui, value, range, step, false, suffix)
}
pub(super) fn ui_slider_usize_log(
    ui: &mut Ui,
    value: &mut usize,
    range: std::ops::RangeInclusive<usize>,
    suffix: &str,
) -> Response {
    studio_slider(ui, value, range, None, true, suffix)
}
pub(super) fn ui_slider_f32(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> Response {
    studio_slider(ui, value, range, None, false, suffix)
}
pub(super) fn ui_slider_i8(
    ui: &mut Ui,
    value: &mut i8,
    range: std::ops::RangeInclusive<i8>,
    suffix: &str,
) -> Response {
    studio_slider(ui, value, range, None, false, suffix)
}
pub(super) fn ui_slider_u8(
    ui: &mut Ui,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
    suffix: &str,
) -> Response {
    studio_slider(ui, value, range, None, false, suffix)
}
pub(super) fn ui_slider_usize(
    ui: &mut Ui,
    value: &mut usize,
    range: std::ops::RangeInclusive<usize>,
    suffix: &str,
) -> Response {
    studio_slider(ui, value, range, None, false, suffix)
}

pub(super) fn ui_card<R>(
    ui: &mut Ui,
    pad: f32,
    body: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let card = squircle_panel(
        ui,
        tokens().panel,
        Stroke::new(1_f32, tokens().border),
        radius_lg(),
        Margin::same(pad.round().clamp(0., 127.) as i8),
        body,
    );
    squircle::sheen(ui.painter(), card.response.rect, radius_lg());
    card
}
fn heading_row(
    ui: &mut Ui,
    icon: Option<Icon>,
    title: &str,
    subtitle: Option<&str>,
    actions: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        if let Some(icon) = icon {
            page_mark(ui, icon);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            actions(ui);
            let size = if icon.is_some() { 24. } else { 15.5 };
            let title_label = |ui: &mut Ui| {
                ui.add(
                    Label::new(
                        RichText::new(title)
                            .font(semibold(size))
                            .color(tokens().text),
                    )
                    .truncate(),
                );
            };
            if let Some(subtitle) = subtitle {
                ui.vertical(|ui| {
                    title_label(ui);
                    ui.label(RichText::new(subtitle).size(12.5).color(tokens().secondary));
                });
            } else {
                ui.with_layout(Layout::left_to_right(Align::Center), title_label);
            }
        });
    });
}
pub(super) fn ui_section_card(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    right_header: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    ui_card(ui, SPACE_LG, |ui| {
        ui.set_width(ui.available_width());
        heading_row(ui, None, title, subtitle, right_header);
        ui.add_space(SPACE_SM);
        ui.spacing_mut().item_spacing.y = SPACE_SM;
        body(ui);
    });
}
pub(super) fn ui_page_header(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    subtitle: Option<&str>,
    right_actions: impl FnOnce(&mut Ui),
) {
    heading_row(ui, Some(icon), title, subtitle, right_actions);
    ui.add_space(SPACE_LG);
}
pub(super) fn ui_stat_card(
    ui: &mut Ui,
    icon: Icon,
    value: &str,
    label: &str,
    accent: Color32,
    clickable: bool,
) -> Response {
    let (rect, r) = ui.allocate_exact_size(
        vec2(ui.available_width(), 76.),
        if clickable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let t = tokens();
    let hover = if clickable { hover_amount(ui, &r) } else { 0. };
    paint_squircle_elevated(
        ui.painter(),
        rect,
        radius_lg(),
        if clickable && r.enabled() && r.is_pointer_button_down_on() {
            t.pressed
        } else {
            t.panel.lerp_to_gamma(t.hover, hover)
        },
        Stroke::new(
            1_f32,
            if clickable {
                theme::control_border(t).lerp_to_gamma(t.secondary, hover)
            } else {
                t.border
            },
        ),
    );
    focus_ring(ui, &r, radius_lg());
    let center = rect.left_center() + vec2(30., 0.);
    paint_squircle_filled(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(36.)),
        radius_md(),
        accent.gamma_multiply(0.13),
    );
    draw_icon(ui, center, icon, accent);
    if hover > 0. {
        draw_scaled(
            ui,
            rect.right_center() - vec2(14., 0.),
            Icon::ChevronRight,
            t.secondary.gamma_multiply(hover),
            0.85,
        );
    }
    let p = ui.painter().with_clip_rect(rect.shrink(6.));
    p.text(
        rect.left_center() + vec2(58., -10.),
        Align2::LEFT_CENTER,
        value,
        semibold(22.),
        t.text,
    );
    p.text(
        rect.left_center() + vec2(58., 12.),
        Align2::LEFT_CENTER,
        label,
        medium(12.5),
        t.secondary,
    );
    if clickable {
        r.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, r.enabled(), format!("{label} {value}"))
        });
        pointer(r)
    } else {
        r
    }
}
pub(super) fn ui_setting_row(
    ui: &mut Ui,
    title: &str,
    help: &str,
    modified: bool,
    reset: &mut bool,
    control: impl FnOnce(&mut Ui),
) {
    let controls = |ui: &mut Ui| {
        control(ui);
        if modified && icon_button(ui, Icon::Refresh, "Reset to default").clicked() {
            *reset = true;
        }
    };
    let labels = |ui: &mut Ui| {
        ui.label(RichText::new(title).font(medium(13.5)).color(if modified {
            tokens().lavender
        } else {
            tokens().text
        }));
        if !help.is_empty() {
            ui.label(RichText::new(help).size(12.5).color(tokens().muted));
        }
    };
    if ui.available_width() < 480. {
        labels(ui);
        ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), controls));
    } else {
        ui.horizontal(|ui| {
            ui.set_min_height(CONTROL_LG);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width() * 0.48, CONTROL_MD),
                if help.is_empty() {
                    Layout::left_to_right(Align::Center)
                } else {
                    Layout::top_down(Align::Min)
                },
                labels,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), controls);
        });
    }
}
pub(super) fn ui_empty_state(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    action: impl FnOnce(&mut Ui),
) {
    ui.vertical_centered(|ui| {
        ui.add_space(SPACE_2XL);
        page_mark(ui, icon);
        ui.add_space(SPACE_SM);
        ui.label(
            RichText::new(title)
                .font(semibold(18.))
                .color(tokens().text),
        );
        ui.label(RichText::new(subtitle).size(13.5).color(tokens().secondary));
        ui.add_space(SPACE_MD);
        action(ui);
        ui.add_space(SPACE_2XL);
    });
}
pub(super) fn ui_keycap(ui: &mut Ui, key: &str) {
    squircle_panel(
        ui,
        tokens().input,
        Stroke::new(1_f32, tokens().strong),
        radius_xs(),
        Margin::symmetric(6, 3),
        |ui| {
            ui.label(
                RichText::new(key)
                    .font(medium(11.5))
                    .color(tokens().secondary),
            );
        },
    );
}
pub(super) fn ui_collapsible(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    title: &str,
    default_open: bool,
    body: impl FnOnce(&mut Ui),
) {
    let mut state = collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(id),
        default_open,
    );
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_SM), Sense::click());
    let r = pointer(r);
    if r.clicked() {
        state.toggle(ui);
    }
    let t = tokens();
    let over = hover_amount(ui, &r);
    let color = t.secondary.lerp_to_gamma(t.text, over);
    paint_squircle_filled(
        ui.painter(),
        rect,
        radius_sm(),
        t.hover.gamma_multiply(over),
    );
    focus_ring(ui, &r, radius_sm());
    let icon = if state.is_open() {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    draw_scaled(ui, rect.left_center() + vec2(6., 0.), icon, color, 0.8);
    ellipsis(
        ui,
        rect.with_min_x(rect.left() + 20.),
        title,
        medium(13.),
        color,
        Align::Min,
    );
    r.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::CollapsingHeader,
            r.enabled(),
            state.is_open(),
            title,
        )
    });
    state.show_body_unindented(ui, body);
}

#[cfg(test)]
mod studio_tests {
    use super::*;
    #[test]
    fn slider_value_pill_cannot_start_drag() {
        let ctx = Context::default();
        let mut value = 16.;
        let mut frame = |events: Vec<Event>| {
            let out = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui_slider_f64(ui, &mut value, 0.0..=100., Some(0.25), " pt");
                    });
                },
            );
            let pill = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "16 pt" => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            });
            (value, pill)
        };
        let pos = frame(vec![]).1.unwrap();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos), button(pos, true)]);
        let track = pos - vec2(100., 0.);
        assert_eq!(frame(vec![Event::PointerMoved(track)]).0, 16.);
        assert_eq!(frame(vec![button(track, false)]).0, 16.);
        frame(vec![button(track, true)]);
        let moved = frame(vec![button(track, false)]).0;
        assert!(moved > 16. && moved < 100. && moved % 0.25 == 0.);
    }
    #[test]
    fn search_hero_highlights_tag_operator() {
        let ctx = Context::default();
        let mut query = "tag:studio".to_owned();
        let output = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui_search_hero(ui, &mut query, "Search", Id::new("hero"), |_| {});
            });
        });
        assert!(output.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.text()==query && t.galley.job.sections.iter().any(|section|section.byte_range==(0..4) && section.format.color==tokens().lavender))));
    }
    #[test]
    fn log_slider_supports_zero_origin_small_integers_and_keyboard_steps() {
        let max = 50_000_f64;
        // Zero-safe ln_1p/exp_m1 scaling gives distinct track positions to small integers.
        let mut prev = -1.0_f64;
        for v in [0usize, 1, 2, 3, 5, 10, 100, 1_000, 50_000] {
            let f = slider_to_fraction(v as f64, 0., max, true);
            assert!(f > prev, "fraction must increase strictly at {v}");
            prev = f;
            let back = slider_from_fraction(f, 0., max, true).round() as usize;
            assert_eq!(back, v, "round-trip failed for {v}");
        }
        // Small values occupy usable track width rather than collapsing to sub-pixel zero.
        assert!(slider_to_fraction(1., 0., max, true) > 0.05);
        assert!(
            slider_to_fraction(2., 0., max, true) - slider_to_fraction(1., 0., max, true) > 0.03
        );

        // Keyboard steps advance by exact 1-integer increments even on 0..=50_000.
        let ctx = Context::default();
        let mut value = 0usize;
        let mut slider_id = Id::NULL;
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                slider_id = ui_slider_usize_log(ui, &mut value, 0..=50_000, "").id;
            });
        });
        ctx.memory_mut(|m| m.request_focus(slider_id));
        let key_event = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for (key, expected) in [
            (Key::ArrowRight, 1),
            (Key::ArrowRight, 2),
            (Key::ArrowLeft, 1),
            (Key::End, 50_000),
            (Key::Home, 0),
        ] {
            let _ = ctx.run(
                RawInput {
                    events: vec![key_event(key)],
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui_slider_usize_log(ui, &mut value, 0..=50_000, "");
                    });
                },
            );
            assert_eq!(value, expected, "key {key:?}");
        }
    }
}
