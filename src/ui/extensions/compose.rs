//! API 2 entries are namespaced data projections. Only the host can perform an effect.
use super::*;
use std::sync::{atomic::Ordering, Weak};

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Contract {
    Exclusive(Contribution),
    Many(Vec<Entry>),
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = include_str!("../../../examples/extensions/review-desk.json");
    fn shortcut(app: &mut App, ctx: &Context) {
        let modifiers = Modifiers::COMMAND | Modifiers::ALT;
        let key = Event::Key {
            key: Key::J,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let _ = ctx.run(
            RawInput {
                modifiers,
                events: vec![key],
                ..Default::default()
            },
            |ctx| app.shortcuts(ctx),
        );
    }
    #[test]
    fn manifests_opening_retired_views_still_load() {
        let open = |name: &str| serde_json::from_str::<Open>(&format!("\"{name}\"")).unwrap();
        assert_eq!(open("health").action(), Action::Home);
        assert_eq!(open("learning").action(), Action::Global);
        assert_eq!(open("library").action(), Action::Library);
        let legacy = SAMPLE.replace(r#""open": "home""#, r#""open": "health""#);
        assert_ne!(legacy, SAMPLE);
        Extensions::default().install(legacy).unwrap();
    }
    #[test]
    fn install_coexist_restart_and_revoke_live_commands() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let s = &mut app.ws.extensions;
        s.install(SAMPLE.into()).unwrap();
        assert!(s.install(SAMPLE.into()).is_err());
        s.install(
            SAMPLE
                .replace("studio.review", "local.review")
                .replace("task-todo:review", "tag:reading"),
        )
        .unwrap();
        s.disabled.remove("studio.review");
        s.disabled.remove("local.review");
        s.private.get_mut("studio.review").unwrap().message = "Lab".into();
        app.ws.fix();
        app.ws = Workspace::decode(&serde_json::to_vec(&app.ws).unwrap()).unwrap();
        app.platform.host.reload(&app.ws.extensions);
        let rows = app.extension_rows(Slot::Dashboard);
        assert_eq!(rows.len(), 2);
        assert!(rows[1].title.starts_with("Lab Indexed notes"));
        assert!(!rows[0].title.starts_with("Lab"));
        let actions = app.extension_rows(Slot::Command);
        assert_eq!(actions[0].shortcut, "Ctrl+Alt+J");
        assert!(actions[1].shortcut.is_empty());
        assert_eq!(actions[1].conflict.as_deref(), Some("Ctrl+Alt+J"));
        app.show_view(View::Settings);
        app.category = settings::SHORTCUTS;
        app.platform.recording = Some(Action::Home);
        shortcut(&mut app, &ctx);
        assert!(app.platform.key_error.contains("local.review:review"));
        assert_eq!(app.ws.keys.binding(Action::Home), "Ctrl+H");
        shortcut(&mut app, &ctx);
        assert_eq!(app.query, "tag:reading");
        app.ws.extensions.disabled.insert("local.review".into());
        assert_eq!(app.extension_rows(Slot::Command)[0].shortcut, "Ctrl+Alt+J");
        ctx.memory_mut(|m| m.surrender_focus(Id::new("note search")));
        shortcut(&mut app, &ctx);
        assert_eq!(app.query, "task-todo:review");
        assert_eq!(app.ws.section, 1);
        assert_eq!(
            app.extension_query("@studio.review:pending"),
            "task-todo:review"
        );
        app.query.clear();
        app.ws.extensions.disabled.insert("local.review".into());
        app.ws.extensions.disabled.insert("studio.review".into());
        assert!(!app.invoke_extension(&actions[0].id, &ctx));
        assert!(app.extension_rows(Slot::Dashboard).is_empty());
        shortcut(&mut app, &ctx);
        assert!(app.query.is_empty());
        app.ws.extensions.disabled.remove("studio.review");
        app.platform.host.forced_safe = true;
        ctx.memory_mut(|m| m.surrender_focus(Id::new("note search")));
        shortcut(&mut app, &ctx);
        assert!(app.query.is_empty());
        assert!(!app.invoke_extension("studio.review:review", &ctx));
        app.platform.host.forced_safe = false;
        app.ws.extensions.remove("studio.review");
        assert!(!app.invoke_extension("studio.review:review", &ctx));
        assert!(!app.ws.extensions.private.contains_key("studio.review"));
    }
    #[test]
    fn context_projects_the_clicked_note_and_reload_preserves_other_panels() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let files = [("First.md", "one two"), ("Second.md", "three four five")]
            .into_iter()
            .map(|(path, body)| {
                (
                    path.to_string(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(body)),
                    },
                )
            })
            .collect();
        app.g = Arc::new(Graph::build(&files));
        app.selected = Some(0);
        for id in ["studio.review", "local.review"] {
            app.ws
                .extensions
                .install(
                    SAMPLE
                        .replace("degree", "words")
                        .replace("studio.review", id),
                )
                .unwrap();
            app.ws.extensions.disabled.remove(id);
        }
        app.platform.host.reload(&app.ws.extensions);
        assert!(app.rows_for(Slot::Context, Some(1))[0]
            .title
            .ends_with("·   3"));
        assert!(app.extension_rows(Slot::Context)[0]
            .title
            .ends_with("·   2"));
        assert!(app.invoke_extension("studio.review:panel", &ctx));
        app.platform
            .host
            .reload_one(&app.ws.extensions, "local.review")
            .unwrap();
        assert_eq!(
            app.platform.host.runtime.panel.as_deref(),
            Some("studio.review:panel")
        );
        app.platform
            .host
            .reload_one(&app.ws.extensions, "studio.review")
            .unwrap();
        assert!(app.platform.host.runtime.panel.is_none());
    }
    #[test]
    fn revoked_search_and_workspace_do_not_return_on_reactivation() {
        let ctx = Context::default();
        let mut a = App::new(Default::default(), &ctx);
        a.ws.extensions.install(SAMPLE.into()).unwrap();
        a.ws.extensions.disabled.remove("studio.review");
        a.platform.host.reload(&a.ws.extensions);
        a.query = " @studio.review:pending".into();
        a.search();
        assert!(a.invoke_extension("studio.review:workspace", &ctx));
        assert!(a.invoke_extension("studio.review:panel", &ctx));
        a.ws.extensions.safe = true;
        let _ = ctx.run(Default::default(), |ctx| {
            a.extension_frame(ctx);
            a.poll_search(ctx);
        });
        assert!(
            a.platform.host.runtime.workspace.is_none() && a.platform.host.runtime.panel.is_none()
        );
        assert_eq!(a.extension_query(a.query.trim()), "@studio.review:pending");
        a.ws.extensions.safe = false;
        assert!(!a.extension_rows(Slot::Command).is_empty());
        assert!(a.platform.host.runtime.workspace.is_none());
    }
    #[test]
    fn bad_contracts_fail_closed_and_aggregate_is_revoked() {
        for bad in [
            SAMPLE.replace("ui.reader", "vault.write"),
            SAMPLE.replace("\"api_version\": 2", "\"api_version\": 3"),
            SAMPLE.replace("\"id\": \"panel\"", "\"id\": \"graph\""),
            SAMPLE.replace("Ctrl+Alt+J", "Space"),
        ] {
            assert!(Manifest::parse(&bad, false).is_err());
        }
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.ws.extensions.install(SAMPLE.into()).unwrap();
        app.ws.extensions.disabled.remove("studio.review");
        app.platform.host.reload(&app.ws.extensions);
        let _ = ctx.run(Default::default(), |ctx| app.extension_frame(ctx));
        app.ws.extensions.safe = true;
        let _ = ctx.run(Default::default(), |ctx| app.extension_frame(ctx));
        assert!(app.platform.host.runtime.job.is_none());
        assert!(app.platform.host.runtime.total.is_none());
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::ui) enum Slot {
    Command,
    Dashboard,
    Sidebar,
    Toolbar,
    Status,
    Context,
    Reader,
    Graph,
    Panel,
    Workspace,
    Metadata,
    Search,
    Analytics,
    Export,
}
impl Slot {
    pub(super) fn lua_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Dashboard => "dashboard",
            Self::Sidebar => "sidebar",
            Self::Toolbar => "toolbar",
            Self::Status => "status",
            Self::Reader => "reader",
            Self::Graph => "graph",
            Self::Metadata => "metadata",
            _ => return None,
        })
    }
    fn permission(self) -> &'static str {
        match self {
            Self::Command => "ui.command",
            Self::Dashboard => "ui.dashboard",
            Self::Sidebar => "ui.sidebar",
            Self::Toolbar => "ui.toolbar",
            Self::Status => "ui.status",
            Self::Context => "ui.context",
            Self::Reader => "ui.reader",
            Self::Graph => "ui.graph",
            Self::Panel => "ui.panel",
            Self::Workspace => "ui.workspace",
            Self::Metadata => "ui.metadata",
            Self::Search => "search.alias",
            Self::Analytics => "ui.analytics",
            Self::Export => "export.summary",
        }
    }
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Data {
    Notes,
    Links,
    Unresolved,
    Words,
    Degree,
    Tags,
    TotalWords,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Open {
    /// `health` names the retired Knowledge health view in older manifests.
    #[serde(alias = "health")]
    Home,
    /// `learning` names the retired Learning paths view in older manifests.
    #[serde(alias = "learning")]
    Graph,
    Library,
    Database,
}
impl Open {
    fn action(self) -> Action {
        match self {
            Self::Home => Action::Home,
            Self::Graph => Action::Global,
            Self::Library => Action::Library,
            Self::Database => Action::Database,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    id: String,
    label: String,
    slot: Slot,
    data: Data,
    open: Option<Open>,
    query: Option<String>,
    key: Option<String>,
}
impl Entry {
    pub(super) fn description(&self, provider: &str) -> String {
        format!(
            "{:?} · @{provider}:{}   {}",
            self.slot,
            self.id,
            self.key.as_deref().unwrap_or_default()
        )
    }
}
impl Contract {
    pub(super) fn permissions(&self) -> Result<BTreeSet<&'static str>, &'static str> {
        let entries = match self {
            Self::Exclusive(k) => return Ok(k.required().iter().copied().collect()),
            Self::Many(entries) => entries,
        };
        if entries.is_empty() || entries.len() > 16 {
            return Err("expected 1–16 entries");
        }
        let mut ids = BTreeSet::new();
        let mut required = BTreeSet::from(["storage.private"]);
        for e in entries {
            if e.id.is_empty()
                || e.id.len() > 32
                || !e
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                || !ids.insert(&e.id)
                || e.label.trim().is_empty()
                || e.label.len() > 72
                || e.label.contains(char::is_control)
            {
                return Err("invalid or duplicate contribution");
            }
            required.insert(e.slot.permission());
            let data_permission = match e.data {
                Data::Words | Data::Degree | Data::Tags => "active-note.read",
                Data::TotalWords => {
                    required.insert("jobs.aggregate");
                    "statistics.read"
                }
                Data::Notes | Data::Links | Data::Unresolved => "statistics.read",
            };
            required.insert(data_permission);
            if let Some(key) = &e.key {
                if e.slot != Slot::Command
                    || !commands::chord(key).is_some_and(|(m, _)| m.alt || m.command)
                {
                    return Err("invalid command binding");
                }
                required.insert("keys.bind");
            }
            if e.open.is_some() {
                required.insert("navigation.open");
            }
            if e.slot == Slot::Search && e.query.is_none() {
                return Err("missing search expression");
            }
            if matches!(e.slot, Slot::Export | Slot::Panel | Slot::Workspace)
                && (e.query.is_some() || e.open.is_some())
            {
                return Err("unexpected action for presentation");
            }
            if let Some(q) = &e.query {
                if e.open.is_some()
                    || q.trim().is_empty()
                    || q.len() > 256
                    || q.contains(char::is_control)
                    || !search::valid_expression(q)
                {
                    return Err("invalid search expression");
                }
                required.insert("search.run");
            }
        }
        Ok(required)
    }
}
#[derive(Default)]
pub(super) struct Runtime {
    graph: Weak<Graph>,
    job: Option<search::Job<Option<usize>>>,
    total: Option<usize>,
    panel: Option<String>,
    workspace: Option<String>,
}
impl Runtime {
    pub(super) fn revoke(&mut self, provider: &str) {
        for view in [&mut self.panel, &mut self.workspace] {
            if view
                .as_deref()
                .and_then(|id| id.split_once(':'))
                .is_some_and(|(p, _)| p == provider)
            {
                *view = None;
            }
        }
    }
}
pub(in crate::ui) struct Row {
    pub id: String,
    pub title: String,
    pub shortcut: String,
    pub conflict: Option<String>,
}
impl Host {
    fn contributions<'a>(
        &'a self,
        s: &'a Extensions,
    ) -> impl Iterator<Item = (&'a str, &'a Entry)> {
        self.entries
            .iter()
            .filter(move |m| {
                !self.forced_safe
                    && !s.safe
                    && !s.disabled.contains(&m.id)
                    && s.local.contains_key(&m.id)
            })
            .flat_map(|m| {
                let entries: &[Entry] = match &m.contributes {
                    Contract::Exclusive(_) => &[],
                    Contract::Many(v) => v,
                };
                entries.iter().map(move |e| (m.id.as_str(), e))
            })
    }
    fn resolve<'a>(&'a self, s: &'a Extensions, id: &str) -> Option<(&'a str, &'a Entry)> {
        let (provider, key) = id.split_once(':')?;
        self.contributions(s)
            .find(|(p, e)| *p == provider && e.id == key)
    }
}
impl App {
    fn projection(&self, p: &str, e: &Entry, target: Option<usize>) -> String {
        let note = target
            .and_then(|i| self.g.nodes.get(i))
            .filter(|n| n.kind == Kind::Note);
        let value = match e.data {
            Data::Notes => self.g.notes.to_string(),
            Data::Links => self.g.links.to_string(),
            Data::Unresolved => self.g.missing.to_string(),
            Data::TotalWords => self
                .platform
                .host
                .runtime
                .total
                .map_or_else(|| "Calculating…".into(), |n| n.to_string()),
            Data::Tags => note.map_or_else(
                || "No active note".into(),
                |n| {
                    n.info
                        .tags
                        .iter()
                        .take(8)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            ),
            Data::Words | Data::Degree => note.map_or_else(
                || "No active note".into(),
                |n| {
                    if matches!(e.data, Data::Words) {
                        n.info.words
                    } else {
                        n.degree()
                    }
                    .to_string()
                },
            ),
        };
        let prefix = self
            .ws
            .extensions
            .private
            .get(p)
            .map_or("", |o| o.message.trim());
        format!("{prefix} {}   ·   {value}", e.label)
            .trim_start()
            .to_owned()
    }
    pub(in crate::ui) fn has_contributions(&self, slots: &[Slot]) -> bool {
        self.has_plugin_slots(slots)
            || self
                .platform
                .host
                .contributions(&self.ws.extensions)
                .any(|(_, entry)| slots.contains(&entry.slot))
    }
    pub(in crate::ui) fn extension_rows(&self, slot: Slot) -> Vec<Row> {
        let mut rows = self.rows_for(slot, self.selected);
        if slot == Slot::Command {
            self.plugin_rows(&mut rows);
        }
        rows
    }
    fn rows_for(&self, slot: Slot, target: Option<usize>) -> Vec<Row> {
        let mut taken = std::collections::HashSet::new();
        self.platform
            .host
            .contributions(&self.ws.extensions)
            .filter(|(_, e)| e.slot == slot)
            .map(|(p, e)| {
                let shortcut = e
                    .key
                    .as_ref()
                    .filter(|key| {
                        let Some(pair) = commands::chord(key) else {
                            return false;
                        };
                        if self.ws.keys.reserved(pair) || taken.contains(&pair) {
                            return false;
                        }
                        taken.insert(pair);
                        true
                    })
                    .cloned()
                    .unwrap_or_default();
                Row {
                    id: format!("{p}:{}", e.id),
                    title: self.projection(p, e, target),
                    conflict: e.key.clone().filter(|_| shortcut.is_empty()),
                    shortcut,
                }
            })
            .collect()
    }
    pub(in crate::ui) fn extension_query<'a>(&'a self, raw: &'a str) -> &'a str {
        raw.strip_prefix('@')
            .and_then(|id| self.platform.host.resolve(&self.ws.extensions, id))
            .filter(|(_, e)| e.slot == Slot::Search)
            .and_then(|(_, e)| e.query.as_deref())
            .unwrap_or(raw)
    }
    pub(in crate::ui) fn invoke_extension(&mut self, id: &str, ctx: &Context) -> bool {
        if self.invoke_plugin(id) {
            ctx.request_repaint();
            true
        } else {
            self.invoke_for(id, ctx, self.selected)
        }
    }
    fn invoke_for(&mut self, id: &str, ctx: &Context, target: Option<usize>) -> bool {
        let Some((p, e)) = self.platform.host.resolve(&self.ws.extensions, id) else {
            return false;
        };
        let title = self.projection(p, e, target);
        match e.slot {
            Slot::Export => self.platform.export(
                &self.root,
                "summary",
                &serde_json::json!({"entry":id,"summary":title}),
            ),
            Slot::Panel => self.platform.host.runtime.panel = Some(id.into()),
            Slot::Workspace => {
                self.platform.host.runtime.workspace = Some(id.into());
                self.show_view(View::Home)
            }
            _ => {
                if let Some(q) = &e.query {
                    self.query = q.clone();
                    self.execute(Action::Search, ctx);
                    self.search();
                } else if let Some(open) = e.open {
                    self.execute(open.action(), ctx)
                } else {
                    self.platform.notify(&title, false)
                }
            }
        }
        true
    }
    pub(in crate::ui) fn contributions_ui(&mut self, ui: &mut Ui, slot: Slot) {
        self.contributions_for(ui, slot, self.selected);
        self.plugin_slot(ui, slot);
    }
    pub(in crate::ui) fn contributions_for(
        &mut self,
        ui: &mut Ui,
        slot: Slot,
        target: Option<usize>,
    ) {
        for row in self.rows_for(slot, target) {
            let mode = if ui.layout().main_wrap() {
                TextWrapMode::Extend
            } else {
                TextWrapMode::Truncate
            };
            let title = if row.title.chars().count() > 42 {
                format!("{}…", row.title.chars().take(41).collect::<String>())
            } else {
                row.title.clone()
            };
            if ui
                .add(
                    Button::new(RichText::new(title).size(12.).color(tokens().secondary))
                        .frame(!matches!(
                            slot,
                            Slot::Status | Slot::Sidebar | Slot::Toolbar
                        ))
                        .wrap_mode(mode),
                )
                .on_hover_text(format!("{}\n{}", row.title, row.id))
                .clicked()
                && self.invoke_for(&row.id, ui.ctx(), target)
                && slot == Slot::Context
            {
                ui.close();
            }
        }
    }
    pub(in crate::ui) fn extension_frame(&mut self, ctx: &Context) {
        let host = &mut self.platform.host;
        let needs_job = host
            .contributions(&self.ws.extensions)
            .any(|(_, e)| matches!(e.data, Data::TotalWords));
        let rt = &mut host.runtime;
        let graph = Arc::downgrade(&self.g);
        if !needs_job || !rt.graph.ptr_eq(&graph) {
            rt.total = None;
            rt.job = None;
            rt.graph = Weak::new();
            if needs_job {
                rt.graph = graph;
                let g = Arc::clone(&self.g);
                rt.job = Some(search::Job::new(move |cancel| {
                    let mut sum = 0usize;
                    for n in &g.nodes[..g.notes] {
                        if cancel.load(Ordering::Relaxed) {
                            return None;
                        }
                        sum = sum.saturating_add(n.info.words);
                    }
                    Some(sum)
                }));
            }
        }
        if let Some(result) = rt.job.as_ref().and_then(|job| job.poll(ctx)) {
            rt.total = result;
            rt.job = None;
        }
        if let Some(id) = rt.workspace.clone() {
            if self
                .platform
                .host
                .resolve(&self.ws.extensions, &id)
                .is_none()
            {
                self.platform.host.runtime.workspace = None;
            }
        }
        if let Some(id) = self.platform.host.runtime.panel.clone() {
            let mut open = true;
            if let Some((p, e)) = self.platform.host.resolve(&self.ws.extensions, &id) {
                Window::new(&e.label)
                    .id(Id::new(&id))
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.heading(self.projection(p, e, self.selected));
                    });
            } else {
                open = false
            }
            if !open {
                self.platform.host.runtime.panel = None
            }
        }
        if self.has_contributions(&[Slot::Status]) {
            TopBottomPanel::bottom("provider-status")
                // The window ground shows through, shaped to the window's corners.
                .frame(eframe::egui::Frame::NONE.inner_margin(Margin::symmetric(8, 2)))
                .show_separator_line(false)
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| self.contributions_ui(ui, Slot::Status));
                });
        }
    }
    pub(in crate::ui) fn extension_home(&mut self, ui: &mut Ui) -> bool {
        let Some(id) = self.platform.host.runtime.workspace.clone() else {
            return false;
        };
        let Some((p, e)) = self.platform.host.resolve(&self.ws.extensions, &id) else {
            return false;
        };
        ui.heading(self.projection(p, e, self.selected));
        self.contributions_ui(ui, Slot::Analytics);
        if ui_icon_text_button(
            ui,
            Icon::Back,
            "Return to dashboard",
            ButtonVariant::Secondary,
        )
        .clicked()
        {
            self.platform.host.runtime.workspace = None;
        }
        true
    }
}
