use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Weak,
};
#[derive(Default)]
struct Folder {
    children: BTreeMap<String, Folder>,
    notes: Vec<usize>,
    count: usize,
}
impl Folder {
    fn flatten(
        &mut self,
        g: &Graph,
        sort: usize,
        expanded: &BTreeSet<String>,
        out: &mut Vec<Row>,
        all: bool,
    ) {
        for (path, f) in &mut self.children {
            out.push(Row::Folder(path.clone(), f.count));
            if all || expanded.contains(path) {
                f.flatten(g, sort, expanded, out, all)
            }
        }
        self.notes.sort_by_cached_key(|&i| {
            let n = &g.nodes[i];
            (
                std::cmp::Reverse(match sort {
                    1 => n.info.modified,
                    2 => n.degree() as u64,
                    _ => 0,
                }),
                n.title.to_lowercase(),
            )
        });
        out.extend(self.notes.iter().copied().map(Row::Note))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Folder(String, usize),
    Note(usize),
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum CursorTarget {
    Folder(String),
    Note(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct ProjectionKey {
    graph_rev: u64,
    filter: String,
    sort: usize,
    expanded: BTreeSet<String>,
}
#[derive(Default)]
pub(super) struct Explorer {
    pub aliases: Vec<Vec<String>>,
    pub filter: String,
    rows: Vec<Row>,
    key: Option<ProjectionKey>,
    graph: Weak<Graph>,
    graph_rev: u64,
    projection_epoch: u64,
    pending_key: Option<ProjectionKey>,
    projection_job: Option<search::Job<(u64, ProjectionKey, Vec<Row>)>>,
    cursor: usize,
    cursor_target: Option<CursorTarget>,
    keyboard: bool,
    tags: Vec<(String, usize)>,
    tag_rows: Vec<usize>,
    tag_filter: String,
    frequency: bool,
    pub outline: String,
    pub group: String,
}
impl Explorer {
    pub fn index(&mut self, g: &Graph) {
        self.aliases.clear();
        self.rows.clear();
        self.key = None;
        self.pending_key = None;
        self.projection_job = None;
        self.graph_rev = self.graph_rev.wrapping_add(1);
        self.projection_epoch = self.projection_epoch.wrapping_add(1);
        let mut counts = BTreeMap::<String, usize>::new();
        for n in &g.nodes[..g.notes] {
            self.aliases.push(
                search::aliases(&n.info.source)
                    .into_iter()
                    .map(|a| a.to_lowercase())
                    .collect(),
            );
            let mut tags = BTreeSet::new();
            for t in &n.info.tags {
                tags.insert(t.as_str());
                for (i, _) in t.match_indices('/') {
                    tags.insert(&t[..i]);
                }
            }
            for t in tags {
                *counts.entry(t.into()).or_default() += 1;
            }
        }
        self.tags = counts.into_iter().collect();
        self.filter_tags();
    }

    /// Rebind explorer index across a vault reindex while preserving user
    /// filter/sort/input state and path-based cursor selection.
    pub fn rebind(&mut self, old: &Graph, next: &Arc<Graph>) {
        self.capture_cursor_target(old);
        self.graph = Arc::downgrade(next);
        self.index(next);
    }

    fn capture_cursor_target(&mut self, g: &Graph) {
        if let Some(row) = self.rows.get(self.cursor) {
            self.cursor_target = match row {
                Row::Folder(path, _) => Some(CursorTarget::Folder(path.clone())),
                Row::Note(id) => g.nodes.get(*id).map(|n| CursorTarget::Note(n.path.clone())),
            };
        }
    }

    fn rebind_cursor(&mut self, g: &Graph) {
        if let Some(target) = &self.cursor_target {
            if let Some(pos) = self.rows.iter().position(|row| match (row, target) {
                (Row::Folder(p, _), CursorTarget::Folder(t)) => p == t,
                (Row::Note(i), CursorTarget::Note(t)) => {
                    g.nodes.get(*i).is_some_and(|n| &n.path == t)
                }
                _ => false,
            }) {
                self.cursor = pos;
                return;
            }
        }
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    fn build_rows(g: &Graph, filter: &str, sort: usize, expanded: &BTreeSet<String>) -> Vec<Row> {
        let needle = filter.to_lowercase();
        let mut tree = Folder::default();
        for (i, n) in g.nodes[..g.notes].iter().enumerate() {
            if !n.title.to_lowercase().contains(&needle) {
                continue;
            }
            let mut f = &mut tree;
            for (k, _) in n.path.match_indices('/') {
                f = f.children.entry(n.path[..k].into()).or_default();
                f.count += 1;
            }
            f.notes.push(i);
        }
        let mut rows = Vec::new();
        tree.flatten(g, sort, expanded, &mut rows, !filter.is_empty());
        rows
    }

    fn apply_projection(
        &mut self,
        epoch: u64,
        key: ProjectionKey,
        rows: Vec<Row>,
        g: &Graph,
    ) -> bool {
        if epoch != self.projection_epoch || self.pending_key.as_ref() != Some(&key) {
            return false;
        }
        self.rows = rows;
        self.key = Some(key);
        self.pending_key = None;
        self.projection_job = None;
        self.rebind_cursor(g);
        true
    }

    fn filter_tags(&mut self) {
        let filter = self.tag_filter.trim_start_matches('#').to_lowercase();
        self.tag_rows.clear();
        self.tag_rows
            .extend(self.tags.iter().enumerate().filter_map(|(i, (name, _))| {
                (filter.is_empty() || name.to_lowercase().contains(&filter)).then_some(i)
            }));
        if self.frequency {
            self.tag_rows
                .sort_unstable_by_key(|&i| (std::cmp::Reverse(self.tags[i].1), i));
        }
    }
}
impl App {
    pub(super) fn note_menu(&mut self, ui: &mut Ui, i: usize) {
        if i >= self.g.notes {
            return;
        }
        if ui_menu_item(ui, Some(Icon::File), "Rename / move…", "", false, true).clicked() {
            if self.request_batch_entry() {
                self.rename = Some(refactor::Review::new(&self.g.nodes[i].path));
            }
            ui.close();
        }
        if ui_menu_item(
            ui,
            Some(Icon::Code),
            "Edit with live preview",
            "",
            false,
            true,
        )
        .clicked()
        {
            self.open_note(i, None, 0);
            self.edit_current(true);
            ui.close();
        }
        for (k, label) in [
            "Open",
            "Open in new tab",
            "Open beside",
            "Map",
            "Find connection",
            "Bookmark",
            "Copy title",
            "Copy relative path",
            "Copy wikilink",
            "Reveal in Explorer",
            "Add to board",
        ]
        .iter()
        .enumerate()
        {
            if k == 3 || k == 6 || k == 9 {
                ui_menu_separator(ui);
            }
            let icon = [
                Icon::File,
                Icon::Plus,
                Icon::Split,
                Icon::Graph,
                Icon::Link,
                Icon::Bookmark,
                Icon::Copy,
                Icon::Copy,
                Icon::Copy,
                Icon::External,
                Icon::Canvas,
            ][k];
            if ui_menu_item(ui, Some(icon), label, "", false, true).clicked() {
                let n = &self.g.nodes[i];
                match k {
                    0..=2 => self.open_note(i, None, k as u8),
                    3 | 4 => {
                        self.show_graph(false);
                        self.select(Some(i), true);
                        if k == 3 {
                            self.filters.local = true;
                            self.fit = true
                        } else {
                            self.begin_route(i)
                        }
                    }
                    5 => self.ws.bookmarks.push(Bookmark {
                        name: n.title.clone(),
                        page: Place {
                            view: View::Note,
                            path: n.path.clone(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    6 => ui.ctx().copy_text(n.title.clone()),
                    7 => ui.ctx().copy_text(n.path.clone()),
                    8 => ui
                        .ctx()
                        .copy_text(format!("[[{}]]", n.path.trim_end_matches(".md"))),
                    9 => self.open_external(i, true),
                    _ => {
                        self.ws.board.add(n.path.clone());
                        self.show_view(View::Canvas)
                    }
                }
                ui.close();
                return;
            }
        }
    }
    pub(super) fn recent_notes(&mut self, ui: &mut Ui) {
        context_heading(ui, "RECENTLY OPENED", |_| {});
        if self.ws.recent.is_empty() {
            context_hint(ui, "Notes you open will appear here.");
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            for path in &self.ws.recent {
                if let Some(i) = self.g.path_id(path).filter(|&i| i < self.g.notes) {
                    let n = &self.g.nodes[i];
                    let r = context_row(
                        ui,
                        Icon::File,
                        &n.title,
                        &n.path,
                        None,
                        self.selected == Some(i),
                    );
                    if r.on_hover_ui(|ui| self.preview(ui, i)).clicked() {
                        self.open_note(i, None, commands::open_mode(ui.ctx()));
                        break;
                    }
                }
            }
        });
    }
    pub(super) fn explorer(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(7.);
            ui.spacing_mut().item_spacing.x = 2.;
            if ui
                .add(
                    Label::new(
                        RichText::new("EXPLORER")
                            .font(medium(11.))
                            .color(tokens().muted),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_text("Open library")
                .clicked()
            {
                self.show_view(View::Library)
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                icon_menu(ui, Icon::Sort, "Sort and counts", |ui| {
                    ui.set_width(224.);
                    for (k, (icon, label)) in [
                        (Icon::File, "Name"),
                        (Icon::Clock, "Modified"),
                        (Icon::Link, "Links"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if ui_menu_item(ui, Some(icon), label, "", self.ws.sort == k, true)
                            .clicked()
                        {
                            self.ws.sort = k;
                            ui.close();
                        }
                    }
                    ui_menu_separator(ui);
                    ui_menu_toggle(ui, "Hide counts", &mut self.ws.hide_counts);
                });
                if icon_button(ui, Icon::Minus, "Collapse all").clicked() {
                    self.ws.expanded.clear()
                }
                if icon_button(ui, Icon::Plus, "Expand all").clicked() {
                    for n in &self.g.nodes[..self.g.notes] {
                        for (k, _) in n.path.match_indices('/') {
                            self.ws.expanded.insert(n.path[..k].into());
                        }
                    }
                }
            });
        });
        filter_field(ui, &mut self.nav.filter, "Filter files");
        ui.spacing_mut().item_spacing.y = 1.;
        let row_height = if self.ws.dense { 24. } else { 28. };
        let g = self.g.clone();
        let weak = Arc::downgrade(&g);
        if !self.nav.graph.ptr_eq(&weak) {
            self.nav.graph = weak;
            self.nav.graph_rev = self.nav.graph_rev.wrapping_add(1);
            self.nav.projection_epoch = self.nav.projection_epoch.wrapping_add(1);
            self.nav.key = None;
            self.nav.pending_key = None;
            self.nav.projection_job = None;
            self.nav.rows.clear();
        }
        if let Some(status) = self
            .nav
            .projection_job
            .as_ref()
            .map(|job| job.poll_status(ui.ctx()))
        {
            match status {
                search::JobPoll::Pending => {}
                search::JobPoll::Completed((epoch, key, rows)) => {
                    self.nav.apply_projection(epoch, key, rows, &g);
                }
                search::JobPoll::Canceled | search::JobPoll::Failed => {
                    self.nav.projection_job = None;
                    self.nav.pending_key = None;
                }
            }
        }
        let desired = ProjectionKey {
            graph_rev: self.nav.graph_rev,
            filter: self.nav.filter.clone(),
            sort: self.ws.sort,
            expanded: self.ws.expanded.clone(),
        };
        if self.nav.key.as_ref() != Some(&desired)
            && self.nav.pending_key.as_ref() != Some(&desired)
        {
            let epoch = self.nav.projection_epoch.wrapping_add(1);
            self.nav.projection_epoch = epoch;
            self.nav.pending_key = Some(desired.clone());
            if g.notes <= 2048 {
                let rows =
                    Explorer::build_rows(&g, &desired.filter, desired.sort, &desired.expanded);
                self.nav.apply_projection(epoch, desired, rows, &g);
            } else {
                let graph = Arc::clone(&g);
                self.nav.projection_job = Some(search::Job::new(move |_| {
                    let rows = Explorer::build_rows(
                        &graph,
                        &desired.filter,
                        desired.sort,
                        &desired.expanded,
                    );
                    (epoch, desired, rows)
                }));
            }
        }
        let mut jump = false;
        let mut go = None;
        if self.follow {
            if let Some(j) = self
                .nav
                .rows
                .iter()
                .position(|r| matches!(r,Row::Note(i) if Some(*i)==self.selected))
            {
                self.nav.cursor = j;
                self.nav.capture_cursor_target(&g);
                jump = true
            }
            self.follow = false
        }
        let tree = ui.available_rect_before_wrap();
        if ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !tree.contains(p))
        }) {
            self.nav.keyboard = false;
        }
        if self.nav.keyboard
            && !self.commands.is_open()
            && !self.platform.close_failed
            && !Popup::is_any_open(ui.ctx())
            && ui.memory(|m| m.focused().is_none())
        {
            let step = ui.input(|i| {
                i.key_pressed(Key::ArrowDown) as isize - i.key_pressed(Key::ArrowUp) as isize
            });
            if step != 0 {
                self.nav.cursor = self
                    .nav
                    .cursor
                    .saturating_add_signed(step)
                    .min(self.nav.rows.len().saturating_sub(1));
                self.nav.capture_cursor_target(&g);
                jump = true
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                go = Some(self.nav.cursor)
            }
            if let Some(Row::Folder(path, _)) = self.nav.rows.get(self.nav.cursor) {
                if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                    self.ws.expanded.insert(path.clone());
                }
                if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                    self.ws.expanded.remove(path);
                }
            }
        }
        let mut area = ScrollArea::vertical();
        if jump {
            area = area.vertical_scroll_offset(
                (self.nav.cursor as f32 * (row_height + ui.spacing().item_spacing.y)
                    - ui.available_height() * 0.4)
                    .max(0.),
            )
        }
        area.show_rows(ui, row_height, self.nav.rows.len(), |ui, range| {
            for j in range {
                let (path, color, id, count) = match &self.nav.rows[j] {
                    Row::Folder(path, count) => (
                        path.clone(),
                        crate::graph::color(path.split('/').next().unwrap()),
                        None,
                        *count,
                    ),
                    Row::Note(i) => (g.nodes[*i].path.clone(), g.nodes[*i].color(), Some(*i), 0),
                };
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::click());
                let active = id.is_some() && id == self.selected;
                row_fill(ui, &r, active || self.nav.keyboard && j == self.nav.cursor);
                let depth = path.matches('/').count().min(6);
                let base = rect.left_center() + vec2(9., 0.);
                for level in 0..depth {
                    ui.painter().vline(
                        base.x + level as f32 * 11.,
                        rect.y_range(),
                        Stroke::new(1_f32, tokens().border),
                    );
                }
                let c = base + vec2(depth as f32 * 11., 0.);
                let mut text = rect;
                let label;
                if let Some(i) = id {
                    draw_icon(
                        ui,
                        c + vec2(6., 0.),
                        Icon::File,
                        if active { color } else { tokens().muted },
                    );
                    text.min.x = c.x + 16.;
                    let n = &g.nodes[i];
                    label = if n.title.eq_ignore_ascii_case("index") {
                        format!(
                            "{} · {}",
                            n.title,
                            n.path.rsplit('/').nth(1).unwrap_or("Root")
                        )
                    } else {
                        n.title.clone()
                    };
                    if r.contains_pointer()
                        || r.context_menu_opened()
                        || Popup::is_id_open(ui.ctx(), r.id.with("actions").with("popup"))
                    {
                        text.max.x -= 24.;
                        let menu = Rect::from_center_size(
                            rect.right_center() - vec2(12., 0.),
                            Vec2::splat(22.),
                        );
                        draw_icon(ui, menu.center(), Icon::More, tokens().secondary);
                    }
                } else {
                    let shown = self.ws.expanded.contains(&path) || !self.nav.filter.is_empty();
                    draw_icon(
                        ui,
                        c,
                        if shown {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        tokens().muted,
                    );
                    draw_icon(
                        ui,
                        c + vec2(19., 0.),
                        if shown {
                            Icon::FolderOpen
                        } else {
                            Icon::Folder
                        },
                        color,
                    );
                    label = path.rsplit('/').next().unwrap().to_owned();
                    text.min.x = c.x + 29.;
                    if !self.ws.hide_counts {
                        let bounds = ui.painter().text(
                            rect.right_center() - vec2(5., 0.),
                            Align2::RIGHT_CENTER,
                            count.to_string(),
                            FontId::proportional(11.5),
                            tokens().muted,
                        );
                        text.max.x = bounds.left() - 2.;
                    }
                }
                search::draw(
                    ui,
                    text,
                    (row_height - 17.) / 2.,
                    &label,
                    if active || r.hovered() {
                        tokens().text
                    } else {
                        tokens().secondary
                    },
                    13.,
                    1,
                );
                let actions = id.map(|_| {
                    ui.interact(
                        Rect::from_center_size(
                            rect.right_center() - vec2(12., 0.),
                            Vec2::splat(22.),
                        ),
                        r.id.with("actions"),
                        Sense::click(),
                    )
                });
                let more = actions.as_ref().is_some_and(Response::clicked);
                if r.clicked() && !more {
                    self.nav.cursor = j;
                    self.nav.capture_cursor_target(&g);
                    self.nav.keyboard = true;
                    go = Some(j)
                }
                if let Some(i) = id {
                    if let Some(actions) = actions {
                        ui_popup_menu(
                            &actions,
                            Some(252.),
                            PopupCloseBehavior::CloseOnClick,
                            |ui| self.note_menu(ui, i),
                        );
                    }
                    studio_context_menu(&r, 252., |ui| self.note_menu(ui, i));
                    r.on_hover_ui(|ui| self.preview(ui, i));
                } else {
                    studio_context_menu(&r, 252., |ui| {
                        if ui_menu_item(ui, Some(Icon::Plus), "New note here…", "", false, true)
                            .clicked()
                        {
                            self.new_note(&format!("{path}/"));
                            ui.close();
                        }
                        if ui_menu_item(
                            ui,
                            Some(Icon::Bookmark),
                            "Bookmark folder",
                            "",
                            false,
                            true,
                        )
                        .clicked()
                        {
                            self.ws.bookmarks.push(Bookmark {
                                name: path.clone(),
                                folder: path.clone(),
                                ..Default::default()
                            });
                            ui.close()
                        }
                    });
                    r.on_hover_text(&path);
                }
            }
        });
        if let Some(row) = go.and_then(|j| self.nav.rows.get(j)) {
            match row {
                Row::Folder(p, _) => {
                    if !self.ws.expanded.remove(p) {
                        self.ws.expanded.insert(p.clone());
                    }
                }
                Row::Note(i) => self.open_note(*i, None, commands::open_mode(ui.ctx())),
            }
        }
    }
    pub(super) fn bookmark(&mut self) {
        self.capture();
        let mut page = self.ws.current().page.clone();
        if page.view == View::Graph
            && !page.path.is_empty()
            && self.selected.is_some_and(|i| i < self.g.notes)
        {
            page.view = View::Note;
        }
        let database =
            matches!(page.view, View::Database | View::Library).then(|| self.ws.db.clone());
        let graph =
            (page.view == View::Graph).then(|| (self.ws.graph.clone(), self.filters.clone()));
        self.ws.bookmarks.push(Bookmark {
            name: page.title(),
            page,
            database,
            graph,
            ..Default::default()
        });
        self.ws.section = 2;
        self.sidebar = true;
    }
    pub(super) fn bookmarks(&mut self, ui: &mut Ui) {
        context_heading(ui, "BOOKMARKS", |ui| {
            if !self.query.is_empty() || self.ws.view() == View::Graph {
                icon_menu(ui, Icon::More, "More bookmark options", |ui| {
                    ui.set_min_width(182.);
                    if !self.query.is_empty()
                        && ui_menu_item(
                            ui,
                            Some(Icon::Search),
                            "Save current search",
                            "",
                            false,
                            true,
                        )
                        .clicked()
                    {
                        self.ws.bookmarks.push(Bookmark {
                            name: self.query.clone(),
                            query: self.query.clone(),
                            ..Default::default()
                        });
                        ui.close();
                    }
                    if self.ws.view() == View::Graph
                        && ui_menu_item(
                            ui,
                            Some(Icon::Graph),
                            "Save network settings",
                            "",
                            false,
                            true,
                        )
                        .clicked()
                    {
                        self.capture();
                        self.ws.bookmarks.push(Bookmark {
                            name: "Network".into(),
                            page: self.ws.current().page.clone(),
                            graph: Some((self.ws.graph.clone(), self.filters.clone())),
                            ..Default::default()
                        });
                        ui.close();
                    }
                });
            }
            if !self.ws.bookmarks.is_empty()
                && icon_button(ui, Icon::Plus, &self.ws.keys.hint(Action::Bookmark)).clicked()
            {
                self.bookmark();
            }
        });
        if self.ws.bookmarks.is_empty() {
            context_hint(ui, "Save a note, folder or view here for quick access.");
            let key = self.ws.keys.binding(Action::Bookmark);
            if nav_row(ui, Icon::Bookmark, "Save location", key, false, 30.).clicked() {
                self.bookmark();
            }
            return;
        }
        filter_field(ui, &mut self.nav.group, "Filter groups");
        let filter = self.nav.group.to_lowercase();
        let mut action = None;
        let len = self.ws.bookmarks.len();
        let mut any = false;
        ScrollArea::vertical().show(ui, |ui| {
            for (j, b) in self.ws.bookmarks.iter_mut().enumerate() {
                let edit_id = ui.make_persistent_id(("edit-bookmark", j));
                if !filter.is_empty()
                    && !b.group.to_lowercase().contains(&filter)
                    && !Popup::is_id_open(ui.ctx(), edit_id.with("popup"))
                {
                    continue;
                }
                any = true;
                ui.push_id(j, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.;
                        let icon = if !b.query.is_empty() {
                            Icon::Search
                        } else if !b.folder.is_empty() {
                            Icon::Folder
                        } else if b.graph.is_some() {
                            Icon::Graph
                        } else {
                            Icon::Bookmark
                        };
                        let width = (ui.available_width() - CONTROL - 2.).max(1.);
                        let r = ui
                            .allocate_ui_with_layout(
                                vec2(width, if b.group.is_empty() { 28. } else { 42. }),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(width);
                                    context_row(
                                        ui,
                                        icon,
                                        if b.name.is_empty() {
                                            "Untitled"
                                        } else {
                                            &b.name
                                        },
                                        &b.group,
                                        None,
                                        false,
                                    )
                                },
                            )
                            .inner;
                        if r.clicked() {
                            action = Some((j, 0));
                        }
                        r.on_hover_ui(|ui| {
                            ui.label(&b.name);
                            if !b.group.is_empty() {
                                ui.weak(&b.group);
                            }
                            if let Some(i) =
                                self.g.path_id(&b.page.path).filter(|&i| i < self.g.notes)
                            {
                                let n = &self.g.nodes[i];
                                ui.weak(&n.path);
                                ui.label(n.info.preview.chars().take(300).collect::<String>());
                            }
                        });
                        let mut edit = icon_button(ui, Icon::More, "Edit bookmark");
                        edit.id = edit_id;
                        ui_popup_menu(
                            &edit,
                            Some(236.),
                            PopupCloseBehavior::CloseOnClickOutside,
                            |ui| {
                                for (label, value, hint) in [
                                    ("Name", &mut b.name, "Untitled"),
                                    ("Group", &mut b.group, "No group"),
                                ] {
                                    let caption = ui.label(
                                        RichText::new(label).size(META).color(tokens().secondary),
                                    );
                                    edit_field(ui, value, hint).labelled_by(caption.id);
                                }
                                ui_menu_separator(ui);
                                for (k, icon, label, enabled) in [
                                    (1, Icon::ChevronUp, "Move earlier", j > 0),
                                    (2, Icon::ChevronDown, "Move later", j + 1 < len),
                                    (3, Icon::Close, "Remove bookmark", true),
                                ] {
                                    if ui_menu_item(ui, Some(icon), label, "", false, enabled)
                                        .clicked()
                                    {
                                        action = Some((j, k));
                                        ui.close();
                                    }
                                }
                            },
                        );
                    });
                });
            }
            if !any {
                context_hint(ui, "No matching groups.");
            }
        });
        if let Some((j, k)) = action {
            let list = &mut self.ws.bookmarks;
            match k {
                1 if j > 0 => list.swap(j, j - 1),
                2 if j + 1 < list.len() => list.swap(j, j + 1),
                3 => {
                    list.remove(j);
                }
                0 => {
                    let b = list[j].clone();
                    if !b.query.is_empty() {
                        self.query = b.query;
                        self.ws.section = 1;
                        self.search()
                    } else if !b.folder.is_empty() {
                        self.ws.section = 0;
                        self.reveal(&format!("{}/_", b.folder));
                    } else {
                        if let Some(db) = b.database {
                            self.ws.db = db
                        }
                        if let Some((opts, f)) = b.graph {
                            self.ws.graph = opts;
                            self.filters = f;
                        }
                        let mark = b.page.mark;
                        self.visit(b.page, 0);
                        if mark.is_some() {
                            self.reader.scroll = true;
                            self.reader.restore = false
                        }
                    }
                }
                _ => {}
            }
        }
    }
    pub(super) fn tags(&mut self, ui: &mut Ui) {
        let mut refresh = false;
        context_heading(ui, "TAGS", |ui| {
            if self.nav.tags.is_empty() && self.ws.db.tags.is_empty() {
                return;
            }
            icon_menu(ui, Icon::Sort, "Sort tags", |ui| {
                ui.set_width(156.);
                for (freq, label) in [(false, "Name"), (true, "Most used")] {
                    if ui_menu_item(
                        ui,
                        Some(if freq { Icon::Activity } else { Icon::Tag }),
                        label,
                        "",
                        self.nav.frequency == freq,
                        true,
                    )
                    .clicked()
                    {
                        self.nav.frequency = freq;
                        refresh = true;
                        ui.close();
                    }
                }
            });
            if !self.ws.db.tags.is_empty() {
                if icon_button(ui, Icon::Close, "Clear selected tags").clicked() {
                    self.ws.db.tags.clear();
                } else {
                    ui.label(
                        RichText::new(format!("{} selected", self.ws.db.tags.len()))
                            .size(META)
                            .color(tokens().secondary),
                    );
                }
            }
        });
        if self.nav.tags.is_empty() {
            context_hint(ui, "Tags in your notes will appear here.");
            return;
        }
        if filter_field(ui, &mut self.nav.tag_filter, "Find tags").changed() || refresh {
            self.nav.filter_tags();
        }
        if self.nav.tag_rows.is_empty() {
            context_hint(ui, "No matching tags.");
            return;
        }
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = 1.;
        ScrollArea::vertical().show_rows(ui, 28., self.nav.tag_rows.len(), |ui, range| {
            for j in range {
                let (tag, count) = &self.nav.tags[self.nav.tag_rows[j]];
                let active = self.ws.db.tags.contains(tag);
                let icon = if active { Icon::Check } else { Icon::Tag };
                if context_row(ui, icon, tag, "", Some(*count), active)
                    .on_hover_ui(|ui| {
                        ui.label(format!("#{tag}"));
                        ui.weak(format!(
                            "{count} matching note{}",
                            if *count == 1 { "" } else { "s" }
                        ));
                    })
                    .clicked()
                {
                    if !self.ws.db.tags.remove(tag) {
                        self.ws.db.tags.insert(tag.clone());
                    }
                    changed = true;
                }
            }
        });
        if changed {
            self.ws.db.filter.clear();
            self.ws.db.category = 0;
            self.show_view(View::Library)
        }
    }
}
impl App {
    pub(super) fn mini_graph(&mut self, ui: &mut Ui, i: usize) {
        let g = self.g.clone();
        let mut ids: Vec<_> = g.nodes[i].neighbors().filter(|&j| j < g.notes).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.truncate(36);
        let size = ui.available_width().min(300.);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        let center = rect.center();
        for (k, &j) in ids.iter().enumerate() {
            let p = center
                + Vec2::angled(k as f32 * std::f32::consts::TAU / ids.len() as f32) * (size * 0.42);
            ui.painter()
                .line_segment([center, p], Stroke::new(1_f32, tokens().muted));
            ui.painter().circle_filled(p, 5., g.nodes[j].color());
            if ui
                .interact(
                    Rect::from_center_size(p, Vec2::splat(12.)),
                    ui.id().with(j),
                    Sense::click(),
                )
                .on_hover_ui(|ui| self.preview(ui, j))
                .clicked()
            {
                self.open_note(j, None, 0)
            }
        }
        ui.painter().circle_filled(center, 8., g.nodes[i].color());
    }
    pub(super) fn conflict(&mut self, ui: &mut Ui, i: usize) {
        let g = self.g.clone();
        let n = &g.nodes[i];
        if let Some(k) = g
            .nodes
            .iter()
            .position(|m| m.path.eq_ignore_ascii_case("_meta/Conflicts.md"))
        {
            if ui.link("Conflict register").clicked() {
                self.open_note(k, None, 0)
            }
        }
        let mut active = false;
        for line in n.info.source.lines() {
            if line.starts_with("> [!warning] Orin conflict") {
                active = true
            }
            if !line.starts_with('>') {
                active = false
            }
            if active {
                ui.colored_label(tokens().warning, line);
            }
        }
        for &j in &n.outgoing {
            if j < g.notes
                && g.occurrences[&(i, j)].iter().any(|&p| {
                    n.info.source[..p]
                        .rsplit_once("> [!warning] Orin conflict")
                        .is_some_and(|(_, s)| s.lines().skip(1).all(|l| l.starts_with('>')))
                })
                && ui
                    .link(format!("Compare  ·  {}", g.nodes[j].title))
                    .clicked()
            {
                self.open_note(j, None, 2)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_rows_match_nested_tags_and_sort_ties_by_name() {
        let mut nav = Explorer {
            tags: vec![
                ("alpha".into(), 4),
                ("alpha/dawn".into(), 2),
                ("beta".into(), 9),
                ("delta".into(), 4),
            ],
            ..Default::default()
        };
        nav.filter_tags();
        assert_eq!(nav.tag_rows, [0, 1, 2, 3]);
        nav.frequency = true;
        nav.filter_tags();
        assert_eq!(nav.tag_rows, [2, 0, 3, 1]);
        nav.tag_filter = "#ALPHA".into();
        nav.filter_tags();
        assert_eq!(nav.tag_rows, [0, 1]);
        nav.tag_filter = "missing".into();
        nav.filter_tags();
        assert!(nav.tag_rows.is_empty());
    }

    #[test]
    fn rebind_preserves_user_inputs_rebinds_cursor_by_path_and_rejects_stale_projections() {
        use crate::parse::{scan, File};
        let make = |notes: &[(&str, &str)]| {
            Arc::new(Graph::build(
                &notes
                    .iter()
                    .map(|&(p, s)| {
                        (
                            p.to_string(),
                            File {
                                stamp: (std::time::UNIX_EPOCH, 0),
                                data: Some(scan(s)),
                            },
                        )
                    })
                    .collect(),
            ))
        };
        let g1 = make(&[("B.md", "#tag1"), ("C.md", "#tag2")]);
        let mut nav = Explorer {
            filter: "b".into(),
            tag_filter: "tag".into(),
            frequency: true,
            outline: "heading".into(),
            group: "work".into(),
            keyboard: true,
            ..Default::default()
        };
        nav.index(&g1);
        nav.graph = Arc::downgrade(&g1);
        let key1 = ProjectionKey {
            graph_rev: nav.graph_rev,
            filter: String::new(),
            sort: 0,
            expanded: BTreeSet::new(),
        };
        let epoch1 = nav.projection_epoch;
        nav.pending_key = Some(key1.clone());
        let rows1 = Explorer::build_rows(&g1, "", 0, &BTreeSet::new());
        assert!(nav.apply_projection(epoch1, key1.clone(), rows1, &g1));
        // Point cursor at "C.md" (row index 1 in g1).
        nav.cursor = 1;
        nav.capture_cursor_target(&g1);

        // Reindex inserts "A.md" ahead of "B.md" and "C.md", shifting "C.md" to index 2.
        let g2 = make(&[("A.md", "#tag3"), ("B.md", "#tag1"), ("C.md", "#tag2")]);
        nav.rebind(&g1, &g2);
        // All user input state survives reindex intact.
        assert_eq!(nav.filter, "b");
        assert_eq!(nav.tag_filter, "tag");
        assert!(nav.frequency);
        assert_eq!(nav.outline, "heading");
        assert_eq!(nav.group, "work");
        assert!(nav.keyboard);
        assert_eq!(nav.aliases.len(), 3);

        // Outdated async projection reply from epoch1/key1 is rejected.
        let stale_rows = Explorer::build_rows(&g1, "", 0, &BTreeSet::new());
        assert!(!nav.apply_projection(epoch1, key1, stale_rows, &g2));

        // Current projection reply applies and rebinds cursor to "C.md" at its new index 2.
        let key2 = ProjectionKey {
            graph_rev: nav.graph_rev,
            filter: String::new(),
            sort: 0,
            expanded: BTreeSet::new(),
        };
        let epoch2 = nav.projection_epoch;
        nav.pending_key = Some(key2.clone());
        let rows2 = Explorer::build_rows(&g2, "", 0, &BTreeSet::new());
        assert!(nav.apply_projection(epoch2, key2, rows2, &g2));
        assert_eq!(nav.cursor, 2);
        assert_eq!(nav.rows[nav.cursor], Row::Note(g2.path_id("C.md").unwrap()));
    }
}
