use super::*;
mod export;
mod records;
mod views;
use crate::graph::Node;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
const COLUMNS: [&str; 12] = [
    "Title",
    "Path",
    "Domain",
    "Tags",
    "Words",
    "Incoming",
    "Outgoing",
    "Degree",
    "Conflict",
    "Created",
    "Modified",
    "Properties",
];
const CATEGORIES: [&str; 15] = [
    "All notes",
    "Recently visited",
    "Bookmarked",
    "Conflicts",
    "Orphans",
    "Duplicate titles",
    "Cut links",
    "Unresolved references",
    "Attachments",
    "Cross-domain",
    "Most referenced",
    "Least connected",
    "Potential connections",
    "Links",
    "Resolved note references",
];
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Config {
    pub tags: BTreeSet<String>,
    pub category: usize,
    pub filter: String,
    domain: String,
    sort: String,
    reverse: bool,
    group: usize,
    mode: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    saved_in_collections: Option<bool>,
    projection: views::Projection,
    columns: Vec<(String, f32)>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            tags: Default::default(),
            category: 0,
            filter: String::new(),
            domain: String::new(),
            sort: "Title".into(),
            reverse: false,
            group: 0,
            mode: 0,
            saved_in_collections: None,
            projection: Default::default(),
            columns: ["Title", "Domain", "Tags", "Words", "Degree"]
                .into_iter()
                .map(|s| {
                    (
                        s.into(),
                        match s {
                            "Title" => 260.,
                            "Domain" => 184.,
                            "Words" | "Degree" => 88.,
                            _ => 140.,
                        },
                    )
                })
                .collect(),
        }
    }
}
#[derive(Default)]
pub(super) struct Library {
    pub(super) pending_view: Option<View>,
    buckets: std::collections::BTreeMap<String, Vec<usize>>,
    month: String,
    key: Option<Config>,
    membership: u64,
    potential_loaded: bool,
    groups: Vec<(usize, usize)>,
    rows: Vec<usize>,
    name: String,
    property: String,
    potential: Vec<usize>,
    titles: HashMap<String, usize>,
    properties: Vec<Vec<(String, String)>>,
    /// Each Kanban card's top-level lane property, as the writer sees it.
    lane_fields: HashMap<usize, frontmatter::LaneField>,
    /// Lanes that are an exact decoded scalar, so they are safe destinations.
    lane_targets: std::collections::BTreeSet<String>,
}
pub(super) fn date(seconds: u64) -> String {
    if seconds == 0 {
        return "Unknown".into();
    }
    // Gregorian civil date from Unix days, using March as the first month.
    let z = seconds / 86400 + 719468;
    let era = z / 146097;
    let d = z % 146097;
    let y = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let day = d - (365 * y + y / 4 - y / 100);
    let month = (5 * day + 2) / 153;
    let dom = day - (153 * month + 2) / 5 + 1;
    let m = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + y + u64::from(m <= 2);
    format!("{year:04}-{m:02}-{dom:02}")
}
fn value(n: &crate::graph::Node, props: &[(String, String)], key: &str) -> String {
    match key {
        "Title" => n.title.clone(),
        "Path" => n.path.clone(),
        "Domain" => n.domain.clone(),
        "Tags" => n.info.tags.join(", "),
        "Words" => n.info.words.to_string(),
        "Incoming" => n.incoming.len().to_string(),
        "Outgoing" => n.outgoing.len().to_string(),
        "Degree" => n.degree().to_string(),
        "Conflict" => n.info.conflict.is_some().to_string(),
        "Created" => date(n.info.created),
        "Modified" => date(n.info.modified),
        "Properties" => props
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("  "),
        _ => props
            .iter()
            .find(|(k, _)| k == key)
            .map(|p| p.1.clone())
            .unwrap_or_default(),
    }
}
impl App {
    fn index_library(&mut self) {
        if self.library.properties.len() == self.g.notes {
            return;
        }
        for n in &self.g.nodes[..self.g.notes] {
            *self
                .library
                .titles
                .entry(n.title.to_lowercase())
                .or_default() += 1;
            self.library
                .properties
                .push(search::properties(&n.info.source));
        }
    }
    fn member(&self, i: usize, k: usize) -> bool {
        let n = &self.g.nodes[i];
        match k {
            1 => self.ws.recent.contains(&n.path),
            2 => self.ws.bookmarks.iter().any(|b| b.page.path == n.path),
            3 => n.info.conflict.is_some(),
            4 => n.degree() == 0,
            5 => self
                .library
                .titles
                .get(&n.title.to_lowercase())
                .is_some_and(|&v| v > 1),
            6 => n.info.cuts > 0,
            7 | 8 => n.outgoing.iter().any(|&j| {
                self.g.nodes[j].kind
                    == if k == 7 {
                        Kind::Ghost
                    } else {
                        Kind::Attachment
                    }
            }),
            9 => n
                .outgoing
                .iter()
                .any(|&j| j < self.g.notes && self.g.nodes[j].domain != n.domain),
            12 => self.library.potential.binary_search(&i).is_ok(),
            13 => !n.outgoing.is_empty(),
            14 => n.outgoing.iter().any(|&j| j < self.g.notes),
            _ => true,
        }
    }
    fn rebuild_rows(&mut self) {
        let c = &self.ws.db;
        let q = c.filter.to_lowercase();
        let mut ids: Vec<_> = (0..self.g.notes)
            .filter(|&i| {
                let n = &self.g.nodes[i];
                (c.domain.is_empty() || c.domain == n.domain)
                    && (n.search.contains(&q) || n.info.folded.contains(&q))
                    && c.tags.iter().all(|t| {
                        n.info.tags.iter().any(|a| {
                            a == t || a.strip_prefix(t).is_some_and(|s| s.starts_with('/'))
                        })
                    })
                    && self.member(i, c.category)
                    && c.projection.rules.matches(n, &self.library.properties[i])
            })
            .collect();
        // Stable passes keep the second key's direction independent of the first.
        for (key, descending) in [
            (
                c.projection.secondary.trim(),
                c.projection.secondary_reverse,
            ),
            (c.sort.as_str(), c.reverse),
        ] {
            if key.is_empty() {
                continue;
            }
            let mut keyed: Vec<_> = ids
                .iter()
                .map(|&i| {
                    let node = &self.g.nodes[i];
                    let text = value(node, &self.library.properties[i], key);
                    let numeric = match key {
                        "Modified" => Some(node.info.modified as f64),
                        "Created" => Some(node.info.created as f64),
                        _ => text.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
                    };
                    (i, numeric, text.to_lowercase())
                })
                .collect();
            keyed.sort_by(|a, b| {
                let order = match (a.1, b.1) {
                    (Some(x), Some(y)) => x.total_cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Greater,
                    (None, Some(_)) => std::cmp::Ordering::Less,
                    (None, None) => a.2.cmp(&b.2),
                };
                if descending {
                    order.reverse()
                } else {
                    order
                }
            });
            for (id, (sorted, _, _)) in ids.iter_mut().zip(keyed) {
                *id = sorted
            }
        }
        if c.group != 0 {
            ids.sort_by_cached_key(|&i| group(&self.g.nodes[i], c.group).to_owned())
        }
        self.library.groups.clear();
        if c.group != 0 {
            let mut start = 0;
            while start < ids.len() {
                let key = group(&self.g.nodes[ids[start]], c.group);
                let count = ids[start..]
                    .iter()
                    .take_while(|&&i| group(&self.g.nodes[i], c.group) == key)
                    .count();
                self.library
                    .groups
                    .push((start + self.library.groups.len(), count));
                start += count;
            }
        }
        self.library.rows = ids;
        self.library.project(&self.g, c);
        self.library.key = Some(c.clone())
    }
    fn ensure_potential(&mut self, ui: &mut Ui) -> bool {
        if !self.library.potential_loaded {
            let Some(mut ids) = self.potential_links(ui) else {
                return false;
            };
            ids.sort_unstable();
            self.library.potential = ids;
            self.library.potential_loaded = true;
            self.library.key = None;
        }
        true
    }
    fn refresh_records(&mut self) {
        use std::hash::{Hash, Hasher};
        let c = &self.ws.db;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        // A bookmark or visit in a different pane can change this collection.
        match c.category {
            1 => self.ws.recent.hash(&mut hasher),
            2 => self
                .ws
                .bookmarks
                .iter()
                .for_each(|b| b.page.path.hash(&mut hasher)),
            _ => {}
        }
        let membership = hasher.finish();
        if membership != self.library.membership
            || self
                .library
                .key
                .as_ref()
                .is_none_or(|old| !old.same_query(c))
        {
            self.library.membership = membership;
            self.rebuild_rows();
        }
    }
    pub(super) fn collection(&mut self, ui: &mut Ui, db: bool) {
        if self.g.notes == 0 {
            self.empty_vault(ui);
            return;
        }
        self.index_library();

        self.ws.db.sanitize();
        let narrow = ui.available_width() < 560.;
        let margin = if narrow {
            Margin::same(12)
        } else {
            Margin::symmetric(24, 14)
        };
        egui_frame(tokens().bg, 0)
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.multiply_opacity(
                    0.88 + 0.12 * page_entrance(ui, ui.id().with(("collection", db))),
                );
                self.collection_toolbar(ui, db);
                if self.ws.db.category == 12 && !self.ensure_potential(ui) {
                    ui.weak("Finding potential connections…");
                    return;
                }
                self.refresh_records();
                let mode = if db { 2 } else { self.ws.db.mode };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = SPACE_SM;
                    let c = &mut self.ws.db;
                    let count = self.library.rows.len();
                    ui.label(
                        RichText::new(format!(
                            "{count} {}",
                            if count == 1 { "note" } else { "notes" }
                        ))
                        .size(12.5)
                        .color(tokens().muted),
                    );
                    if c.category != 0
                        && ui_dismissible_chip(ui, CATEGORIES[c.category], tokens().lavender)
                            .clicked()
                    {
                        c.category = 0;
                    }
                    if !c.domain.is_empty()
                        && ui_dismissible_chip(ui, &c.domain, crate::graph::color(&c.domain))
                            .clicked()
                    {
                        c.domain.clear();
                    }
                    if c.group != 0 {
                        let label = match (c.group, mode) {
                            (1, 0 | 2) => "By domain",
                            (_, 0 | 2) => "By folder",
                            (1, _) => "Domain order",
                            _ => "Folder order",
                        };
                        if ui_dismissible_chip(ui, label, tokens().secondary).clicked() {
                            c.group = 0;
                        }
                    }
                    if c.projection.rules.active()
                        && ui_dismissible_chip(ui, "Property rules", tokens().lavender).clicked()
                    {
                        c.projection.rules = Default::default();
                    }
                    c.tags.retain(|tag| {
                        !ui_dismissible_chip(ui, &format!("#{tag}"), tokens().lavender).clicked()
                    });
                });
                if self
                    .library
                    .key
                    .as_ref()
                    .is_some_and(|old| !old.same_query(&self.ws.db))
                {
                    self.refresh_records();
                }
                ui.add_space(SPACE_SM);
                if self.library.rows.is_empty() {
                    ui_empty_state(
                        ui,
                        Icon::Search,
                        "No matching notes",
                        "Adjust your search or clear active filters to see all notes.",
                        |ui| {
                            if ui_button(ui, "Clear filters", ButtonVariant::Secondary).clicked() {
                                self.reset_filters();
                            }
                        },
                    );
                } else if mode >= 3 {
                    self.projected(ui, mode);
                } else if mode == 1 {
                    self.records(ui, mode);
                } else {
                    squircle_panel(
                        ui,
                        tokens().panel,
                        Stroke::new(1_f32, tokens().border),
                        radius_lg(),
                        Margin::same(1),
                        |ui| {
                            if mode == 2 {
                                self.table(ui);
                            } else {
                                self.records(ui, mode);
                            }
                        },
                    );
                }
            });
    }
    pub(super) fn empty_vault(&mut self, ui: &mut Ui) {
        self.first_note(ui);
    }
    pub(super) fn reset_filters(&mut self) {
        let c = &mut self.ws.db;
        c.tags.clear();
        c.domain.clear();
        c.category = 0;
        c.filter.clear();
        c.projection.rules = Default::default();
    }
    pub(super) fn restore_saved_view(&mut self, mut saved: Config, fallback_db: bool) {
        let target = saved.saved_surface(fallback_db);
        saved.saved_in_collections = None;
        saved.sanitize();
        self.ws.db = saved;
        self.mark_session_dirty();
        if self.drawing_other {
            self.library.pending_view = Some(target);
        } else if self.ws.view() != target {
            self.show_view(target);
        }
    }

    fn collection_actions(&mut self, ui: &mut Ui, db: bool) {
        let mut picked = None;
        let mut changed = false;
        self.export_menu(ui);
        let saved = ui_menu_button_open_close(
            ui,
            Some(Icon::Bookmark),
            "Saved views",
            ButtonVariant::Secondary,
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui_text_input(ui, &mut self.library.name, "View name", None);
                let name = self.library.name.trim();
                let exists = self.ws.views.contains_key(name);
                ui.add_space(SPACE_XS);
                if ui_menu_item(
                    ui,
                    Some(Icon::Bookmark),
                    if exists {
                        "Replace saved view"
                    } else {
                        "Save current view"
                    },
                    "",
                    false,
                    !name.is_empty(),
                )
                .clicked()
                {
                    self.ws
                        .views
                        .insert(name.to_owned(), self.ws.db.saved_for(db));
                    changed = true;
                    self.library.name.clear();
                    ui.close();
                }
                if !self.ws.views.is_empty() {
                    ui_menu_separator(ui);
                    ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        let mut remove = None;
                        for (name, config) in &self.ws.views {
                            ui.horizontal(|ui| {
                                let width =
                                    (ui.available_width() - CONTROL - ui.spacing().item_spacing.x)
                                        .max(1.);
                                ui.allocate_ui_with_layout(
                                    vec2(width, CONTROL_MD),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        if ui_menu_item(
                                            ui,
                                            None,
                                            name,
                                            "",
                                            config.is_active_saved(&self.ws.db, db),
                                            true,
                                        )
                                        .clicked()
                                        {
                                            picked = Some(config.clone());
                                            ui.close();
                                        }
                                    },
                                );
                                if icon_button(ui, Icon::Close, "Delete saved view").clicked() {
                                    remove = Some(name.clone());
                                }
                            });
                        }
                        if let Some(name) = remove {
                            self.ws.views.remove(&name);
                            changed = true;
                        }
                    });
                }
            },
        );
        saved.on_hover_text("Saved views reopen in Library or Collections where you saved them.");
        if changed {
            self.mark_session_dirty();
        }
        if let Some(config) = picked {
            self.restore_saved_view(config, db);
        }
    }
    fn collection_toolbar(&mut self, ui: &mut Ui, db: bool) {
        let split = ui.available_width() < if db { 520. } else { 430. };
        let inline_select =
            split && !db && ui.available_width() >= 358. && self.platform.exporting.is_none();
        ui_page_header(
            ui,
            if db { Icon::Database } else { Icon::Library },
            if db { "Collections" } else { "Library" },
            db.then_some("Table · Filters shared with Library"),
            |ui| {
                if !split {
                    self.collection_actions(ui, db);
                }
            },
        );
        if split && !inline_select {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.collection_actions(ui, db)
                });
            });
        }
        if !db {
            let choices = [
                (0, "List"),
                (1, "Gallery"),
                (2, "Table"),
                (3, "Compact"),
                (4, "Kanban"),
                (5, "Calendar"),
                (6, "Timeline"),
            ];
            let segment = choices
                .iter()
                .map(|(_, label)| {
                    ui.painter()
                        .layout_no_wrap((*label).into(), medium(13.5), tokens().text)
                        .size()
                        .x
                        .ceil()
                        + 20.
                })
                .sum::<f32>();
            let mode = &mut self.ws.db.mode;
            if ui.available_width() >= (segment + 6.).max(460.) {
                ui_segmented(ui, "library-mode", mode, &choices);
            } else if inline_select {
                ui.horizontal(|ui| {
                    let mode = &mut self.ws.db.mode;
                    ui_select(ui, "library-mode", choices[*mode].1, 108., mode, &choices);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.collection_actions(ui, db)
                    });
                });
            } else {
                ui_select(
                    ui,
                    "library-mode",
                    choices[*mode].1,
                    ui.available_width().min(200.),
                    mode,
                    &choices,
                );
            }
        }
        let width = ui.available_width();
        if width >= 660. {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                ui.allocate_ui_with_layout(
                    vec2((width - 420.).clamp(180., 340.), CONTROL_MD),
                    Layout::top_down(Align::Min),
                    |ui| {
                        filter_field(ui, &mut self.ws.db.filter, "Find notes…");
                    },
                );
                self.collection_controls(ui, db, true);
            });
        } else {
            filter_field(ui, &mut self.ws.db.filter, "Find notes…");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                self.collection_controls(ui, db, false);
            });
        }
        ui.add_space(SPACE_SM);
    }

    fn collection_controls(&mut self, ui: &mut Ui, db: bool, desktop: bool) {
        let c = &self.ws.db;
        let active = c.category != 0
            || !c.tags.is_empty()
            || !c.domain.is_empty()
            || !c.filter.is_empty()
            || c.projection.rules.active();
        let table = db || c.mode == 2;
        if desktop {
            // Match the ghost button padding and menu chevron in studio_button.
            let button_width = |label: &str| {
                ui.painter()
                    .layout_no_wrap(label.into(), medium(13.), tokens().text)
                    .size()
                    .x
                    .ceil()
                    + 2. * SPACE_MD
            };
            let menu = button_width("Fields & rules") + ICON_SIZE + SPACE_SM + 20.;
            let icons = if table { 5. } else { 4. };
            let clear = if active {
                button_width("Clear") + SPACE_XS
            } else {
                0.
            };
            let actions = menu + icons * (CONTROL_MD + SPACE_XS) + clear;
            let gap = ui.available_width() - actions - 2. * SPACE_XS;
            if gap > 0. {
                ui.add_space(gap);
            }
        }
        let c = &mut self.ws.db;
        ui_menu_button_open_close(
            ui,
            Some(Icon::Filter),
            "Fields & rules",
            ButtonVariant::Ghost,
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| c.projection.edit(ui),
        );
        let filter = toolbar_icon(ui, Icon::Folder, "Filter by collection or domain", active);
        ui_popup_menu(
            &filter,
            Some(248.),
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                let height = (ui.ctx().content_rect().height() * 0.26).clamp(64., 190.);
                ui_menu_section(ui, "Collection");
                ScrollArea::vertical()
                    .id_salt("categories")
                    .max_height(height)
                    .show(ui, |ui| {
                        for (i, label) in CATEGORIES.iter().enumerate() {
                            if ui_menu_item(ui, None, label, "", c.category == i, true).clicked()
                                && c.category != i
                            {
                                c.category = i;
                                c.rank_collection();
                            }
                        }
                    });
                ui_menu_separator(ui);
                ui_menu_section(ui, "Domain");
                ScrollArea::vertical()
                    .id_salt("domains")
                    .max_height(height)
                    .show(ui, |ui| {
                        if ui_menu_item(ui, None, "All domains", "", c.domain.is_empty(), true)
                            .clicked()
                        {
                            c.domain.clear();
                        }
                        for d in &self.g.domains {
                            if ui_menu_item(ui, None, d, "", d == &c.domain, true).clicked() {
                                c.domain.clone_from(d);
                            }
                        }
                    });
            },
        );
        let sort = toolbar_icon(
            ui,
            Icon::Sort,
            &format!("Sort by {}", c.sort),
            c.sort != "Title" || c.reverse || !c.projection.secondary.trim().is_empty(),
        );
        ui_popup_menu(
            &sort,
            Some(248.),
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui_menu_toggle(ui, "Descending", &mut c.reverse);
                ui_menu_separator(ui);
                ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for s in COLUMNS {
                        if ui_menu_item(ui, None, s, "", c.sort == s, true).clicked() {
                            c.sort = s.into();
                            ui.close();
                        }
                    }
                });
            },
        );
        let group = toolbar_icon(ui, Icon::Layers, "Group notes", c.group != 0);
        ui_popup_menu(&group, None, PopupCloseBehavior::CloseOnClick, |ui| {
            for (i, label) in ["No grouping", "Domain", "Folder"].iter().enumerate() {
                if ui_menu_item(ui, None, label, "", c.group == i, true).clicked() {
                    c.group = i;
                    ui.close();
                }
            }
        });
        if table {
            let columns = toolbar_icon(ui, Icon::Database, "Choose columns", false);
            ui_popup_menu(
                &columns,
                Some(248.),
                PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    let property = &mut self.library.property;
                    ui_text_input(ui, property, "Property key", None);
                    let key = property.trim();
                    if ui_button_enabled(
                        ui,
                        !key.is_empty() && !c.columns.iter().any(|(s, _)| s == key),
                        "Add metadata column",
                        ButtonVariant::Secondary,
                    )
                    .clicked()
                    {
                        c.columns.push((key.to_owned(), 150.));
                        property.clear();
                    }
                    ui_menu_separator(ui);
                    ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                        let custom = c
                            .columns
                            .iter()
                            .filter(|(s, _)| !COLUMNS.contains(&s.as_str()))
                            .map(|(s, _)| s.clone())
                            .collect::<Vec<_>>();
                        for s in COLUMNS.into_iter().chain(custom.iter().map(String::as_str)) {
                            let mut on = c.columns.iter().any(|(t, _)| t == s);
                            if ui
                                .add_enabled_ui(!on || c.columns.len() > 1, |ui| {
                                    ui_menu_toggle(ui, s, &mut on)
                                })
                                .inner
                                .changed()
                            {
                                if on {
                                    c.columns.push((s.into(), 140.))
                                } else {
                                    c.columns.retain(|(t, _)| t != s)
                                }
                            }
                        }
                    });
                },
            );
        }
        let more = toolbar_icon(ui, Icon::More, "Collection options", false);
        ui_popup_menu(&more, None, PopupCloseBehavior::CloseOnClick, |ui| {
            if ui_menu_item(ui, Some(Icon::Close), "Clear filters", "", false, active).clicked() {
                self.reset_filters();
                ui.close();
            }
            if ui_menu_item(
                ui,
                Some(Icon::Refresh),
                "Restore default columns",
                "",
                false,
                true,
            )
            .clicked()
            {
                self.ws.db.columns = Config::default().columns;
                ui.close();
            }
            if ui_menu_item(ui, Some(Icon::Copy), "Copy visible paths", "", false, true).clicked() {
                self.refresh_records();
                ui.ctx().copy_text(
                    self.library
                        .rows
                        .iter()
                        .map(|&i| self.g.nodes[i].path.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
                ui.close();
            }
        });
        if active && ui_button(ui, "Clear", ButtonVariant::Ghost).clicked() {
            self.reset_filters();
        }
    }
}
fn toolbar_icon(ui: &mut Ui, icon: Icon, tip: &str, active: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(CONTROL_MD), Sense::click());
    row_fill(ui, &r, false);
    draw_icon(
        ui,
        rect.center(),
        icon,
        if active {
            tokens().lavender
        } else {
            tokens().secondary
        },
    );
    if active {
        paint_squircle_filled(
            ui.painter(),
            Rect::from_center_size(rect.right_top() + vec2(-5., 5.), Vec2::splat(5.)),
            2.,
            tokens().lavender,
        );
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), tip));
    r.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
}

impl Config {
    fn saved_for(&self, db: bool) -> Self {
        Self {
            saved_in_collections: Some(db),
            ..self.clone()
        }
    }

    fn saved_surface(&self, fallback_db: bool) -> View {
        if self.saved_in_collections.unwrap_or(fallback_db) {
            View::Database
        } else {
            View::Library
        }
    }

    pub(super) fn is_active_saved(&self, current: &Self, db: bool) -> bool {
        self.saved_in_collections.is_none_or(|origin| origin == db)
            && self.same_query(current)
            && self.columns == current.columns
    }

    fn rank_collection(&mut self) {
        match self.category {
            10 => {
                self.sort = "Incoming".to_owned();
                self.reverse = true;
            }
            11 => {
                self.sort = "Degree".to_owned();
                self.reverse = false;
            }
            _ => {}
        }
    }
    fn sanitize(&mut self) {
        if self.category >= CATEGORIES.len() {
            self.category = 0;
        }
        if self.mode > 6 {
            self.mode = 2;
        }
        self.group = self.group.min(2);
        if self.columns.is_empty() {
            self.columns = Self::default().columns;
        }
        for (_, width) in &mut self.columns {
            *width = width.clamp(60., 600.);
        }
    }
    fn same_query(&self, other: &Self) -> bool {
        self.mode == other.mode
            && self.projection == other.projection
            && self.category == other.category
            && self.tags == other.tags
            && self.filter == other.filter
            && self.domain == other.domain
            && self.sort == other.sort
            && self.reverse == other.reverse
            && self.group == other.group
    }
}
fn group(n: &crate::graph::Node, k: usize) -> &str {
    match k {
        1 => &n.domain,
        2 => n.path.rsplit_once('/').map_or("Root", |p| p.0),
        _ => "",
    }
}
#[test]
fn dates() {
    assert_eq!(date(86400), "1970-01-02");
    assert_eq!(date(1709164800), "2024-02-29");
}

#[test]
fn restored_views_recover_invalid_display_values() {
    let mut c = Config {
        category: 999,
        mode: 777,
        columns: vec![],
        ..Default::default()
    };
    c.sanitize();
    assert_eq!((c.category, c.mode), (0, 2));
    assert!(!c.columns.is_empty());
    let old = c.clone();
    c.columns[0].1 = 81.;
    assert!(old.same_query(&c));
    c.filter.push('a');
    assert!(!old.same_query(&c));
}
#[test]
fn desktop_collection_toolbar_keeps_search_and_actions_on_one_row() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    app.ws.db.category = 1;
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 480.))),
        ..Default::default()
    };
    let out = ctx.run(raw, |ctx| {
        CentralPanel::default().show(ctx, |ui| app.collection_toolbar(ui, true));
    });
    let center = |label: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos.y + t.galley.size().y * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    for label in ["Fields & rules", "Clear"] {
        assert!(
            (center("Find notes…") - center(label)).abs() < 12.,
            "{label} wrapped"
        );
    }
}
#[test]
fn virtualized_records_track_groups_and_external_bookmarks() {
    let ctx = Context::default();
    let mut app = App::new(PathBuf::from("tests/fixtures/collection-ui"), &ctx);
    let files = (0..1000)
        .map(|i| {
            let name = format!("folder{}/{i:04}.md", i / 500);
            (
                name,
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan("Some text.")),
                },
            )
        })
        .collect();
    app.g = Arc::new(Graph::build(&files));
    app.ws.db = Config {
        group: 1,
        ..Config::default()
    };
    for mode in 0..3 {
        app.ws.db.mode = mode;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 360.))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            CentralPanel::default().show(ctx, |ui| app.collection(ui, mode == 2));
        });
        assert_eq!(app.library.groups, [(0, 500), (501, 500)]);
        assert_eq!(app.library.rows.len(), 1000);
        assert!(
            out.shapes.len() < 1000,
            "offscreen rows should not be painted"
        );
    }
    app.ws.db.category = 2;
    app.refresh_records();
    assert!(app.library.rows.is_empty());
    app.ws.bookmarks.push(Bookmark {
        page: Place {
            path: app.g.nodes[42].path.clone(),
            ..Default::default()
        },
        ..Default::default()
    });
    app.refresh_records();
    assert_eq!(app.library.rows, [42]);
}

#[test]
fn dismissing_group_chip_rebuilds_visible_rows() {
    let ctx = Context::default();
    let mut app = App::new(PathBuf::from("tests/fixtures/collection-ui"), &ctx);
    let files = [(
        "folder/Note.md".into(),
        crate::parse::File {
            stamp: (std::time::UNIX_EPOCH, 0),
            data: Some(crate::parse::scan("Note body")),
        },
    )]
    .into_iter()
    .collect();
    app.g = Arc::new(Graph::build(&files));
    app.ws.db.group = 2;
    app.ws.db.filter = "note".into();
    let mut render = |events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 560.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.collection(ui, true));
            },
        )
    };
    let output = render(vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(t) if t.galley.text() == "By folder" => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .expect("active grouping should be visible");
    for pressed in [true, false] {
        render(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(app.ws.db.group, 0);
    assert!(app.library.groups.is_empty());
    assert_eq!(app.ws.db.filter, "note");
    assert_eq!(app.library.rows, [0]);
}

#[test]
fn saved_view_surface_round_trips_without_changing_the_query() {
    for mode in 0..=6 {
        let live = Config {
            mode,
            filter: "tide".to_owned(),
            ..Config::default()
        };
        for db in [false, true] {
            let saved = live.saved_for(db);
            let json = serde_json::to_string(&saved).unwrap();
            let decoded: Config = serde_json::from_str(&json).unwrap();
            let expected = if db { View::Database } else { View::Library };
            assert_eq!(decoded.saved_surface(!db), expected);
            assert_eq!(decoded.mode, mode);
            assert!(decoded.is_active_saved(&live, db));
            assert!(!decoded.is_active_saved(&live, !db));
            let mut resized = live.clone();
            resized.columns[0].1 += 1.;
            assert!(!decoded.is_active_saved(&resized, db));
        }
        assert!(!serde_json::to_string(&live)
            .unwrap()
            .contains("saved_in_collections"));
    }
}

#[test]
fn saved_view_legacy_uses_the_callers_surface_until_resaved() {
    let old: Config = serde_json::from_str(r#"{"mode":5,"filter":"old"}"#).unwrap();
    assert_eq!(old.saved_surface(true), View::Database);
    assert_eq!(old.saved_surface(false), View::Library);
    assert_eq!(old.saved_for(false).saved_surface(true), View::Library);
    assert_eq!(old.saved_for(true).saved_surface(false), View::Database);
}

#[test]
fn saved_view_routes_and_sanitizes_on_restore() {
    let ctx = Context::default();
    let mut app = App::new(PathBuf::from("tests/fixtures/collection-ui"), &ctx);
    let saved = Config {
        mode: 5,
        ..Config::default()
    }
    .saved_for(false);
    app.restore_saved_view(saved, true);
    assert_eq!(app.ws.view(), View::Library);
    assert_eq!(app.ws.db.mode, 5);
    assert!(app.ws.db.saved_in_collections.is_none());
    let bad = Config {
        mode: 88,
        ..Config::default()
    }
    .saved_for(true);
    app.restore_saved_view(bad, false);
    assert_eq!(app.ws.view(), View::Database);
    assert_eq!(app.ws.db.mode, 2);
    app.drawing_other = true;
    app.restore_saved_view(Config::default().saved_for(false), true);
    assert_eq!(app.ws.view(), View::Database);
    assert_eq!(app.library.pending_view, Some(View::Library));
}
