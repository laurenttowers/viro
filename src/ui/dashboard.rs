//! Home uses a cancellable summary of the active immutable graph.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::{atomic::Ordering, Weak};
/// A built-in Home widget. Widgets removed in later versions are skipped when an older
/// workspace or personalization file is decoded; extensions add their own Home slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Widget {
    Recent,
    Favorites,
    Modified,
    Searches,
    Orphans,
    Connected,
    Unresolved,
    Actions,
    Folders,
}
use self::Widget::*;
const ROW: f32 = 34.;
impl Widget {
    fn label(&self) -> &'static str {
        match self {
            Recent => "Recent",
            Favorites => "Favorites",
            Modified => "Recently Modified",
            Searches => "Saved Searches",
            Orphans => "Orphan Notes",
            Connected => "Most Connected",
            Unresolved => "Unresolved Links",
            Actions => "Quick Actions",
            Folders => "Pinned Folders",
        }
    }
}
const ALL: [Widget; 9] = [
    Recent, Favorites, Modified, Searches, Orphans, Connected, Unresolved, Actions, Folders,
];
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Dashboard {
    title: String,
    greeting: String,
    #[serde(deserialize_with = "workspace::known")]
    sizes: Vec<(Widget, usize)>,
    manual: bool,
    #[serde(deserialize_with = "workspace::known")]
    order: Vec<Widget>,
    rows: usize,
    columns: usize,
}
impl Default for Dashboard {
    fn default() -> Self {
        Self {
            title: "Home".into(),
            greeting: String::new(),
            sizes: Vec::new(),
            manual: false,
            order: vec![Recent, Favorites, Modified, Actions, Connected, Orphans],
            rows: 5,
            columns: 2,
        }
    }
}
impl Dashboard {
    pub fn valid(&self) -> bool {
        self.title.len() <= 320
            && self.greeting.len() <= 640
            && self.sizes.len() <= ALL.len()
            && self.sizes.iter().all(|(_, s)| (1..=12).contains(s))
            && (2..=12).contains(&self.rows)
            && (1..=3).contains(&self.columns)
            && self
                .order
                .iter()
                .enumerate()
                .all(|(i, k)| !self.order[..i].contains(k))
    }
    fn options(&mut self, ui: &mut Ui, kind: Widget) {
        let Some(i) = self.order.iter().position(|w| *w == kind) else {
            return;
        };
        ui.set_width(212.);
        if kind != Actions {
            let mut size = self.limit(kind);
            ui_menu_section(ui, "Rows");
            if ui_slider_usize(ui, &mut size, 1..=12, "").changed() {
                self.sizes.retain(|(k, _)| *k != kind);
                self.sizes.push((kind, size));
            }
            ui_menu_separator(ui);
        }
        if ui_menu_item(ui, Some(Icon::ChevronUp), "Move earlier", "", false, i > 0).clicked() {
            self.order.swap(i, i - 1);
            ui.close();
        }
        if ui_menu_item(
            ui,
            Some(Icon::ChevronDown),
            "Move later",
            "",
            false,
            i + 1 < self.order.len(),
        )
        .clicked()
        {
            self.order.swap(i, i + 1);
            ui.close();
        }
        ui_menu_separator(ui);
        if ui_menu_item(ui, Some(Icon::Close), "Remove widget", "", false, true).clicked() {
            self.order.remove(i);
            ui.close();
        }
    }
    fn limit(&self, k: Widget) -> usize {
        if k == Actions {
            7
        } else {
            self.sizes
                .iter()
                .find(|(widget, _)| *widget == k)
                .map_or(self.rows, |v| v.1)
        }
    }
    fn edit(&mut self, ui: &mut Ui, start_home: &mut bool) {
        ui.set_width(256.);
        ui_menu_section(ui, "Home");
        ui.label(
            RichText::new("Title")
                .font(medium(11.5))
                .color(tokens().secondary),
        );
        ui_text_input(ui, &mut self.title, "Title", None);
        ui.label(
            RichText::new("Greeting")
                .font(medium(11.5))
                .color(tokens().secondary),
        );
        ui_text_input(ui, &mut self.greeting, "Greeting", None);
        panels::limit_chars(&mut self.title, 80);
        panels::limit_chars(&mut self.greeting, 160);
        ui_toggle(ui, &mut self.manual, "Refresh summaries manually");
        ui_toggle(ui, start_home, "Open Home on startup");
        ui_menu_separator(ui);
        ui.horizontal(|ui| {
            ui.label("Columns");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui_segmented(
                    ui,
                    "columns",
                    &mut self.columns,
                    &[(1, "1"), (2, "2"), (3, "3")],
                )
            });
        });
        ui.label("Rows per list");
        ui_slider_usize(ui, &mut self.rows, 2..=12, "");
        ui_menu_section(ui, "Widgets");
        ui.horizontal_wrapped(|ui| {
            for k in ALL {
                if ui_chip_button(ui, k.label(), self.order.contains(&k)).clicked() {
                    if self.order.contains(&k) {
                        self.order.retain(|v| *v != k)
                    } else {
                        self.order.push(k)
                    }
                }
            }
        });
        ui_menu_separator(ui);
        if ui_button(ui, "Reset Home", ButtonVariant::Ghost).clicked() {
            *self = Self::default();
        }
    }
}
#[derive(Default)]
struct Summary {
    modified: Vec<usize>,
    connected: Vec<usize>,
    orphans: Vec<usize>,
    unresolved: Vec<usize>,
}
#[derive(Default)]
pub(super) struct Insights {
    graph: Weak<Graph>,
    job: Option<search::Job<Summary>>,
    summary: Summary,
}
impl Insights {
    fn update(&mut self, g: &Arc<Graph>, ctx: &Context, manual: bool) {
        let weak = Arc::downgrade(g);
        if !weak.ptr_eq(&self.graph) {
            let first = self.graph.strong_count() == 0 && self.graph.ptr_eq(&Weak::new());
            self.summary = Default::default();
            self.job = None;
            if manual && !first {
                return;
            }
            self.graph = weak;
            let graph = Arc::clone(g);
            self.job = Some(search::Job::new(move |cancel| {
                let mut out = Summary::default();
                let mut latest = std::collections::BinaryHeap::new();
                let mut popular = std::collections::BinaryHeap::new();
                for (i, n) in graph.nodes.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Summary::default();
                    }
                    if n.kind == Kind::Ghost && out.unresolved.len() < 12 {
                        out.unresolved.push(i)
                    }
                    if n.kind != Kind::Note {
                        continue;
                    }
                    if n.degree() == 0 && out.orphans.len() < 12 {
                        out.orphans.push(i)
                    }
                    if n.info.modified > 0 {
                        latest.push(std::cmp::Reverse((n.info.modified, i)));
                        if latest.len() > 12 {
                            latest.pop();
                        }
                    }
                    if n.degree() > 0 {
                        popular.push(std::cmp::Reverse((n.degree(), i)));
                        if popular.len() > 12 {
                            popular.pop();
                        }
                    }
                }
                out.modified = latest
                    .into_sorted_vec()
                    .into_iter()
                    .map(|v| v.0 .1)
                    .collect();
                out.connected = popular
                    .into_sorted_vec()
                    .into_iter()
                    .map(|v| v.0 .1)
                    .collect();
                out
            }));
        }
        if let Some(result) = self.job.as_ref().and_then(|j| j.poll(ctx)) {
            self.summary = result;
            self.job = None
        }
    }
}
#[derive(Clone, Copy)]
struct Tile(Widget);

#[test]
fn drag_widget_by_heading_and_restore_order() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    let mut frame = |events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 720.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.dashboard(ui));
            },
        )
    };
    frame(vec![]);
    let screen = frame(vec![]);
    let heading = |title: &str| {
        screen
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Text(text) if text.galley.text() == title => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("missing widget heading")
    };
    let from = heading("Recent");
    let to = heading("Favorites");
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(from)]);
    frame(vec![button(from, true)]);
    frame(vec![Event::PointerMoved(to)]);
    frame(vec![button(to, false)]);
    assert_eq!(app.ws.dashboard.order[..2], [Favorites, Recent]);
    let restored = Workspace::decode(&serde_json::to_vec(&app.ws).unwrap()).unwrap();
    assert_eq!(app.ws.dashboard.order, restored.dashboard.order);
}

impl App {
    pub(super) fn dashboard(&mut self, ui: &mut Ui) {
        self.platform
            .insights
            .update(&self.g, ui.ctx(), self.ws.dashboard.manual);
        let pad = if ui.available_width() > 650. { 24 } else { 14 };
        egui_frame(tokens().bg, pad).show(ui, |ui| {
            self.backdrop(ui);
            ScrollArea::vertical().id_salt("home").show(ui, |ui| {
                eframe::egui::Frame::NONE
                    .inner_margin(Margin {
                        right: SPACE_MD as i8,
                        ..Margin::ZERO
                    })
                    .show(ui, |ui| {
                        panels::workspace_column(ui, 1120., Id::new("home-view"), |ui| {
                            if self.extension_home(ui) {
                                return;
                            }
                            let title = self.ws.dashboard.title.clone();
                            let greeting = if !self.ws.dashboard.greeting.is_empty() {
                                Some(self.ws.dashboard.greeting.clone())
                            } else {
                                self.enabled(Contribution::Welcome)
                                    .then(|| self.welcome().to_owned())
                            };
                            ui_page_header(ui, Icon::Layers, &title, greeting.as_deref(), |ui| {
                                ui_menu_button_open_close(
                                    ui,
                                    Some(Icon::Settings),
                                    "Customize",
                                    ButtonVariant::Secondary,
                                    PopupCloseBehavior::CloseOnClickOutside,
                                    |ui| {
                                        self.ws.layout.dashboard.edit(ui, &mut self.ws.start_home);
                                    },
                                );
                                if self.ws.dashboard.manual
                                    && ui_button(ui, "Refresh", ButtonVariant::Secondary).clicked()
                                {
                                    self.platform.insights = Default::default();
                                    ui.ctx().request_repaint();
                                }
                            });
                            if self.enabled(Contribution::Statistics) {
                                let t = tokens();
                                ui.scope(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::splat(SPACE_LG);

                                    let stats = [
                                        (
                                            Icon::Book,
                                            format!("{} notes", self.g.notes),
                                            "Library",
                                            t.lavender,
                                            View::Library,
                                        ),
                                        (
                                            Icon::Link,
                                            format!("{} links", self.g.links),
                                            "Network",
                                            t.info,
                                            View::Graph,
                                        ),
                                        (
                                            Icon::Warning,
                                            format!("{} unresolved", self.g.missing),
                                            "References",
                                            if self.g.missing > 0 {
                                                t.warning
                                            } else {
                                                t.muted
                                            },
                                            View::Database,
                                        ),
                                    ];
                                    let fits = stats.iter().all(|(_, value, _, _, _)| {
                                        let w = ui
                                            .painter()
                                            .layout_no_wrap(value.clone(), semibold(22.), t.text)
                                            .size()
                                            .x;
                                        (w + 84.) * 3. + 2. * SPACE_LG <= ui.available_width()
                                    });
                                    let cols = if fits { 3 } else { 1 };
                                    for row in stats.chunks(cols) {
                                        ui.columns(cols, |columns| {
                                            for (ui, (icon, value, label, color, view)) in
                                                columns.iter_mut().zip(row)
                                            {
                                                if ui_stat_card(
                                                    ui, *icon, value, label, *color, true,
                                                )
                                                .clicked()
                                                {
                                                    self.show_view(*view);
                                                    if *view == View::Database {
                                                        self.reset_filters();
                                                        self.ws.db.category = 7;
                                                    }
                                                }
                                            }
                                        });
                                    }
                                });
                            }
                            let slots = [
                                extensions::Slot::Dashboard,
                                extensions::Slot::Analytics,
                                extensions::Slot::Panel,
                                extensions::Slot::Workspace,
                                extensions::Slot::Export,
                            ];
                            if self.has_contributions(&slots) {
                                ui.add_space(6.);
                                ui.horizontal_wrapped(|ui| {
                                    for slot in slots {
                                        self.contributions_ui(ui, slot);
                                    }
                                });
                            }
                            if self.g.notes == 0 {
                                self.empty_vault(ui);
                            }
                            ui.spacing_mut().item_spacing = Vec2::splat(SPACE_LG);
                            ui.add_space(SPACE_SM);
                            if self.ws.dashboard.order.is_empty() {
                                ui.weak("Choose Customize to add widgets.");
                            }
                            let order = self.ws.dashboard.order.clone();
                            let cols = self
                                .ws
                                .dashboard
                                .columns
                                .min((ui.available_width() / 258.).max(1.) as usize);
                            for chunk in order.chunks(cols) {
                                let widgets: Vec<_> = chunk
                                    .iter()
                                    .map(|&kind| (kind, self.widget_notes(kind)))
                                    .collect();
                                let rows = widgets
                                    .iter()
                                    .map(|(kind, ids)| match kind {
                                        Folders => self
                                            .ws
                                            .bookmarks
                                            .iter()
                                            .filter(|b| !b.folder.is_empty())
                                            .take(self.ws.dashboard.limit(*kind))
                                            .count(),
                                        Searches => self
                                            .ws
                                            .saved_queries
                                            .len()
                                            .min(self.ws.dashboard.limit(*kind)),
                                        Actions => 6 + usize::from(self.available(Action::Random)),
                                        _ => ids.len(),
                                    })
                                    .max()
                                    .unwrap_or_default();
                                ui.columns(cols, |columns| {
                                    for ((kind, ids), ui) in widgets.into_iter().zip(columns) {
                                        ui.push_id(kind as u8, |ui| {
                                            let tile = ui_card(ui, 14., |ui| {
                                                ui.spacing_mut().item_spacing =
                                                    vec2(SPACE_SM, SPACE_XS);
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    let (chip, _) = ui.allocate_exact_size(
                                                        Vec2::splat(24.),
                                                        Sense::hover(),
                                                    );
                                                    paint_squircle_filled(
                                                        ui.painter(),
                                                        chip,
                                                        radius_sm(),
                                                        tokens().purple_bg,
                                                    );
                                                    draw_icon(
                                                        ui,
                                                        chip.center(),
                                                        match kind {
                                                            Recent => Icon::History,
                                                            Favorites => Icon::Bookmark,
                                                            Modified => Icon::Clock,
                                                            Actions => Icon::Play,
                                                            Connected => Icon::Graph,
                                                            Searches => Icon::Search,
                                                            Folders => Icon::Folder,
                                                            Orphans | Unresolved => Icon::Layers,
                                                        },
                                                        tokens().lavender,
                                                    );
                                                    let handle = ui.add(
                                                        Label::new(
                                                            RichText::new(kind.label())
                                                                .font(semibold(15.))
                                                                .color(tokens().text),
                                                        )
                                                        .sense(Sense::drag()),
                                                    );
                                                    let handle =
                                                        handle.on_hover_cursor(CursorIcon::Grab);
                                                    handle.dnd_set_drag_payload(Tile(kind));
                                                    studio_context_menu(&handle, 212., |ui| {
                                                        self.ws.dashboard.options(ui, kind)
                                                    });
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            icon_menu(
                                                                ui,
                                                                Icon::More,
                                                                "Widget options",
                                                                |ui| {
                                                                    self.ws
                                                                        .dashboard
                                                                        .options(ui, kind)
                                                                },
                                                            );
                                                        },
                                                    );
                                                });
                                                ui_menu_separator(ui);
                                                let height = (rows as f32 * (ROW + SPACE_XS)
                                                    - SPACE_XS)
                                                    .max(148. - 2. * SPACE_LG - 41.);
                                                ui.allocate_ui(
                                                    vec2(ui.available_width(), height),
                                                    |ui| {
                                                        ui.set_min_height(height);
                                                        self.widget(ui, kind, ids);
                                                    },
                                                );
                                            });
                                            let hover = ink(
                                                ui,
                                                tile.response.id.with("border"),
                                                tile.response.contains_pointer(),
                                                if tokens().motion_hover_glow {
                                                    HOVER_TIME
                                                } else {
                                                    0.
                                                },
                                            );
                                            if hover > 0. {
                                                paint_squircle_stroke(
                                                    ui.painter(),
                                                    tile.response.rect,
                                                    radius_lg(),
                                                    Stroke::new(
                                                        1_f32,
                                                        tokens().strong.gamma_multiply(hover),
                                                    ),
                                                );
                                            }
                                            if let Some(from) =
                                                tile.response.dnd_release_payload::<Tile>()
                                            {
                                                let widgets = &mut self.ws.dashboard.order;
                                                if let (Some(src), Some(dst)) = (
                                                    widgets.iter().position(|&k| k == from.0),
                                                    widgets.iter().position(|&k| k == kind),
                                                ) {
                                                    widgets.swap(src, dst)
                                                }
                                            }
                                        });
                                    }
                                });
                            }
                        });
                    });
            });
        });
    }
    fn widget_notes(&self, k: Widget) -> Vec<usize> {
        let data = &self.platform.insights.summary;
        let limit = self.ws.dashboard.limit(k);
        let notes = match k {
            Recent if self.enabled(Contribution::Recent) => {
                return self
                    .ws
                    .recent
                    .iter()
                    .filter_map(|p| self.g.path_id(p))
                    .take(limit)
                    .collect()
            }
            Favorites => {
                return self
                    .ws
                    .bookmarks
                    .iter()
                    .filter(|b| b.page.view == View::Note)
                    .filter_map(|b| self.g.path_id(&b.page.path))
                    .take(limit)
                    .collect()
            }
            Modified => &data.modified,
            Orphans => &data.orphans,
            Connected => &data.connected,
            Unresolved => &data.unresolved,
            _ => return Vec::new(),
        };
        notes.iter().copied().take(limit).collect()
    }

    fn widget(&mut self, ui: &mut Ui, k: Widget, ids: Vec<usize>) {
        let count = self.ws.dashboard.limit(k);
        let empty = |ui: &mut Ui, hint: &str| {
            let rect = ui.available_rect_before_wrap();
            let text = ui.painter().layout(
                hint.into(),
                medium(12.5),
                tokens().muted,
                rect.width().max(1.),
            );
            let center = rect.center() + vec2(0., 10.);
            draw_scaled(
                ui,
                center - vec2(0., text.size().y * 0.5 + 12.),
                Icon::Info,
                tokens().muted,
                0.85,
            );
            ui.painter()
                .galley(center - text.size() * 0.5, text, tokens().muted);
        };
        match k {
            Recent if !self.enabled(Contribution::Recent) => {
                empty(ui, "Enable Recent Activity in Extensions.");
                return;
            }
            Folders => {
                let mut choice = None;
                for b in self
                    .ws
                    .bookmarks
                    .iter()
                    .filter(|b| !b.folder.is_empty())
                    .take(count)
                {
                    if nav_row(ui, Icon::Folder, &b.folder, "", false, ROW).clicked() {
                        choice = Some(b.folder.clone());
                    }
                }
                if let Some(folder) = choice {
                    self.reveal(&format!("{folder}/"));
                    self.sidebar = true;
                    self.ws.section = 0;
                }
                if !self.ws.bookmarks.iter().any(|b| !b.folder.is_empty()) {
                    empty(ui, "Bookmark a folder in Library.");
                }
                return;
            }
            Searches => {
                if self.ws.saved_queries.is_empty() {
                    empty(ui, "Save a query in Search to see it here.");
                }
                let selected = self
                    .ws
                    .saved_queries
                    .iter()
                    .take(count)
                    .find(|q| nav_row(ui, Icon::Search, q, "", false, ROW).clicked())
                    .cloned();
                if let Some(q) = selected {
                    self.restore_query(q, true);
                    self.ws.layout.section = 1;
                }
                return;
            }
            Actions => {
                let random = self.available(Action::Random);
                for (name, action, icon) in [
                    ("Today's note", Action::Today, Icon::Clock),
                    ("New note", Action::NewNote, Icon::Plus),
                    ("Open note", Action::Open, Icon::File),
                    ("Find in space", Action::Search, Icon::Search),
                    ("Recent notes", Action::Recent, Icon::History),
                    ("Explore network", Action::Global, Icon::Graph),
                    ("Random note", Action::Random, Icon::Fit),
                ] {
                    if action == Action::Random && !random {
                        continue;
                    }
                    let (rect, row) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    row_fill(ui, &row, false);
                    draw_icon(
                        ui,
                        rect.left_center() + vec2(16., 0.),
                        icon,
                        tokens().secondary,
                    );
                    let mut label = rect.with_min_x(rect.left() + 34.);
                    let key = self.ws.keys.binding(action);
                    if !key.is_empty()
                        && ui
                            .painter()
                            .layout_no_wrap(key.into(), medium(11.5), tokens().secondary)
                            .size()
                            .x
                            + 130.
                            < rect.width()
                    {
                        let mut hint = ui.new_child(
                            UiBuilder::new()
                                .max_rect(row.rect.shrink2(vec2(6., 0.)))
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        ui_keycap(&mut hint, key);
                        label.max.x = hint.min_rect().left() - SPACE_SM;
                    }
                    ellipsis(ui, label, name, medium(13.), tokens().secondary, Align::Min);
                    row.widget_info(|| {
                        WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name)
                    });
                    if row
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(name)
                        .clicked()
                    {
                        self.execute(action, ui.ctx())
                    }
                }
                return;
            }
            _ => {}
        }
        if ids.is_empty() {
            empty(
                ui,
                if self.platform.insights.job.is_some() {
                    "Updating…"
                } else {
                    match k {
                        Recent => "Open a note to see it here.",
                        Favorites => "Bookmark a note to keep it here.",
                        _ => "Nothing here yet.",
                    }
                },
            );
        }
        for i in ids {
            let node = &self.g.nodes[i];
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            row_fill(ui, &r, false);
            let center = rect.left_center() + vec2(16., 0.);
            let color = if k == Unresolved {
                tokens().warning
            } else {
                node.color()
            };
            paint_squircle_filled(
                ui.painter(),
                Rect::from_center_size(center, Vec2::splat(22.)),
                radius_xs(),
                color.gamma_multiply(0.15),
            );
            draw_scaled(
                ui,
                center,
                if k == Unresolved {
                    Icon::Link
                } else {
                    Icon::File
                },
                color,
                0.76,
            );
            let mut text = rect.with_min_x(rect.left() + 34.);
            if k == Connected {
                let mut pill = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(6., 0.)))
                        .layout(Layout::right_to_left(Align::Center)),
                );
                badge(
                    &mut pill,
                    &format!("{} links", node.degree()),
                    tokens().lavender,
                );
                text.max.x = pill.min_rect().left() - SPACE_XS;
            } else if let Some((folder, _)) =
                node.path.rsplit_once('/').filter(|_| rect.width() > 250.)
            {
                let path = rect.with_min_x(rect.right() - (rect.width() * 0.32).min(152.));
                text.max.x = path.left();
                ellipsis(
                    ui,
                    path.shrink2(vec2(4., 0.)),
                    folder,
                    medium(12.),
                    tokens().muted,
                    Align::Max,
                );
            }
            search::draw(ui, text, 8., &node.title, tokens().text, 13.5, 1);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &node.title));
            if r.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(&node.path)
                .clicked()
            {
                if k == Unresolved {
                    self.show_graph(false);
                    self.jump(i, None);
                } else {
                    self.open_note(i, None, commands::open_mode(ui.ctx()));
                }
                break;
            }
        }
    }
}
#[test]
fn removed_widgets_are_skipped_when_decoding() {
    let home: Dashboard = serde_json::from_str(
        r#"{"order":["Study","Recent","Daily","Coverage","Orphans","Discovery"],
            "sizes":[["Network",3],["Recent",4],["Concepts",2]]}"#,
    )
    .unwrap();
    assert!(home.valid());
    assert_eq!(home.order, [Recent, Orphans]);
    assert_eq!(home.sizes, [(Recent, 4)]);
}
