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
        ui.set_min_width(154.);
        if kind != Actions {
            let mut size = self
                .sizes
                .iter()
                .find(|(k, _)| *k == kind)
                .map_or(self.rows, |v| v.1);
            if ui
                .add(Slider::new(&mut size, 1..=12).text("Rows"))
                .changed()
            {
                self.sizes.retain(|(k, _)| *k != kind);
                self.sizes.push((kind, size));
            }
            ui.separator();
        }
        if ui.add_enabled(i > 0, Button::new("Move earlier")).clicked() {
            self.order.swap(i, i - 1);
            ui.close();
        }
        if ui
            .add_enabled(i + 1 < self.order.len(), Button::new("Move later"))
            .clicked()
        {
            self.order.swap(i, i + 1);
            ui.close();
        }
        ui.separator();
        if ui.button("Remove widget").clicked() {
            self.order.remove(i);
            ui.close();
        }
    }
    fn edit(&mut self, ui: &mut Ui) {
        ui.add(
            TextEdit::singleline(&mut self.title)
                .hint_text("Title")
                .char_limit(80),
        );
        ui.add(
            TextEdit::singleline(&mut self.greeting)
                .hint_text("Greeting")
                .char_limit(160),
        );
        ui.checkbox(&mut self.manual, "Refresh summaries manually");
        ui.add(Slider::new(&mut self.columns, 1..=3).text("Columns"));
        ui.add(Slider::new(&mut self.rows, 2..=12).text("Rows per list"));
        ui.horizontal_wrapped(|ui| {
            for k in ALL {
                if ui
                    .selectable_label(self.order.contains(&k), format!("{k:?}"))
                    .clicked()
                {
                    if self.order.contains(&k) {
                        self.order.retain(|v| *v != k)
                    } else {
                        self.order.push(k)
                    }
                }
            }
        });
        if ui.button("Reset Home").clicked() {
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
        let pad = if ui.available_width() > 650. { 24 } else { 12 };
        egui_frame(tokens().bg, pad).show(ui, |ui| {
            self.backdrop(ui);
            ScrollArea::vertical().id_salt("home").show(ui, |ui| {
                if self.extension_home(ui) {
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    page_mark(ui, Icon::Layers);
                    ui.label(
                        RichText::new(&self.ws.dashboard.title)
                            .font(semibold(25.))
                            .color(tokens().text),
                    );
                    if self.ws.dashboard.manual && ui.button("Refresh").clicked() {
                        self.platform.insights = Default::default();
                        ui.ctx().request_repaint();
                    }
                    ui.menu_button("Customize", |ui| {
                        ui.set_max_width(280.);
                        self.ws.dashboard.edit(ui);
                        ui.checkbox(&mut self.ws.start_home, "Open Home on startup");
                    });
                });
                if !self.ws.dashboard.greeting.is_empty() {
                    ui.label(&self.ws.dashboard.greeting);
                } else if self.enabled(Contribution::Welcome) {
                    ui.label(self.welcome());
                }
                if self.enabled(Contribution::Statistics) {
                    ui.add_space(5.);
                    ui.colored_label(
                        tokens().secondary,
                        format!(
                            "{} notes    /    {} links    /    {} unresolved",
                            self.g.notes, self.g.links, self.g.missing
                        ),
                    );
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
                ui.add_space(14.);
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
                    ui.columns(cols, |columns| {
                        for (&kind, ui) in chunk.iter().zip(columns) {
                            ui.push_id(kind as u8, |ui| {
                                let tile = surface(tokens().panel, 14).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        glyph(
                                            ui,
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
                                                RichText::new(format!("{kind:?}"))
                                                    .font(semibold(15.))
                                                    .color(tokens().text),
                                            )
                                            .sense(Sense::drag()),
                                        );
                                        handle.dnd_set_drag_payload(Tile(kind));
                                        handle
                                            .context_menu(|ui| self.ws.dashboard.options(ui, kind));
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                icon_menu(ui, Icon::More, "Widget options", |ui| {
                                                    self.ws.dashboard.options(ui, kind)
                                                });
                                            },
                                        );
                                    });
                                    ui.separator();
                                    self.widget(ui, kind);
                                });
                                if let Some(from) = tile.response.dnd_release_payload::<Tile>() {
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
                    ui.add_space(6.);
                }
            });
        });
    }
    fn widget(&mut self, ui: &mut Ui, k: Widget) {
        let count = self
            .ws
            .dashboard
            .sizes
            .iter()
            .find(|(widget, _)| *widget == k)
            .map_or(self.ws.dashboard.rows, |v| v.1);
        let data = &self.platform.insights.summary;
        let ids: Vec<usize> = match k {
            Recent if !self.enabled(Contribution::Recent) => {
                ui.label("Enable Recent Activity in Extensions.");
                return;
            }
            Recent => self
                .ws
                .recent
                .iter()
                .filter_map(|p| self.g.path_id(p))
                .take(count)
                .collect(),
            Favorites => self
                .ws
                .bookmarks
                .iter()
                .filter(|b| b.page.view == View::Note)
                .filter_map(|b| self.g.path_id(&b.page.path))
                .take(count)
                .collect(),
            Modified => data.modified.clone(),
            Folders => {
                let mut choice = None;
                for b in self
                    .ws
                    .bookmarks
                    .iter()
                    .filter(|b| !b.folder.is_empty())
                    .take(count)
                {
                    if ui.button(&b.folder).clicked() {
                        choice = Some(b.folder.clone());
                    }
                }
                if let Some(folder) = choice {
                    self.reveal(&format!("{folder}/"));
                    self.sidebar = true;
                    self.ws.section = 0;
                }
                if !self.ws.bookmarks.iter().any(|b| !b.folder.is_empty()) {
                    ui.weak("Bookmark a folder in Library.");
                }
                return;
            }
            Orphans => data.orphans.clone(),
            Connected => data.connected.clone(),
            Unresolved => data.unresolved.clone(),
            Searches => {
                if self.ws.saved_queries.is_empty() {
                    ui.label("Save a query in Search to see it here.");
                }
                let selected = self
                    .ws
                    .saved_queries
                    .iter()
                    .take(count)
                    .find(|q| ui.button(q.as_str()).clicked())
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
                    ("Open note", Action::Open, Icon::File),
                    ("Find in space", Action::Search, Icon::Search),
                    ("Recent notes", Action::Recent, Icon::History),
                    ("Explore network", Action::Global, Icon::Graph),
                    ("Random note", Action::Random, Icon::Fit),
                ] {
                    if (action != Action::Random || random)
                        && nav_row(ui, icon, name, "", false, 28.).clicked()
                    {
                        self.execute(action, ui.ctx())
                    }
                }
                return;
            }
        };
        if ids.is_empty() {
            ui.weak(if self.platform.insights.job.is_some() {
                "Updating…"
            } else {
                match k {
                    Recent => "Open a note to see it here.",
                    Favorites => "Bookmark a note to keep it here.",
                    _ => "Nothing here yet.",
                }
            });
        }
        for i in ids.into_iter().take(count) {
            let node = &self.g.nodes[i];
            if k == Unresolved {
                ui.label(&node.title);
                continue;
            }
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
            row_fill(ui, &r, false);
            let center = rect.left_center() + vec2(13., 0.);
            ui.painter()
                .circle_filled(center, 10., node.color().gamma_multiply(0.15));
            draw_scaled(ui, center, Icon::File, node.color(), 0.72);
            let mut text = rect.with_min_x(rect.left() + 26.);
            if k == Connected {
                ui.painter().text(
                    rect.right_center() - vec2(6., 0.),
                    Align2::RIGHT_CENTER,
                    format!("{} links", node.degree()),
                    FontId::proportional(12.),
                    tokens().muted,
                );
                text.max.x -= 88.;
            }
            search::draw(ui, text, 5., &node.title, tokens().text, 13., 1);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &node.title));
            if r.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(&node.path)
                .clicked()
            {
                self.open_note(i, None, commands::open_mode(ui.ctx()));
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
