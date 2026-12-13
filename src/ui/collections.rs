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
        self.index_library();
        let margin = if ui.available_width() < 520. { 12 } else { 20 };
        egui_frame(tokens().bg, margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.collection_toolbar(ui, db);
            if self.ws.db.category == 12 && !self.ensure_potential(ui) {
                ui.weak("Finding potential connections…");
                return;
            }
            self.refresh_records();
            ui.add_space(4.);
            let mode = if db { 2 } else { self.ws.db.mode };
            ui.horizontal_wrapped(|ui| {
                if !self.library.rows.is_empty() {
                    self.export_menu(ui);
                }
                let c = &mut self.ws.db;
                ui.label(
                    RichText::new(format!("{} notes", self.library.rows.len()))
                        .color(tokens().secondary)
                        .size(12.),
                );
                if c.projection.rules.active() {
                    ui.small("Property rules active");
                }
                if c.category != 0 {
                    badge(ui, CATEGORIES[c.category], tokens().lavender);
                }
                if !c.domain.is_empty() {
                    badge(ui, &c.domain, crate::graph::color(&c.domain));
                }
                if c.group > 0 {
                    badge(
                        ui,
                        match (c.group, mode) {
                            (1, 0 | 2) => "By domain",
                            (_, 0 | 2) => "By folder",
                            (1, _) => "Domain order",
                            _ => "Folder order",
                        },
                        tokens().secondary,
                    );
                }
                let mut remove = None;
                for t in &c.tags {
                    if ui
                        .small_button(format!("#{t}"))
                        .on_hover_text("Remove tag filter")
                        .clicked()
                    {
                        remove = Some(t.clone());
                    }
                }
                if let Some(t) = remove {
                    c.tags.remove(&t);
                }
            });
            ui.add_space(4.);
            if self.g.notes == 0 {
                self.empty_vault(ui);
            } else if self.library.rows.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.);
                    glyph(ui, Icon::Search, tokens().muted);
                    ui.label(RichText::new("No matching notes").font(semibold(16.)));
                    if ui.button("Clear filters").clicked() {
                        self.reset_filters();
                    }
                });
            } else if mode >= 3 {
                self.projected(ui, mode);
            } else if mode == 2 {
                self.table(ui);
            } else {
                self.records(ui, mode);
            }
        });
    }
    pub(super) fn empty_vault(&mut self, ui: &mut Ui) {
        ui.add_space(16.);
        ui.label("This vault has no Markdown notes.");
        if ui.button("Open local folder…").clicked() {
            self.pick_vault(ui.ctx());
        }
    }
    pub(super) fn reset_filters(&mut self) {
        let c = &mut self.ws.db;
        c.tags.clear();
        c.domain.clear();
        c.category = 0;
        c.filter.clear();
        c.projection.rules = Default::default();
    }
    fn collection_toolbar(&mut self, ui: &mut Ui, db: bool) {
        let c = &mut self.ws.db;
        c.sanitize();
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            page_mark(ui, if db { Icon::Database } else { Icon::Library });
            ui.label(
                RichText::new(if db { "Database" } else { "Library" })
                    .font(semibold(26.))
                    .color(tokens().text),
            );
            ui.add_space(4.);
            let saved = self
                .ws
                .views
                .iter()
                .find(|(_, config)| **config == self.ws.db)
                .map(|(name, _)| name.as_str());
            let label = saved.unwrap_or("Saved views");
            let r = ui
                .add(Button::new(label).truncate().min_size(vec2(56., 28.)))
                .on_hover_text("Library and Database share filters and saved views. Database always shows a table.");
            Popup::menu(&r)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(220.);
                    ui.add(TextEdit::singleline(&mut self.library.name).hint_text("View name"));
                    let name = self.library.name.trim();
                    let exists = self.ws.views.contains_key(name);
                    if ui
                        .add_enabled(
                            !name.is_empty(),
                            Button::new(if exists {
                                "Replace saved view"
                            } else {
                                "Save current view"
                            }),
                        )
                        .clicked()
                    {
                        self.ws.views.insert(name.to_owned(), self.ws.db.clone());
                        self.library.name.clear();
                        ui.close();
                    }
                    if !self.ws.views.is_empty() {
                        ui.separator();
                        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                            for (name, config) in &self.ws.views {
                                if ui.selectable_label(config == &self.ws.db, name).clicked() {
                                    self.ws.db = config.clone();
                                    self.ws.db.sanitize();
                                    ui.close()
                                }
                            }
                        });
                    }
                });
            if !db {
                view_choices(ui, "library-mode", &mut self.ws.db.mode, &[
                    (0,"List"),(1,"Gallery"),(2,"Table"),(3,"Compact"),
                    (4,"Kanban"),(5,"Calendar"),(6,"Timeline"),
                ], "Change library view");
            } else {
                ui.weak("Table · Filters shared with Library");
            }
        });
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            let c = &mut self.ws.db;
            let search_width = (width - 250.).clamp(110., 380.);
            ui.allocate_ui_with_layout(
                vec2(search_width, 34.),
                Layout::top_down(Align::Min),
                |ui| {
                    field(
                        ui,
                        &mut c.filter,
                        "Find notes…",
                        ui.id().with("records-filter"),
                    );
                },
            );
            ui.menu_button("Fields & rules", |ui| c.projection.edit(ui));
            let filter = icon_button(ui, Icon::Filter, "Filter by collection or domain");
            Popup::menu(&filter)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(225.);
                    ui.weak("Collection");
                    ComboBox::from_id_salt("category")
                        .selected_text(CATEGORIES[c.category])
                        .width(220.)
                        .show_ui(ui, |ui| {
                            for (i, t) in CATEGORIES.iter().enumerate() {
                                if ui.selectable_value(&mut c.category, i, *t).changed() {
                                    c.rank_collection();
                                }
                            }
                        });
                    ui.weak("Domain");
                    ComboBox::from_id_salt("domain")
                        .selected_text(if c.domain.is_empty() {
                            "All domains"
                        } else {
                            &c.domain
                        })
                        .width(220.)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut c.domain, String::new(), "All domains");
                            for d in &self.g.domains {
                                ui.selectable_value(&mut c.domain, d.clone(), d);
                            }
                        });
                });
            let sort = icon_button(ui, Icon::Sort, &format!("Sort by {}", c.sort));
            Popup::menu(&sort)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.checkbox(&mut c.reverse, "Descending");
                    ui.separator();
                    ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                        for s in COLUMNS {
                            ui.selectable_value(&mut c.sort, s.to_string(), s);
                        }
                    });
                });
            let group = icon_button(ui, Icon::Layers, "Group notes");
            Popup::menu(&group).show(|ui| {
                for (i, t) in ["No grouping", "Domain", "Folder"].iter().enumerate() {
                    ui.selectable_value(&mut c.group, i, *t);
                }
            });
            if db || c.mode == 2 {
                let r = icon_button(ui, Icon::Database, "Choose columns");
                Popup::menu(&r)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_width(200.);
                        let property = &mut self.library.property;
                        ui.add(TextEdit::singleline(property).hint_text("Property key"));
                        let key = property.trim();
                        if ui
                            .add_enabled(
                                !key.is_empty() && !c.columns.iter().any(|(s, _)| s == key),
                                Button::new("Add metadata column"),
                            )
                            .clicked()
                        {
                            c.columns.push((key.to_owned(), 150.));
                            property.clear();
                        }
                        ui.separator();
                        ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                            for s in COLUMNS {
                                let mut on = c.columns.iter().any(|(t, _)| t == s);
                                if ui
                                    .add_enabled(
                                        !on || c.columns.len() > 1,
                                        Checkbox::new(&mut on, s),
                                    )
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
                    });
            }
            let more = icon_button(ui, Icon::More, "Collection options");
            Popup::menu(&more).show(|ui| {
                if ui.button("Clear filters").clicked() {
                    self.reset_filters();
                    ui.close();
                }
                if ui.button("Restore default columns").clicked() {
                    self.ws.db.columns = Config::default().columns;
                    ui.close();
                }
                if ui.button("Copy visible paths").clicked() {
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
            let c = &self.ws.db;
            if (c.category != 0
                || !c.tags.is_empty()
                || !c.domain.is_empty()
                || !c.filter.is_empty()
                || c.projection.rules.active())
                && ui.button("Clear").clicked()
            {
                self.reset_filters();
            }
        });
    }
}

impl Config {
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
