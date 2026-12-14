use super::commands::open_mode as mode;
use super::*;
use crate::graph::Node;
use rayon::prelude::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Weak,
};

mod discovery;
mod query;
pub(super) fn plugin_hits(g: &Graph, q: &str) -> Result<Vec<serde_json::Value>, String> {
    let terms = query::terms(q);
    if let Err(e) = &terms {
        return Err(e.clone());
    }
    let start = std::time::Instant::now();
    Ok(g.nodes
        .iter()
        .take(g.notes)
        .enumerate()
        .take_while(|_| start.elapsed() < std::time::Duration::from_millis(10))
        .filter(|(i, n)| query::rank_with_limit(*i, n, &terms, q, 1).is_some())
        .take(200)
        .map(|(_, n)| serde_json::json!({"path":n.path,"title":n.title}))
        .collect())
}
pub(super) fn valid_expression(q: &str) -> bool {
    query::terms(q).is_ok()
}
pub(super) use discovery::{aliases, properties, Discovery};
use query::{rank, terms, Hit};

pub(super) use crate::parse::frontmatter;
pub(super) fn color_matches(g: &Graph, q: &str) -> Result<Vec<bool>, String> {
    let q = q.trim();
    if q.is_empty() {
        return Ok(vec![false; g.nodes.len()]);
    }
    let expr = terms(q);
    if let Err(err) = &expr {
        return Err(err.clone());
    }
    let folded = q.to_lowercase();
    Ok(g.nodes
        .par_iter()
        .enumerate()
        .map(|(i, n)| query::rank_with_limit(i, n, &expr, &folded, 0).is_some())
        .collect())
}

#[test]
fn synthetic_vault_search_and_graph_cover_every_note() {
    let count = 200;
    let files: crate::parse::Files = (0..count)
        .map(|i| {
            let next = (i + 1) % count;
            let related = (i + 7) % count;
            let body = format!(
                "# Observation {i}\n\nOptical measurements for field work. \
                 [[Note {next}]] [[Note {related}]]\n"
            );
            let file = crate::parse::File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan(&body)),
            };
            (format!("Note {i}.md"), file)
        })
        .collect();
    let graph = Graph::build(&files);
    assert_eq!(graph.notes, count);
    assert_eq!(graph.edges.len(), count * 2);
    let expr = terms("content:measurements");
    let hits = graph
        .nodes
        .par_iter()
        .enumerate()
        .filter_map(|(i, n)| rank(i, n, &expr, "content:measurements"))
        .count();
    assert_eq!(hits, count);
}
// Limit retained snapshots even when the Rayon pool is busy. Each caller keeps
// just its newest pending operation and retries admission on the next poll.
const MAX_IN_FLIGHT: usize = 12;
static IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
type Operation = Box<dyn FnOnce() + Send>;
pub(super) struct Job<T> {
    pending: std::cell::Cell<Option<Operation>>,
    receiver: mpsc::Receiver<T>,
    cancel: Arc<AtomicBool>,
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl<T: Send + Default + 'static> Job<T> {
    pub(super) fn new(work: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        let run: Operation = Box::new(move || {
            if !token.load(Ordering::Relaxed) {
                let _ = sender.send(work(&token));
            }
        });
        let job = Self {
            pending: std::cell::Cell::new(Some(run)),
            receiver,
            cancel,
        };
        job.submit();
        job
    }
    fn submit(&self) {
        let Some(run) = self.pending.take() else {
            return;
        };
        if IN_FLIGHT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                (count < MAX_IN_FLIGHT).then_some(count + 1)
            })
            .is_err()
        {
            self.pending.set(Some(run));
            return;
        }
        rayon::spawn(move || {
            // An isolated operation owns its reply channel. A panic disconnects
            // the receiver and must not unwind out of the global worker pool.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
            IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
        });
    }
    pub(super) fn poll(&self, ctx: &Context) -> Option<T> {
        self.submit();
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                None
            }
            Err(mpsc::TryRecvError::Disconnected) => Some(T::default()),
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum OrderBy {
    #[default]
    Relevance,
    Title,
    Newest,
    Occurrences,
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Scope {
    refine: Refinement,
    sort: OrderBy,
    bookmarks_only: bool,
}
#[derive(Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Refinement {
    folders: String,
    within: String,
    group: bool,
}
#[derive(Default)]
pub(super) struct Results {
    refinement: Refinement,
    sort: OrderBy,
    bookmarked: Option<std::collections::BTreeSet<String>>,
    rows: Vec<Hit>,
    active: usize,
    follow: bool,
    job: Option<Job<Vec<Hit>>>,
    graph: Weak<Graph>,
    visible: Vec<bool>,
    origin: Option<usize>,
    query: String,
    error: Option<String>,
    expanded: Option<usize>,
    more: Option<Job<Option<Hit>>>,
    detail: Option<Hit>,
    pending: Option<u8>,
}

pub(super) fn excerpt(src: &str, pos: usize, limit: usize) -> String {
    let start = src[..pos].rfind('\n').map_or(0, |p| p + 1);
    let before = &src[start..pos];
    let tail = before
        .char_indices()
        .rev()
        .nth(limit / 3)
        .map_or(0, |(p, _)| p);
    let line = src[start + tail..].lines().next().unwrap_or("").trim();
    let mut s: String = line.chars().take(limit).collect();
    if s.len() < line.len() {
        s.push('…')
    }
    if tail > 0 {
        s.insert(0, '…')
    }
    s
}

impl App {
    pub(super) fn search(&mut self) {
        let alias = self
            .query
            .trim()
            .starts_with('@')
            .then(|| self.extension_query(self.query.trim()).to_owned());
        let q = alias.as_deref().unwrap_or_else(|| self.query.trim());
        let origin = self.route.start.filter(|_| self.route.waiting());
        let graph = Arc::downgrade(&self.g);
        let sort = self.ws.search_order;
        let bookmarked = self.platform.bookmarks_only.then(|| {
            self.ws
                .bookmarks
                .iter()
                .filter(|b| b.page.view == View::Note)
                .map(|b| b.page.path.clone())
                .collect::<std::collections::BTreeSet<_>>()
        });
        if self.results.refinement == self.platform.refine
            && self.results.sort == sort
            && self.results.bookmarked == bookmarked
            && self.results.graph.ptr_eq(&graph)
            && self.results.visible == self.shown
            && self.results.origin == origin
            && self.results.query == q
        {
            return;
        }
        self.results = Results {
            refinement: self.platform.refine.clone(),
            sort,
            bookmarked,
            graph,
            visible: self.shown.clone(),
            origin,
            query: q.to_string(),
            follow: true,
            ..Default::default()
        };
        self.hits.resize(self.g.nodes.len(), true);
        self.hits.fill(true);
        if q.is_empty() {
            return;
        }
        let expression = terms(q);
        if let Err(err) = &expression {
            self.results.error = Some(err.clone());
            return;
        }
        let g = self.g.clone();
        let mut shown = self.shown.clone();
        if let Some(paths) = &self.results.bookmarked {
            for (flag, node) in shown.iter_mut().zip(&g.nodes) {
                *flag &= paths.contains(&node.path);
            }
        }
        let folders = self
            .platform
            .refine
            .folders
            .split(';')
            .map(|s| s.trim().trim_matches('/'))
            .filter(|s| !s.is_empty())
            .map(|s| format!("{}/", s.to_lowercase()))
            .collect::<Vec<_>>();
        let within = self.platform.refine.within.trim().to_lowercase();
        let group = self.platform.refine.group;
        let query = q.to_lowercase();
        let work = move |cancel: &AtomicBool| {
            let mut rows: Vec<_> = g
                .nodes
                .par_iter()
                .enumerate()
                .filter(|(i, n)| {
                    !cancel.load(Ordering::Relaxed)
                        && shown[*i]
                        && (folders.is_empty() || folders.iter().any(|f| n.search.starts_with(f)))
                        && (within.is_empty()
                            || n.search.contains(&within)
                            || n.info.folded.contains(&within))
                        && (origin.is_none() || n.kind == Kind::Note && origin != Some(*i))
                })
                .filter_map(|(i, n)| rank(i, n, &expression, &query))
                .collect();
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            match sort {
                OrderBy::Relevance => rows.sort_unstable_by_key(|r| (r.rank, r.id)),
                OrderBy::Title => rows.sort_unstable_by_key(|r| (&g.nodes[r.id].title, r.id)),
                OrderBy::Newest => rows.sort_unstable_by_key(|r| {
                    (std::cmp::Reverse(g.nodes[r.id].info.modified), r.id)
                }),
                OrderBy::Occurrences => {
                    rows.sort_unstable_by_key(|r| (std::cmp::Reverse(r.matches.count), r.id))
                }
            }
            if group {
                rows.sort_by(|a, b| g.nodes[a.id].domain.cmp(&g.nodes[b.id].domain));
            }
            rows
        };
        if self.g.nodes.len() <= 16 {
            self.finish_search(work(&AtomicBool::new(false)));
        } else {
            self.results.job = Some(Job::new(work));
        }
    }
    fn finish_search(&mut self, rows: Vec<Hit>) {
        self.results.job = None;
        self.hits.fill(false);
        for hit in &rows {
            self.hits[hit.id] = true;
        }
        self.results.rows = rows;
    }
    pub(super) fn jump(&mut self, id: usize, offset: Option<usize>) {
        self.select(Some(id), true);
        self.reader.links = false;
        self.reader.source = false;
        self.reader.mark = offset;
        self.reader.scroll = offset.is_some();
    }
    fn query_scope(&self) -> Scope {
        Scope {
            refine: self.platform.refine.clone(),
            sort: self.ws.search_order,
            bookmarks_only: self.platform.bookmarks_only,
        }
    }
    pub(super) fn restore_query(&mut self, q: String, saved: bool) {
        let options = if saved {
            &self.ws.query_options
        } else {
            &self.ws.recent_options
        };
        let scope = options.get(&q).cloned().unwrap_or_else(|| Scope {
            sort: self.ws.search_order,
            ..Default::default()
        });
        self.query = q;
        self.platform.refine = scope.refine;
        self.platform.bookmarks_only = scope.bookmarks_only;
        self.ws.search_order = scope.sort;
        self.search();
    }
    fn save_query(&mut self) {
        let q = self.query.trim().to_owned();
        if q.is_empty() {
            return;
        }
        self.ws.query_options.insert(q.clone(), self.query_scope());
        if !self.ws.saved_queries.contains(&q) {
            self.ws.saved_queries.push(q);
        }
        self.remember_query();
    }
    fn remember_query(&mut self) {
        let q = self.query.trim();
        if q.is_empty() {
            return;
        }
        self.ws.searches.retain(|s| s != q);
        self.ws.searches.insert(0, q.to_owned());
        self.ws.searches.truncate(32);
        self.ws
            .recent_options
            .insert(q.to_owned(), self.query_scope());
        self.ws
            .recent_options
            .retain(|key, _| self.ws.searches.contains(key));
    }
    fn open_hit(&mut self, id: usize, offset: Option<usize>, mode: u8) {
        self.remember_query();
        self.close_search();
        if mode == 4 && id < self.g.notes {
            self.open_note(id, offset, 0);
            self.start_split();
        } else if self.route.waiting() {
            self.finish_route(id);
        } else if id >= self.g.notes || (self.ws.view() == View::Graph && mode == 0) {
            if self.ws.view() != View::Graph {
                self.show_graph(false);
            }
            self.jump(id, offset);
            self.ws.right = true;
            self.ws.inspector = 0;
        } else {
            self.open_note(id, offset, mode);
        }
    }
    pub(super) fn leave_passages(&mut self, ctx: &Context) -> bool {
        if self.results.expanded.take().is_none() {
            return false;
        }
        self.results.more = None;
        self.results.detail = None;
        self.results.follow = true;
        ctx.memory_mut(|m| m.request_focus(Id::new("note search")));
        true
    }
    pub(super) fn close_search(&mut self) {
        self.results.expanded = None;
        self.results.more = None;
        self.results.detail = None;
        self.results.pending = None;
        self.ws.section = self.ws.view().section(0);
    }
    pub(super) fn search_history(&mut self, ui: &mut Ui) {
        let mut selected = None;
        ScrollArea::vertical().id_salt("queries").show(ui, |ui| {
            for (title, queries, saved) in [
                ("SAVED SEARCHES", &self.ws.saved_queries, true),
                ("RECENT SEARCHES", &self.ws.searches, false),
            ] {
                context_heading(ui, title, |_| {});
                if queries.is_empty() {
                    context_hint(
                        ui,
                        if saved {
                            "Save a search to reuse it here."
                        } else {
                            "No recent searches."
                        },
                    );
                }
                for q in queries {
                    if context_row(
                        ui,
                        if saved { Icon::Bookmark } else { Icon::History },
                        q,
                        "",
                        None,
                        self.query == *q,
                    )
                    .on_hover_text(q)
                    .clicked()
                    {
                        selected = Some((q.clone(), saved))
                    }
                }
                ui.add_space(8.);
            }
        });
        if let Some((q, saved)) = selected {
            self.restore_query(q, saved)
        }
    }
    pub(super) fn poll_search(&mut self, ctx: &Context) {
        let raw = self.query.trim();
        if raw.starts_with('@') && self.extension_query(raw) != self.results.query {
            self.search();
        }
        if let Some(rows) = self.results.job.as_ref().and_then(|j| j.poll(ctx)) {
            self.finish_search(rows);
        }
    }
    pub(super) fn search_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let field = Id::new("note search");
        let mut accept = None;
        if !self.commands.is_open()
            && self.results.expanded.is_none()
            && ctx.memory(|m| m.has_focus(field))
        {
            for (modifiers, action) in [
                (Modifiers::ALT, 4),
                (Modifiers::COMMAND, 1),
                (Modifiers::SHIFT, 2),
                (Modifiers::NONE, 0),
            ] {
                if ctx.input_mut(|i| i.consume_key(modifiers, Key::Enter)) {
                    accept = Some(action);
                    break;
                }
            }
            for (key, step) in [(Key::ArrowUp, -1), (Key::ArrowDown, 1)] {
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                    self.results.active = self
                        .results
                        .active
                        .saturating_add_signed(step)
                        .min(self.results.rows.len().saturating_sub(1));
                    self.results.follow = true;
                }
            }
        }
        let hint = if self.route.waiting() {
            "Choose destination…"
        } else {
            "Search notes"
        };
        let response = super::field(ui, &mut self.query, hint, field);
        if response.changed() {
            self.search();
        }
        if response.clicked() || response.changed() || response.gained_focus() {
            self.sidebar = true;
            self.ws.section = 1;
        }
        if let Some(action) = accept {
            self.results.pending = Some(action);
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.results.pending = None;
        }
        if self.results.job.is_none() {
            if let Some(mode) = self.results.pending.take() {
                if let Some(hit) = self.results.rows.get(self.results.active) {
                    response.surrender_focus();
                    self.open_hit(hit.id, hit.offset, mode);
                }
            }
        }
    }
    pub(super) fn search_panel(&mut self, ui: &mut Ui) {
        self.contributions_ui(ui, extensions::Slot::Search);
        if self.g.notes == 0 {
            self.empty_vault(ui);
            return;
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Search")
                    .font(semibold(18.))
                    .color(tokens().text),
            );
            if !self.query.is_empty() && icon_button(ui, Icon::Close, "Clear query").clicked() {
                self.query.clear();
                self.search();
                ui.memory_mut(|m| m.request_focus(Id::new("note search")));
            }

            if !self.query.trim().is_empty() && self.results.error.is_none() {
                let saved = self
                    .ws
                    .saved_queries
                    .iter()
                    .position(|s| s == self.query.trim());
                if ui
                    .small_button(if saved.is_some() { "Unsave" } else { "Save" })
                    .clicked()
                {
                    if let Some(i) = saved {
                        let old = self.ws.saved_queries.remove(i);
                        self.ws.query_options.remove(&old);
                    } else {
                        self.save_query();
                    }
                }
            }
            icon_menu(ui, Icon::Filter, "Search filters and syntax", |ui| {
                for d in &self.g.domains.clone() {
                    if ui.button(d).clicked() {
                        self.query = format!("path:\"{}\" {}", d, self.query);
                        self.search();
                        ui.close()
                    }
                }
                ui.separator();
                ui.set_max_width(300.);
                for sample in [
                    r#"path:"Folder Name" "phrase""#,
                    r#"file:INDEX -tag:#archived"#,
                    r#"content:"part" OR /rig\d+/"#,
                    "line:(blue green)",
                    "block:(a b)",
                    "section:(CFrame rotation)",
                    "heading:Introduction",
                    "code:print",
                    "alias:guide",
                    "task:review",
                    "task-todo:read",
                    "task-done:check",
                    "[status:verified]",
                    "match-case:API",
                    "ignore-case:alpha",
                ] {
                    if ui.button(sample).clicked() {
                        self.query = sample.into();
                        self.search();
                        ui.close();
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            let mut changed = ui
                .checkbox(&mut self.platform.bookmarks_only, "Bookmarked notes")
                .changed();
            changed |= ui
                .checkbox(&mut self.platform.refine.group, "Group by domain")
                .changed();
            let refined = !self.platform.refine.folders.trim().is_empty()
                || !self.platform.refine.within.trim().is_empty();
            let refine = ui.menu_button(
                if refined {
                    "Refine · Active"
                } else {
                    "Refine"
                },
                |ui| {
                    ui.label("Folder paths from the space root, separated by ;");
                    changed |= ui
                        .add(
                            TextEdit::singleline(&mut self.platform.refine.folders)
                                .hint_text("Research; Archive/2025")
                                .char_limit(800),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            TextEdit::singleline(&mut self.platform.refine.within)
                                .hint_text("Within results…")
                                .char_limit(256),
                        )
                        .changed();
                    if ui.button("Clear refinements").clicked() {
                        self.platform.refine = Default::default();
                        changed = true;
                    }
                },
            );
            let orders = [
                (OrderBy::Relevance, "Best match"),
                (OrderBy::Title, "Title"),
                (OrderBy::Newest, "Modified"),
                (OrderBy::Occurrences, "Occurrences"),
            ];
            changed |= view_choices(
                ui,
                "result-order",
                &mut self.ws.search_order,
                &orders,
                "Sort results",
            );
            if changed {
                if refine.inner.is_none() {
                    ui.memory_mut(|m| m.request_focus(Id::new("note search")));
                }
                self.search()
            }
        });
        if self.query.trim().is_empty() {
            ui.weak("Search the visible collection by title, path, metadata or body.");
            if !self.sidebar || ui.ctx().content_rect().width() < 820. {
                self.search_history(ui)
            } else {
                self.recent_notes(ui)
            }
            return;
        }
        if let Some(err) = &self.results.error {
            ui.colored_label(tokens().error, err);
            if ui.button("Clear search").clicked() {
                self.query.clear();
                self.search();
                ui.memory_mut(|m| m.request_focus(Id::new("note search")));
            }
            return;
        }
        if self.results.job.is_some() {
            ui.spinner();
            return;
        }
        if let Some(index) = self.results.expanded {
            self.passage_list(ui, index);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Results")
                    .font(medium(13.))
                    .color(tokens().text),
            );
            badge(ui, &self.results.rows.len().to_string(), tokens().lavender);
            ui.weak("Network visibility     ·     Alt+Enter to edit");
        });
        if self.results.rows.is_empty() {
            ui.add_space(16.);
            ui.label("No matches. Try fewer terms or review the network filters.");
            if ui.button("Clear search").clicked() {
                self.query.clear();
                self.search();
                ui.memory_mut(|m| m.request_focus(Id::new("note search")));
            }
            return;
        }
        let height = 86.;
        let panel = ui.available_rect_before_wrap();
        ui.painter().rect(
            panel,
            tokens().radius,
            tokens().panel,
            Stroke::new(1_f32, tokens().border),
            StrokeKind::Inside,
        );
        ui.add_space(6.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("search list")
            .auto_shrink([false, false]);
        if self.results.follow {
            scroll = scroll.vertical_scroll_offset(
                self.results.active.saturating_sub(2) as f32
                    * (height + ui.spacing().item_spacing.y),
            );
            self.results.follow = false;
        }
        let mut go = None;
        scroll.show_rows(ui, height, self.results.rows.len(), |ui, range| {
            for index in range {
                let hit = &self.results.rows[index];
                let n = &self.g.nodes[hit.id];
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let rect = rect.shrink2(vec2(6., 0.));
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom() + 1.,
                    Stroke::new(1_f32, tokens().subtle),
                );
                let count = hit.matches.count;
                let mut open = rect;
                let split =
                    Rect::from_center_size(rect.right_center() - vec2(20., 0.), Vec2::splat(26.));
                let split_r = ui.interact(split, ui.id().with(("split", index)), Sense::click());
                split_r.widget_info(|| {
                    WidgetInfo::labeled(
                        WidgetType::Button,
                        true,
                        format!("Open {} beside", n.title),
                    )
                });
                row_fill(ui, &split_r, false);
                if split_r.on_hover_text("Open beside   Shift+Enter").clicked() {
                    self.open_hit(hit.id, hit.offset, 2);
                    return;
                }
                open.max.x -= 42.;
                if count > 0 {
                    let button =
                        Rect::from_min_size(rect.right_top() - vec2(106., -8.), vec2(62., 24.));
                    // The virtual row already advanced the cursor by its full height.
                    if ui
                        .place(
                            button,
                            Button::new(format!(
                                "{count} {}",
                                if count == 1 { "hit" } else { "hits" }
                            ))
                            .small()
                            .truncate(),
                        )
                        .on_hover_text("Show passages")
                        .clicked()
                    {
                        self.results.active = index;
                        self.results.expanded = Some(index);
                    }
                    open.max.x = button.left() - 2.;
                }
                let res = ui.interact(open, ui.id().with(("search", index)), Sense::click());
                res.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::SelectableLabel,
                        true,
                        index == self.results.active,
                        &n.title,
                    )
                });
                row_fill(ui, &res, index == self.results.active);
                draw_icon(ui, split.center(), Icon::Split, tokens().secondary);
                let active = index == self.results.active;
                if active {
                    ui.painter().vline(
                        open.left() + 1.,
                        open.y_range().shrink(11.),
                        Stroke::new(2_f32, tokens().accent),
                    );
                }
                open.min.x += 16.;
                if self.results.refinement.group {
                    draw(
                        ui,
                        open,
                        5.,
                        &format!("{}   /   {}", n.domain, n.title),
                        tokens().text,
                        15.,
                        1,
                    );
                } else {
                    draw(
                        ui,
                        open,
                        4.,
                        &n.title,
                        if active {
                            tokens().lavender
                        } else {
                            tokens().text
                        },
                        17.,
                        1,
                    );
                }
                draw(ui, open, 27., &n.path, tokens().muted, 12.5, 1);
                // Prefer a prose excerpt over a match in YAML or a heading.
                let src = n.info.source.as_ref();
                let body = frontmatter(src).map_or(0, |(_, b)| src.len() - b.len());
                let spans = &hit.matches.spans;
                let example = spans.iter().find(|s| {
                    s.start >= body
                        && !src[..s.start]
                            .rsplit('\n')
                            .next()
                            .unwrap_or("")
                            .trim_start()
                            .starts_with('#')
                });
                if let Some(first) = example.or_else(|| spans.first()) {
                    draw_passage(ui, open, &n.info.source, first, 44., 2);
                } else {
                    draw(ui, open, 44., &n.info.preview, tokens().secondary, 12.5, 2);
                }
                if res.on_hover_ui(|ui| self.preview(ui, hit.id)).clicked() {
                    go = Some((hit.id, hit.offset, index));
                }
            }
        });
        if let Some((id, offset, index)) = go {
            self.results.active = index;
            self.open_hit(id, offset, mode(ui.ctx()));
        }
    }
    fn passage_list(&mut self, ui: &mut Ui, index: usize) {
        if let Some(row) = self.results.more.as_ref().and_then(|j| j.poll(ui.ctx())) {
            self.results.detail = row;
            self.results.more = None;
        }
        let hit = self
            .results
            .detail
            .as_ref()
            .unwrap_or(&self.results.rows[index]);
        let n = &self.g.nodes[hit.id];
        if ui.button("‹ Results").clicked() {
            self.leave_passages(ui.ctx());
            return;
        }
        ui.colored_label(tokens().text, &n.title);
        ui.weak(&n.path);
        let spans = &hit.matches.spans;
        ui.weak(format!(
            "Showing {} of {} occurrences",
            spans.len(),
            hit.matches.count
        ));
        if self.results.more.is_some() {
            ui.spinner();
        } else if spans.len() < hit.matches.count
            && ui.small_button("Show more occurrences").clicked()
        {
            let g = self.g.clone();
            let q = self.results.query.clone();
            let id = hit.id;
            let limit = spans.len().saturating_mul(2);
            self.results.more = Some(Job::new(move |_| {
                query::rank_with_limit(id, &g.nodes[id], &terms(&q), &q.to_lowercase(), limit)
            }));
        }
        let mut selected = None;
        ScrollArea::vertical()
            .id_salt(("passages", hit.id))
            .show_rows(ui, 86., spans.len(), |ui, range| {
                for span in &spans[range] {
                    let (rect, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 86.), Sense::click());
                    row_fill(ui, &res, false);
                    let line = n.info.lines.partition_point(|&i| i <= span.start);
                    res.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            true,
                            format!("Open {} at line {line}", n.title),
                        )
                    });
                    draw(
                        ui,
                        rect,
                        0.,
                        &format!("Line {line}"),
                        tokens().muted,
                        12.,
                        1,
                    );
                    draw_passage(ui, rect, &n.info.source, span, 20., 4);
                    if res.clicked() {
                        selected = Some(span.start);
                    }
                }
            });
        if let Some(offset) = selected {
            self.open_hit(hit.id, Some(offset), mode(ui.ctx()));
        }
    }
}
pub(super) fn draw(ui: &Ui, rect: Rect, y: f32, s: &str, color: Color32, size: f32, lines: usize) {
    let mut job = text::LayoutJob::default();
    job.append(s, 0., TextFormat::simple(FontId::proportional(size), color));
    paint(ui, rect, y, job, lines);
}
fn draw_passage(ui: &Ui, rect: Rect, s: &str, span: &std::ops::Range<usize>, y: f32, lines: usize) {
    let before = s[..span.start]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c != '\n')
        .take(8 * lines)
        .last()
        .map_or(span.start, |(p, _)| p);
    let after = span.end
        + s[span.end..]
            .char_indices()
            .nth(50 * lines)
            .map_or(s.len() - span.end, |(p, _)| p);
    let after = s[span.end..after]
        .find('\n')
        .map_or(after, |n| span.end + n);
    let mut job = text::LayoutJob::default();
    let normal = TextFormat::simple(FontId::proportional(13.), tokens().secondary);
    let highlight = TextFormat {
        background: tokens().purple_bg,
        color: tokens().lavender,
        ..normal.clone()
    };
    if before > 0 && !s[..before].ends_with('\n') {
        job.append("…", 0., normal.clone())
    }
    job.append(&s[before..span.start], 0., normal.clone());
    let key: String = s[span.clone()].chars().take(150).collect();
    job.append(&key, 0., highlight);
    job.append(&s[span.end..after], 0., normal);
    paint(ui, rect, y, job, lines);
}
fn paint(ui: &Ui, rect: Rect, y: f32, mut job: text::LayoutJob, lines: usize) {
    job.wrap.max_width = (rect.width() - 10.).max(1.);
    job.wrap.max_rows = lines;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(rect.min + vec2(4., y), galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{scan, File};
    #[test]
    fn switching_cached_notes_and_searching_complete() {
        use std::time::{Duration, Instant};
        let ctx = Context::default();
        let mut app = App::new("tests/fixtures/performance".into(), &ctx);
        let files: crate::parse::Files = (0..32)
            .map(|i| {
                let file = File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(scan("A note about Motor6D and CFrame.")),
                };
                (format!("Topic {i}.md"), file)
            })
            .collect();
        app.g = Arc::new(Graph::build(&files));
        app.nav.index(&app.g);
        for turn in 0..4 {
            let id = turn % 2;
            app.open_note(id, None, 0);
            app.sync();
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1360., 870.))),
                    ..Default::default()
                },
                |ctx| {
                    app.panels(ctx);
                    CentralPanel::default().show(ctx, |ui| app.full_note(ui, id));
                },
            );
            assert_eq!(app.selected, Some(id));
        }
        for q in ["Motor6D", "path:Topic", "content:CFrame", "tag:reading"] {
            let start = Instant::now();
            app.query = q.into();
            app.search();
            while app.results.job.is_some() {
                app.poll_search(&ctx);
                assert!(start.elapsed() < Duration::from_secs(8), "{q}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    #[test]
    fn background_results_reach_graph_after_leaving_search() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/query-graph"), &ctx);
        let names = (0..24).map(|i| format!("Topic {i}.md")).collect::<Vec<_>>();
        let rows = names
            .iter()
            .enumerate()
            .map(|(i, p)| (p.as_str(), if i % 2 == 0 { "motor" } else { "gear" }))
            .collect::<Vec<_>>();
        app.g = Arc::new(fixture(&rows));
        app.shown = vec![true; 24];
        app.query = "content:motor".into();
        app.search();
        app.close_search();
        let start = std::time::Instant::now();
        while app.results.job.is_some() {
            app.poll_search(&ctx);
            assert!(start.elapsed().as_secs() < 5);
            std::thread::yield_now();
        }
        assert_eq!(app.hits.iter().filter(|&&v| v).count(), 12);
        let mut titles = vec![];
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.search_panel(ui));
            },
        );
        for s in output.shapes {
            if let Shape::Text(text) = s.shape {
                if text.galley.text().starts_with("Topic ") && !text.galley.text().ends_with(".md")
                {
                    titles.push(text.pos.y)
                }
            }
        }
        assert!(titles.len() >= 4);
        assert!(titles.windows(2).all(|pair| pair[1] - pair[0] >= 84.));
    }
    #[test]
    fn quoted_body_with_scopes_and_unicode_offsets() {
        let text = "---\ntags: [rig]\n---\nİstanbul • One Rigid Part";
        let g = Graph::build(
            &[(
                "Folder One/INDEX.md".into(),
                File {
                    stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                    data: Some(scan(text)),
                },
            )]
            .into(),
        );
        let q = r#"path:"folder one/" tag:#rig content:"one rigid part""#;
        let hit = rank(0, &g.nodes[0], &terms(q), q).unwrap();
        assert_eq!(hit.offset, text.find("One Rigid"));
        assert!(rank(0, &g.nodes[0], &terms("tag:other"), "tag:other").is_none());
        assert!(rank(0, &g.nodes[0], &terms("content:inx"), "content:inx").is_none());
        assert!(excerpt(text, hit.offset.unwrap(), 46).contains("One Rigid Part"));
    }

    pub(super) fn fixture(notes: &[(&str, &str)]) -> Graph {
        Graph::build(
            &notes
                .iter()
                .map(|&(p, text)| {
                    (
                        p.to_string(),
                        File {
                            stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                            data: Some(scan(text)),
                        },
                    )
                })
                .collect(),
        )
    }
    #[test]
    fn operators_are_scoped_to_the_same_region() {
        let s="---\nstatus: verified\ntags: [animation/rig]\n---\n# CFrame\nblue\nrotation\n\n- [ ] test API\n- [x] clean\n# Axis\nred";
        let g = fixture(&[("20 R6 Animation/Pivot.md", s)]);
        let test = |q: &str| rank(0, &g.nodes[0], &terms(q), q).is_some();
        for query in [
            r#"path:"20 R6 Animation" "CFrame""#,
            "file:Pivot tag:#animation -path:_meta",
            "[status:verified]",
            "[status]",
            "(missing OR /bl.e/) -file:bad",
            "task:clean",
            "task-todo:API",
            "task-done:clean",
            "match-case:API",
            "ignore-case:API",
            "section:(CFrame rotation)",
            "block:(blue rotation)",
            "line:(test API)",
        ] {
            assert!(test(query), "{query}");
        }
        for query in [
            "[status:wrong]",
            "task-done:API",
            "task-todo:clean",
            "line:(blue rotation)",
            "block:(blue API)",
            "section:(rotation red)",
            "match-case:api",
            "-(blue OR red)",
            "/invalid[/",
            "(",
        ] {
            assert!(!test(query), "{query}");
        }
    }
    #[test]
    fn exclusions_are_literal_and_frontmatter_accepts_eof() {
        let g = fixture(&[("Racing.md", "example")]);
        assert!(rank(0, &g.nodes[0], &terms("rig"), "rig").is_some());
        assert!(rank(0, &g.nodes[0], &terms("-rig"), "-rig").is_some());
        assert!(rank(0, &g.nodes[0], &terms("-racing"), "-racing").is_none());
        assert_eq!(frontmatter("---\nx: 3\n---"), Some(("x: 3\n", "")));
        assert_eq!(frontmatter("---\n---\nbody"), Some(("", "body")));
    }
    #[test]
    fn or_unions_before_sampling_and_keeps_best_cost() {
        let g = fixture(&[
            ("Beam.md", &"beam particle\n".repeat(300)),
            ("Beam emitters.md", "beam"),
        ]);
        let node = &g.nodes[g.path_id("Beam.md").unwrap()];
        for q in [
            "beam OR beam",
            "line:beam OR content:beam",
            "line:(beam OR beam)",
        ] {
            let hit = rank(0, node, &terms(q), q).unwrap();
            assert_eq!(hit.matches.count, 300);
            assert_eq!(hit.matches.spans.len(), 128);
        }
        for q in ["beam OR particle", "particle OR beam"] {
            let hit = rank(0, node, &terms(q), q).unwrap();
            assert_eq!(hit.matches.count, 600);
            assert_eq!(hit.rank, 4);
        }
    }
    #[test]
    fn scoped_queries_and_overlapping_occurrences_keep_source_offsets() {
        let src =
            "---\naliases: [Handbook]\n---\n# Overview\n\nColours\n\n```rust\nprintln!(42);\n```\n";
        let g = fixture(&[("Guide.md", src)]);
        let hit = |q: &str| rank(0, &g.nodes[0], &terms(q), q);
        assert!(hit("alias:Handbook").is_some());
        assert!(hit("heading:Colours").is_none());
        assert!(hit("heading:Overview").is_some());
        assert!(hit("code:Colours").is_none());
        assert_eq!(hit("code:println").unwrap().offset, src.find("println"));
        for q in ["colou OR ours", "colou ours", "Colours Colours"] {
            let h = hit(q).unwrap();
            assert_eq!(h.matches.count, 1);
            assert_eq!(&src[h.matches.spans[0].clone()], "Colours");
        }
    }
    #[test]
    fn occurrence_samples_are_bounded_while_counts_are_exact() {
        let g = fixture(&[("X.md", &"é".repeat(300))]);
        let hit = rank(0, &g.nodes[0], &terms("content:É"), "é").unwrap();
        assert_eq!(hit.matches.count, 300);
        assert_eq!(hit.matches.spans.len(), 128);
        assert_eq!(hit.matches.spans[1], 2..4);
        let detail = query::rank_with_limit(0, &g.nodes[0], &terms("content:É"), "é", 512).unwrap();
        assert_eq!(detail.matches.spans[299], 598..600);
        assert_eq!(color_matches(&g, "content:É").unwrap(), [true]);
    }
    #[test]
    fn refining_results_does_not_reuse_a_stale_snapshot() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g = Arc::new(fixture(&[
            ("A/One.md", "needle target"),
            ("AB/Two.md", "needle target"),
            ("C/Sub/Three.md", "needle other"),
        ]));
        app.shown = vec![true; app.g.nodes.len()];
        app.query = "needle".into();
        app.search();
        assert_eq!(app.results.rows.len(), 3);
        app.platform.refine.folders = "A; C/Sub".into();
        app.search();
        assert_eq!(app.results.rows.len(), 2);
        app.platform.refine.within = "target".into();
        app.search();
        assert_eq!(app.results.rows.len(), 1);
        assert_eq!(app.g.nodes[app.results.rows[0].id].path, "A/One.md");
    }
    #[test]
    fn saved_and_recent_search_filters_survive_restart_independently() {
        let ctx = Context::default();
        let mut a = App::new(Default::default(), &ctx);
        a.g = Arc::new(fixture(&[
            ("A/One.md", "light ray"),
            ("B/Two.md", "light beam"),
        ]));
        a.shown = vec![true, true];
        a.query = "light".into();
        a.platform.refine.folders = "B".into();
        a.platform.refine.group = true;
        a.ws.search_order = OrderBy::Title;
        a.save_query();
        a.save_query();
        assert_eq!(a.ws.saved_queries.len(), 1);
        a.platform.refine.folders = "A".into();
        a.ws.search_order = OrderBy::Newest;
        a.remember_query();
        a.ws.fix();
        a.ws = Workspace::decode(&serde_json::to_vec(&a.ws).unwrap()).unwrap();
        a.restore_query("light".into(), true);
        assert!(a.platform.refine.group && a.ws.search_order == OrderBy::Title);
        assert_eq!(a.hits, [false, true]);
        a.restore_query("light".into(), false);
        assert!(a.ws.search_order == OrderBy::Newest);
        assert_eq!(a.hits, [true, false]);
    }
    #[test]
    fn bookmark_filter_and_sort_are_part_of_the_query_identity() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g = Arc::new(fixture(&[("A.md", "label"), ("B.md", "label label")]));
        app.shown = vec![true, true];
        app.query = "label".into();
        app.ws.search_order = OrderBy::Occurrences;
        app.search();
        assert_eq!(app.results.rows[0].id, 1);
        app.ws.search_order = OrderBy::Title;
        app.search();
        assert_eq!(app.results.rows[0].id, 0);
        app.platform.bookmarks_only = true;
        app.search();
        assert!(app.results.rows.is_empty());
        app.ws.bookmarks.push(Bookmark {
            page: Place {
                view: View::Note,
                path: "B.md".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        app.search();
        assert_eq!(app.hits, [false, true]);
    }
    #[test]
    fn replacing_search_cancels_old_worker_and_reloads_invalidate_results() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures"), &ctx);
        let names = (0..20).map(|i| format!("Note {i}.md")).collect::<Vec<_>>();
        let rows = names
            .iter()
            .map(|p| (p.as_str(), "first value"))
            .collect::<Vec<_>>();
        app.g = Arc::new(fixture(&rows));
        app.shown = vec![true; rows.len()];
        app.query = "content:first".into();
        app.search();
        let cancel = app.results.job.as_ref().unwrap().cancel.clone();
        app.query = "content:second".into();
        app.search();
        assert!(cancel.load(Ordering::Relaxed));
        let old = app.results.job.as_ref().unwrap().cancel.clone();
        app.g = Arc::new(fixture(&[("Changed.md", "second value")]));
        app.shown = vec![true];
        app.search();
        assert!(old.load(Ordering::Relaxed));
        assert_eq!(app.results.rows.len(), 1);
        assert_eq!(app.results.rows[0].offset, Some(0));
    }
}

#[test]
fn escape_closes_passages_before_returning_to_home() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    app.show_view(View::Home);
    app.execute(Action::Search, &ctx);
    app.results.expanded = Some(0);
    for expected in [1, 11] {
        let _ = ctx.run(
            RawInput {
                events: vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| app.shortcuts(ctx),
        );
        assert_eq!(app.ws.section, expected);
        assert_eq!(app.results.expanded, None);
    }
}
