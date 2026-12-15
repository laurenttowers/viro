use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The page a tab shows. Retired views still decode from older workspaces:
/// `Health` reopens as Home and `Learning` as the graph.
#[derive(Default, PartialEq, Eq, Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) enum View {
    Note,
    #[default]
    #[serde(alias = "Learning")]
    Graph,
    Library,
    Database,
    Canvas,
    Settings,
    #[serde(alias = "Health")]
    Home,
    Extensions,
    Plugin,
}
impl View {
    pub(super) fn section(self, previous: usize) -> usize {
        match self {
            Self::Graph => 4,
            Self::Database => 5,
            Self::Canvas => 6,
            Self::Home => 11,
            Self::Extensions => 12,
            Self::Note | Self::Library if matches!(previous, 2 | 3) => previous,
            _ => 0,
        }
    }
}
/// Decodes a list or set, skipping entries this version no longer knows, such as
/// commands or Home widgets removed since the workspace was saved.
pub(super) fn known<'de, D, C>(d: D) -> Result<C, D::Error>
where
    D: serde::Deserializer<'de>,
    C: IntoIterator + FromIterator<C::Item>,
    C::Item: serde::de::DeserializeOwned,
{
    let items = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(items
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}
/// Decodes a map, skipping keys this version no longer knows.
pub(super) fn known_keys<'de, D, K, V>(d: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: serde::de::DeserializeOwned + Ord,
    V: Deserialize<'de>,
{
    let items = BTreeMap::<String, V>::deserialize(d)?;
    Ok(items
        .into_iter()
        .filter_map(|(k, v)| Some((serde_json::from_value(k.into()).ok()?, v)))
        .collect())
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Place {
    pub view: View,
    pub path: String,
    pub offset: f32,
    pub mark: Option<usize>,
    pub source: bool,
    pub local: bool,
}
impl Place {
    pub fn title(&self) -> String {
        if self.view == View::Plugin {
            return self.path.clone();
        }
        if self.view == View::Note {
            self.path
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .trim_end_matches(".md")
                .to_owned()
        } else if self.view == View::Graph {
            if self.local {
                "Map".into()
            } else {
                "Network".into()
            }
        } else if self.view == View::Database {
            "Collections".into()
        } else if self.view == View::Canvas {
            "Board".into()
        } else {
            format!("{:?}", self.view)
        }
    }
}
#[test]
fn recovery_keeps_old_layouts_and_rejects_future_data() {
    let mut w=Workspace::decode(br#"{"tabs":[{"page":{"view":"Note","path":"Intro.md"}}],"layouts":{"Older":{"left":false}}}"#).unwrap();
    assert_eq!(w.view(), View::Note);
    assert!(!w.layouts["Older"].left);
    w.annotations.insert("Intro.md".into(), "Private".into());
    w.positions.insert("Intro.md".into(), 120.);
    let restored = Workspace::decode(&serde_json::to_vec(&w).unwrap()).unwrap();
    assert_eq!(restored.annotations["Intro.md"], "Private");
    assert_eq!(restored.positions["Intro.md"], 120.);
    for raw in [
        r#"{"schema_version":2}"#,
        r#"{"appearance":{"spacing":99}}"#,
        r#"{"dashboard":{"columns":0}}"#,
    ] {
        assert!(Workspace::decode(raw.as_bytes()).is_err(), "{raw}");
    }
    // A shortcut that now collides with a default is dropped, not fatal.
    let (w, repaired) =
        Workspace::decode_repaired(br#"{"keys":{"overrides":{"home":"Ctrl+O"}}}"#).unwrap();
    assert!(w.keys.valid());
    assert_eq!(repaired, ["conflicting keyboard shortcuts"]);
}
#[test]
fn legacy_workspace_with_removed_views_widgets_and_settings_still_decodes() {
    // A complete schema 1 session saved before the cleanup: 12 sidebar links, a Discovery
    // widget, developer diagnostics, graph grid, presets and a study plan.
    let preview = Workspace::decode(include_bytes!(
        "../../tests/fixtures/preview-workspace.json"
    ))
    .unwrap();
    assert!(preview.navigation.valid() && preview.dashboard.valid());
    assert_eq!(preview.view(), View::Graph);
    let raw = r#"{
        "schema_version": 2, "developer": true, "section": 7, "active": 1,
        "tabs": [
            {"id": 1, "page": {"view": "Health"}},
            {"id": 2, "page": {"view": "Learning"}, "back": [{"view": "Health"}]}
        ],
        "navigation": {"order": [11,10,9,8,7,6,5,4,3,2,1,0], "size": 20,
                       "toolbar": ["grid", "home", "activity"]},
        "dashboard": {"order": ["Study", "Recent", "Neglected"], "sizes": [["Daily", 3]]},
        "keys": {"overrides": {"learning": "Ctrl+J"}, "favorites": ["health"], "recent": ["grid"]},
        "graph": {"style": {"grid": true, "minimap": true, "background": [9, 9, 9]},
                  "presets": {"Old": {}}, "study": {"current": {"start": "A.md"}}},
        "closed": [{"page": {"view": "Learning"}}],
        "layouts": {"Old": {"tabs": [{"page": {"view": "Health"}}], "section": 10,
                            "navigation": {"order": [0,1,2,3,4,5,6,7,8,9,10,11]}}}
    }"#;
    let w = Workspace::decode(raw.as_bytes()).unwrap();
    assert_eq!(w.tabs[0].page.view, View::Home);
    assert_eq!(w.tabs[1].page.view, View::Graph);
    assert_eq!(w.tabs[1].back[0].view, View::Home);
    assert_eq!(w.closed[0].page.view, View::Graph);
    assert_eq!(w.layouts["Old"].tabs[0].page.view, View::Home);
    assert_eq!(
        w.section, 0,
        "the Knowledge health section no longer exists"
    );
    assert_eq!(w.navigation.toolbar, [Action::Home]);
    assert_eq!(w.keys.binding(Action::Home), "Ctrl+H");
    assert!(w.graph.style == graph_tools::Style::default());
    // Saving drops the retired fields, and the result decodes again.
    let saved = serde_json::to_string(&w).unwrap();
    for gone in [
        "developer",
        "minimap",
        "presets",
        "study",
        "Health",
        "Learning",
    ] {
        assert!(!saved.contains(&format!("\"{gone}\"")), "{gone}");
    }
    Workspace::decode(saved.as_bytes()).unwrap();
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Tab {
    pub page: Place,
    pub back: Vec<Place>,
    pub forward: Vec<Place>,
    pub pin: bool,
    pub group: usize,
    pub id: dock::TabId,
    pub preview: bool,
}
impl Tab {
    fn visit(&mut self, p: Place) {
        self.forward.clear();
        self.back.push(std::mem::replace(&mut self.page, p));
        if self.back.len() > 100 {
            self.back.remove(0);
        }
    }
    fn travel(&mut self, next: bool) {
        let (from, to) = if next {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        if let Some(p) = from.pop() {
            to.push(std::mem::replace(&mut self.page, p))
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Bookmark {
    pub name: String,
    pub group: String,
    pub page: Place,
    pub query: String,
    pub folder: String,
    pub database: Option<collections::Config>,
    pub graph: Option<(graph_tools::Options, Filters)>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct LayoutState {
    pub dock: dock::Dock,
    pub navigation: panels::Navigation,
    pub appearance: theme::Appearance,
    pub dashboard: dashboard::Dashboard,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub other: Option<usize>,
    pub horizontal: bool,
    pub ratio: f32,
    pub left: bool,
    pub right: bool,
    pub section: usize,
    pub nav_width: f32,
    pub inspector_width: f32,
}
impl LayoutState {
    pub fn valid(&self) -> bool {
        self.dock.valid()
            && self.navigation.valid()
            && self.appearance.valid()
            && self.dashboard.valid()
    }
}
impl Default for LayoutState {
    fn default() -> Self {
        Self {
            dock: Default::default(),
            navigation: Default::default(),
            appearance: Default::default(),
            dashboard: Default::default(),
            tabs: vec![Tab::default()],
            active: 0,
            other: None,
            horizontal: false,
            ratio: 0.5,
            left: true,
            right: true,
            section: 4,
            nav_width: 252.,
            inspector_width: 316.,
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Workspace {
    pub schema_version: Option<u8>,
    pub extensions: extensions::Extensions,
    pub keys: commands::Keys,
    pub annotations: BTreeMap<String, String>,
    pub presentation: BTreeMap<String, reader::Presentation>,
    pub startup_layout: Option<String>,
    pub previous_session: Option<LayoutState>,
    pub previous_layout: Option<LayoutState>,
    pub positions: BTreeMap<String, f32>,
    pub start_home: bool,
    pub dnd: bool,
    #[serde(flatten)]
    pub layout: LayoutState,
    pub layouts: BTreeMap<String, LayoutState>,
    pub closed: Vec<Tab>,
    pub recent: Vec<String>,
    pub expanded: BTreeSet<String>,
    pub folded: BTreeSet<(String, usize)>,
    pub bookmarks: Vec<Bookmark>,
    pub searches: Vec<String>,
    pub search_order: search::OrderBy,
    pub saved_queries: Vec<String>,
    pub query_options: BTreeMap<String, search::Scope>,
    pub recent_options: BTreeMap<String, search::Scope>,
    pub graph: graph_tools::Options,
    pub forces: Forces,
    pub frozen: bool,
    pub filters: Filters,
    pub db: collections::Config,
    pub views: BTreeMap<String, collections::Config>,
    pub board: board::Board,
    pub sort: usize,
    pub hide_counts: bool,
    pub dense: bool,
    pub reduced_motion: bool,
    pub inspector: usize,
    pub delay: Option<f32>,
    pub scale: Option<f32>,
    pub prefs: reader::Preferences,
}
impl std::ops::Deref for Workspace {
    type Target = LayoutState;
    fn deref(&self) -> &LayoutState {
        &self.layout
    }
}
impl std::ops::DerefMut for Workspace {
    fn deref_mut(&mut self) -> &mut LayoutState {
        &mut self.layout
    }
}
impl Workspace {
    #[cfg(test)]
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::decode_repaired(bytes).map(|(w, _)| w)
    }
    /// Decodes a saved workspace, resetting the settings that no longer pass
    /// this build's checks instead of rejecting the whole file, so an update
    /// that adds a default shortcut or tightens a range keeps the user's tabs,
    /// bookmarks and Canvas. Returns what was reset. Only a newer schema or a
    /// broken current layout still fails.
    pub fn decode_repaired(bytes: &[u8]) -> Result<(Self, Vec<&'static str>), String> {
        let mut w: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if w.schema_version.is_some_and(|v| !matches!(v, 1 | 2))
            || (w.schema_version == Some(2)
                && w.tabs.iter().any(|t| t.id == dock::TabId::default()))
            || !w.layout.valid()
        {
            return Err("Invalid or unsupported layout".into());
        }
        let mut repaired = Vec::new();
        if let Some(v) = w.scale {
            let fixed = if v.is_finite() { v.clamp(0.75, 2.) } else { 1. };
            if fixed != v {
                w.scale = Some(fixed);
                repaired.push("interface scale");
            }
        }
        if let Some(v) = w.delay {
            let fixed = if v.is_finite() {
                v.clamp(0., 1.5)
            } else {
                0.15
            };
            if fixed != v {
                w.delay = Some(fixed);
                repaired.push("tooltip delay");
            }
        }
        if !w.prefs.valid() {
            w.prefs = Default::default();
            repaired.push("reading preferences");
        }
        let before = w.presentation.len();
        w.presentation.retain(|_, p| p.valid());
        if w.presentation.len() != before {
            repaired.push("per-note presentation");
        }
        if !w.extensions.valid() {
            w.extensions = Default::default();
            repaired.push("JSON extensions and plugin settings");
        }
        if w.keys.repair() {
            repaired.push("conflicting keyboard shortcuts");
        }
        let before = w.layouts.len();
        w.layouts.retain(|_, l| l.valid());
        if w.layouts.len() != before {
            repaired.push("named layouts");
        }
        if w.previous_session.as_ref().is_some_and(|l| !l.valid()) {
            w.previous_session = None;
        }
        if w.previous_layout.as_ref().is_some_and(|l| !l.valid()) {
            w.previous_layout = None;
        }
        w.fix();
        Ok((w, repaired))
    }
    pub fn current(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn view(&self) -> View {
        self.current().page.view
    }
    pub fn fix(&mut self) {
        if self.tabs.is_empty() {
            self.tabs.push(Tab::default())
        }
        for t in &mut self.tabs {
            if !t.page.offset.is_finite() {
                t.page.offset = 0.
            }
        }
        if !self.ratio.is_finite() {
            self.ratio = 0.5
        }
        self.active = self.active.min(self.tabs.len() - 1);
        self.ratio = self.ratio.clamp(0.2, 0.8);
        self.layout.reconcile();
        self.nav_width = self.nav_width.clamp(226., 440.);
        self.inspector_width = self.inspector_width.clamp(268., 520.);
        self.inspector = self.inspector.min(8);
        self.schema_version = Some(2);
        if !panels::SECTIONS.contains(&self.section) {
            self.section = 0
        }
    }
    pub(super) fn focus(&mut self, j: usize) {
        if self.tabs[j].group != self.current().group {
            self.other = Some(self.active)
        }
        self.active = j;
        self.fix()
    }
    pub fn reorder(&mut self, from: usize, to: usize) {
        let dest = self.tabs[to].group;
        let mut tab = self.tabs.remove(from);
        tab.group = dest;
        self.tabs.insert(to, tab);
        let remap = |i: usize| {
            if i == from {
                to
            } else {
                let j = i - usize::from(i > from);
                j + usize::from(j >= to)
            }
        };
        self.other = self.other.map(remap);
        self.active = remap(self.active);
        self.focus(to);
    }
    pub fn close(&mut self, j: usize) {
        if self.tabs[j].pin {
            return;
        }
        let group = self.tabs[j].group;
        let tab = self.tabs.remove(j);
        self.closed.push(tab);
        if self.closed.len() > 32 {
            self.closed.remove(0);
        }
        if self.active == j {
            self.active = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.group == group)
                .min_by_key(|(k, _)| k.abs_diff(j))
                .map_or(0, |(k, _)| k)
        } else if self.active > j {
            self.active -= 1
        }
        self.other = self.other.and_then(|k| {
            if k == j {
                None
            } else {
                Some(k - usize::from(k > j))
            }
        });
        self.fix()
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LayoutFile {
    schema_version: u8,
    layout: LayoutState,
}
impl LayoutFile {
    fn valid(&self) -> bool {
        let valid = |p: &Place| {
            if p.view == View::Plugin {
                return extensions::lua::valid_view_path(&p.path)
                    && (0.0..=1e9).contains(&p.offset);
            }
            p.path.len() <= 4096
                && !p.path.contains([':', '\\', '\0'])
                && !p.path.starts_with('/')
                && !p.path.split('/').any(|v| v == "..")
                && (0.0..=1e9).contains(&p.offset)
        };
        matches!(self.schema_version, 1 | 2)
            && self.layout.valid()
            && !self.layout.tabs.is_empty()
            && self.layout.tabs.len() <= 256
            && self
                .layout
                .tabs
                .iter()
                .all(|t| valid(&t.page) && t.back.iter().chain(&t.forward).all(valid))
    }
}
type Template = (&'static str, View, Option<View>, bool, bool);
const TEMPLATES: [Template; 6] = [
    ("Reading", View::Note, None, false, true),
    ("Research", View::Note, Some(View::Graph), true, false),
    ("Network exploration", View::Graph, None, true, true),
    (
        "Programming reference",
        View::Note,
        Some(View::Database),
        false,
        false,
    ),
    ("Minimal", View::Note, None, false, false),
    ("Dashboard", View::Home, None, true, false),
];
impl App {
    fn template(&self, first: View, second: Option<View>, side: bool, right: bool) -> LayoutState {
        let page = |view| {
            if view == View::Note {
                self.ws
                    .recent
                    .iter()
                    .find(|p| self.g.path_id(p).is_some())
                    .map_or(
                        Place {
                            view: View::Library,
                            ..Default::default()
                        },
                        |path| Place {
                            view,
                            path: path.clone(),
                            ..Default::default()
                        },
                    )
            } else {
                Place {
                    view,
                    ..Default::default()
                }
            }
        };
        let mut layout = LayoutState {
            left: side,
            right,
            appearance: self.ws.appearance.clone(),
            dashboard: self.ws.dashboard.clone(),
            navigation: self.ws.navigation.clone(),
            ..Default::default()
        };
        layout.tabs[0].page = page(first);
        if let Some(view) = second {
            layout.tabs.push(Tab {
                page: page(view),
                group: 1,
                ..Default::default()
            });
            layout.other = Some(1);
        }
        layout
    }
    pub(super) fn restore_layout(&mut self, layout: LayoutState) {
        self.graph_runtime.cameras = Default::default();
        self.capture();
        let previous = std::mem::replace(&mut self.ws.layout, layout);
        self.ws.previous_layout = Some(previous);
        self.sidebar = self.ws.left;
        self.bind()
    }
    pub(super) fn layout_tools(&mut self, ui: &mut Ui) -> bool {
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(previous) = &self.ws.previous_layout {
                if ui_button_sized(
                    ui,
                    "Undo layout change",
                    ButtonVariant::Secondary,
                    CONTROL_SM,
                )
                .clicked()
                {
                    next = Some(previous.clone());
                }
            }
            if let Some(previous) = &self.ws.previous_session {
                if ui_button_sized(ui, "Last session", ButtonVariant::Secondary, CONTROL_SM)
                    .clicked()
                {
                    next = Some(previous.clone());
                }
            }
            ui_menu_button(
                ui,
                Some(Icon::Layers),
                "Templates",
                ButtonVariant::Secondary,
                |ui| {
                    for (name, first, second, side, right) in TEMPLATES {
                        if ui_menu_item(ui, Some(Icon::Layers), name, "", false, true).clicked() {
                            next = Some(self.template(first, second, side, right));
                            ui.close();
                        }
                    }
                },
            );
            if ui_button_sized(ui, "Export layout", ButtonVariant::Ghost, CONTROL_SM)
                .on_hover_text("Includes tab paths, history, appearance and dashboard")
                .clicked()
            {
                self.capture();
                self.platform.export(
                    &self.root,
                    "layout",
                    &LayoutFile {
                        schema_version: 2,
                        layout: self.ws.layout.clone(),
                    },
                );
            }
            if ui_button_sized(ui, "Import layout…", ButtonVariant::Ghost, CONTROL_SM).clicked() {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .pick_file()
                {
                    match platform::read_json::<LayoutFile>(&p, 2 * 1024 * 1024) {
                        Ok(data) if data.valid() => next = Some(data.layout),
                        _ => self
                            .platform
                            .notify("Invalid layout. The current layout was preserved.", true),
                    }
                }
            }
        });
        if let Some(layout) = next {
            self.restore_layout(layout);
            true
        } else {
            false
        }
    }
}
impl App {
    pub(super) fn capture(&mut self) {
        self.ws.left = self.sidebar;
        // Before the first graph arrives there is no reader or graph selection
        // to capture. Preserve saved marks and paths even when closing early.
        if self.worker.is_none() && self.g.nodes.is_empty() {
            return;
        }
        let a = self.ws.active;
        let page = &mut self.ws.tabs[a].page;
        if page.view == View::Note {
            page.offset = self.reader.offset;
            page.mark = self.reader.mark;
            page.source = self.reader.source;
        }
        if page.view == View::Graph {
            page.path = self
                .selected
                .map(|i| self.g.nodes[i].path.clone())
                .unwrap_or_default();
            page.local = self.filters.local
        }
    }
    pub(super) fn bind(&mut self) {
        self.mark_session_dirty();
        self.author.clear_jump();
        self.ws.fix();
        let p = self.ws.current().page.clone();
        self.ws.section = p.view.section(self.ws.section);
        let id = self.g.path_id(&p.path);
        self.selected = id;
        self.reader = Default::default();
        self.reader.expanded = p.view == View::Note;
        self.reader.mark = p
            .mark
            .filter(|&m| id.is_some_and(|i| self.g.nodes[i].info.source.is_char_boundary(m)));
        self.reader.source = p.source;
        self.reader.offset = p.offset;
        self.reader.restore = true;
        self.filters.local = p.view == View::Graph && p.local && id.is_some();
        self.dirty = true;
        self.fly = None;
        self.drag = None;
        if p.view == View::Note {
            self.ws.recent.retain(|s| s != &p.path);
            self.ws.recent.insert(0, p.path.clone());
            self.ws.recent.truncate(80);
            self.reveal(&p.path);
        }
        self.aux = Default::default();
        self.platform.readers = Default::default();
    }
    pub(super) fn reveal(&mut self, path: &str) {
        for (i, _) in path.match_indices('/') {
            self.ws.expanded.insert(path[..i].into());
        }
        self.follow = true;
    }
    pub(super) fn focus_tab(&mut self, j: usize) {
        self.capture();
        self.ws.focus(j);
        self.bind()
    }
    pub(super) fn visit(&mut self, p: Place, mode: u8) {
        self.capture();
        let a = self.ws.active;
        let group = self.ws.current().group;
        if mode == 0 && !self.ws.current().pin {
            if let Some(j) = self.ws.tabs.iter().position(|t| {
                t.page.view == p.view && t.page.path == p.path && t.page.local == p.local
            }) {
                self.ws.focus(j);
                if p.mark.is_some() {
                    self.ws.tabs[j].visit(p)
                }
            } else {
                self.ws.tabs[a].preview = false;
                self.ws.tabs[a].visit(p)
            }
        } else {
            let target = if mode == 2 {
                self.ws.adjacent(group)
            } else {
                group
            };
            let preview = mode == 3;
            let tab = Tab {
                page: p,
                group: target,
                preview,
                ..Default::default()
            };
            if let Some(j) = self
                .ws
                .tabs
                .iter()
                .position(|t| preview && t.preview && !t.pin && t.group == target)
            {
                self.ws.tabs[j] = tab;
                self.ws.focus(j);
            } else {
                self.ws.tabs.push(tab);
                self.ws.focus(self.ws.tabs.len() - 1);
            }
        }
        self.bind()
    }
    pub(super) fn open_note(&mut self, i: usize, mark: Option<usize>, mode: u8) {
        if i >= self.g.notes {
            return;
        }
        if self.drawing_other {
            self.deferred = Some((i, mark, mode));
            return;
        }
        let p = Place {
            view: View::Note,
            path: self.g.nodes[i].path.clone(),
            offset: self
                .ws
                .positions
                .get(&self.g.nodes[i].path)
                .copied()
                .unwrap_or_default(),
            mark,
            ..Default::default()
        };
        self.visit(p, mode);
        if let Some(offset) = mark {
            let node = &self.g.nodes[i];
            if node.info.source.is_char_boundary(offset) {
                self.author
                    .queue_jump(node.path.clone(), offset, node.info.source.clone());
            }
        }
        self.reader.scroll = mark.is_some();
        if self.reader.scroll {
            self.reader.restore = false
        }
    }
    pub(super) fn show_graph(&mut self, local: bool) {
        let path = self
            .selected
            .map(|i| self.g.nodes[i].path.clone())
            .unwrap_or_default();
        self.show_view(View::Graph);
        let a = self.ws.active;
        self.ws.tabs[a].page.path = path;
        self.ws.tabs[a].page.local = local;
        self.bind();
        self.fit = true;
        self.ws.section = 4;
    }
    pub(super) fn show_view(&mut self, view: View) {
        if let Some(j) = self.ws.tabs.iter().position(|t| t.page.view == view) {
            self.focus_tab(j)
        } else {
            self.visit(
                Place {
                    view,
                    ..Default::default()
                },
                1,
            )
        }
    }
    pub(super) fn travel(&mut self, next: bool) {
        self.capture();
        let a = self.ws.active;
        self.ws.tabs[a].travel(next);
        self.bind()
    }
    pub(super) fn checkpoint(&mut self) -> Result<(), String> {
        if self.writer.is_none() || self.restore_error {
            return Ok(());
        }
        self.save_session_if_needed(false)?;
        if self.worker.is_some() && self.pins_dirty && self.drag.is_none() {
            cache::save(&self.root, &self.platform.profile, self.saved())
                .map_err(|e| e.to_string())?;
            self.pins_dirty = false;
        }
        Ok(())
    }
    pub(super) fn checkpoint_forced(&mut self) -> Result<(), String> {
        self.mark_session_dirty();
        self.checkpoint()
    }
    pub(super) fn save_session(&mut self) -> Result<(), String> {
        self.save_session_if_needed(true)
    }
    fn save_session_if_needed(&mut self, force: bool) -> Result<(), String> {
        if self.restore_error || self.writer.is_none() {
            return Ok(());
        }
        if !force && self.session_epoch == self.saved_session_epoch && self.save_error.is_empty() {
            return Ok(());
        }
        self.capture();
        self.ws.left = self.sidebar;
        self.ws.fix();
        self.ws.forces = self.forces;
        self.ws.frozen = self.frozen;
        self.ws.filters = self.filters.clone();
        self.ws.prefs = self.prefs.clone();
        let data = serde_json::to_vec(&self.ws).map_err(|e| e.to_string())?;
        #[cfg(test)]
        {
            self.session_serializations += 1;
        }
        if data != self.last_saved {
            cache::store(&self.root, &self.platform.profile, &data).map_err(|e| e.to_string())?;
            self.last_saved = data;
        }
        self.saved_session_epoch = self.session_epoch;
        Ok(())
    }
}

#[test]
fn pre_index_capture_keeps_saved_graph_focus_and_reader_marks() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    app.ws = Workspace::decode(include_bytes!("../../tests/fixtures/schema1-split.json")).unwrap();
    app.ws.tabs[1].page.offset = 123.;
    app.ws.tabs[1].page.mark = Some(22);
    app.capture();
    assert_eq!(app.ws.current().page.offset, 123.);
    assert_eq!(app.ws.current().page.mark, Some(22));
    app.ws.tabs[1].page.view = View::Graph;
    app.ws.tabs[1].page.local = true;
    app.capture();
    assert!(app.ws.current().page.local);
    assert_eq!(app.ws.current().page.path, "Second.md");
}

#[test]
fn every_template_restores_and_falls_back_without_a_recent_note() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    for (name, first, second, left, right) in TEMPLATES {
        let layout = app.template(first, second, left, right);
        app.restore_layout(layout);
        let restored = Workspace::decode(&serde_json::to_vec(&app.ws).unwrap()).unwrap();
        assert_eq!(
            restored.tabs.len(),
            1 + usize::from(second.is_some()),
            "{name}"
        );
        let expected = |v| if v == View::Note { View::Library } else { v };
        assert_eq!(restored.view(), expected(first));
        assert_eq!(
            restored.tabs.get(1).map(|t| t.page.view),
            second.map(expected)
        );
        assert_eq!((restored.left, restored.right), (left, right));
        assert!(restored.dock.valid());
    }
}

#[test]
fn out_of_range_settings_are_reset_instead_of_losing_the_workspace() {
    let mut raw: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../tests/fixtures/schema1-split.json")).unwrap();
    raw["scale"] = 9.0.into();
    raw["delay"] = (-3.0).into();
    let (w, repaired) = Workspace::decode_repaired(raw.to_string().as_bytes()).unwrap();
    assert_eq!(w.scale, Some(2.));
    assert_eq!(w.delay, Some(0.));
    assert_eq!(repaired, ["interface scale", "tooltip delay"]);
    assert_eq!(w.tabs.len(), 2, "tabs survive the repair");
    raw["schema_version"] = 99.into();
    assert!(Workspace::decode_repaired(raw.to_string().as_bytes()).is_err());
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_layout_import_is_rejected() {
        let mut data = LayoutFile {
            schema_version: 1,
            layout: LayoutState::default(),
        };
        assert!(data.valid());
        data.layout.tabs[0].page.view = View::Plugin;
        data.layout.tabs[0].page.path = "vault-pulse:pulse".into();
        assert!(data.valid());
        data.layout.tabs[0].page.path = "vault-pulse:../secret".into();
        assert!(!data.valid());
        data.layout.tabs[0].page.view = View::Note;
        data.layout.tabs[0].page.path = "../private".into();
        assert!(!data.valid());
    }
    use super::*;
    #[test]
    fn older_layouts_and_panel_preferences_roundtrip() {
        let mut w: Workspace = serde_json::from_str(
            r#"{"left":false,"tabs":[{"page":{"view":"Note","path":"Intro.md"}}]}"#,
        )
        .unwrap();
        w.fix();
        assert_eq!(w.nav_width, 252.);
        assert!(!w.left);
        w.nav_width = 281.;
        w.inspector_width = 324.;
        w.dense = true;
        w.reduced_motion = true;
        w.scale = Some(1.75);
        w.forces.distance = 87.;
        let w: Workspace = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(w.current().page.title(), "Intro");
        assert!(w.reduced_motion && w.dense && !w.left);
        assert_eq!(
            (w.nav_width, w.inspector_width, w.scale),
            (281., 324., Some(1.75))
        );
        assert_eq!(w.forces.distance, 87.);
    }
    #[test]
    fn reordering_keeps_the_other_panes_visible_note() {
        let tabs = [0, 1, 1, 0]
            .into_iter()
            .enumerate()
            .map(|(i, group)| Tab {
                group,
                page: Place {
                    path: i.to_string(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        let mut w = Workspace {
            layout: LayoutState {
                tabs,
                active: 3,
                other: Some(1),
                ..Default::default()
            },
            ..Default::default()
        };
        w.reorder(0, 3);
        assert_eq!(w.current().page.path, "0");
        assert_eq!(w.tabs[w.other.unwrap()].page.path, "1");
    }
    #[test]
    fn history_restores_passage() {
        let mut t = Tab::default();
        t.page.offset = 323.;
        t.page.mark = Some(12);
        t.visit(Place {
            path: "x".into(),
            ..Default::default()
        });
        t.travel(false);
        assert_eq!(t.page.offset, 323.);
        assert_eq!(t.page.mark, Some(12));
        t.travel(true);
        assert_eq!(t.page.path, "x");
    }
    #[test]
    fn workspace_roundtrip() {
        let mut w = Workspace::default();
        w.tabs.push(Tab {
            group: 1,
            ..Default::default()
        });
        w.focus(1);
        w.bookmarks.push(Bookmark {
            name: "A".into(),
            ..Default::default()
        });
        let mut w: Workspace = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(w.other, Some(0));
        assert_eq!(w.bookmarks[0].name, "A");
        w.close(1);
        assert_eq!(w.other, None);
        assert_eq!(w.closed.len(), 1);
    }
}
