//! API 3. Only this module translates plugin effects into application actions.
use super::{compose::Row, Extensions, Slot};
use crate::ui::*;
use mlua::{Function, Lua, Table};
use notify::Watcher;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
mod catalog;
mod manager;
mod network;
mod package;
mod registry;
mod runtime;
#[cfg(test)]
mod tests;
mod widgets;
use package::*;
use runtime::{Effect, Event, Snapshot, Vm};
use widgets::{Click, Widget};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(super) const DEFAULT_URL: &str = "";
// Retire the old placeholder even in workspaces saved before the registry was opt-in.
pub(super) fn registry_url<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<String, D::Error> {
    let url = String::deserialize(d)?;
    Ok(if url=="https://raw.githubusercontent.com/viro-app/viro-releases/main/community-plugins.json"{String::new()}else{url})
}
#[derive(Serialize, Deserialize)]
#[serde(from = "StoredGrant")]
pub(super) struct Grant {
    permissions: Vec<String>,
    digest: String,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum StoredGrant {
    Bound {
        permissions: Vec<String>,
        digest: String,
    },
    Legacy(Vec<String>),
}
impl From<StoredGrant> for Grant {
    fn from(value: StoredGrant) -> Self {
        match value {
            StoredGrant::Bound {
                permissions,
                digest,
            } => Self {
                permissions,
                digest,
            },
            StoredGrant::Legacy(permissions) => Self {
                permissions,
                digest: String::new(),
            },
        }
    }
}
type Stamp = Vec<Option<(u64, std::time::SystemTime)>>;
fn metadata(dir: &Path, entry: &str) -> Stamp {
    ["manifest.json", entry, "styles.json", "source.json"]
        .iter()
        .map(|p| {
            let m = fs::symlink_metadata(dir.join(p)).ok()?;
            Some((m.len(), m.modified().ok()?))
        })
        .collect()
}
fn tick() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

pub(in crate::ui) fn valid_view_path(path: &str) -> bool {
    path.split_once(':')
        .is_some_and(|(plugin, view)| id(plugin) && key(view))
}
struct Plugin {
    package: Package,
    source: Option<registry::Entry>,
    scope: String,
    vm: Option<Vm>,
    error: String,
    cache: BTreeMap<String, Widget>,
    stale: BTreeSet<String>,
    shadow: bool,
    style_rejected: std::cell::Cell<bool>,
    stamp: Stamp,
    slot_mask: u16,
    strikes: u8,
    start: bool,
    pending: Pending,
    events: [Option<String>; 4],
    actions: std::collections::VecDeque<(Function, mlua::Value)>,
}
impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = self.pending.flush(&mut self.package, None);
    }
}
impl Plugin {
    fn invalidate(&mut self) {
        self.stale.extend(self.cache.keys().cloned())
    }
    fn exhausted(&self) -> bool {
        self.vm.as_ref().is_some_and(Vm::exhausted)
    }
    fn flush_sync(&mut self) -> Result<()> {
        if let Some(vm) = &self.vm {
            let mut h = vm.host.try_borrow_mut()?;
            h.flush(None)?;
            self.package.data = h.package.data.clone();
        }
        self.pending.flush(&mut self.package, None)
    }
    fn check<T>(&mut self, result: mlua::Result<T>) -> Option<T> {
        if self.vm.as_ref().is_some_and(|v| v.overrun.get()) {
            self.strikes += 1;
            if self.strikes >= 3 {
                self.fail("Disabled: exceeded CPU budget");
                return None;
            }
            if result.is_err() {
                return None;
            }
        } else {
            self.strikes = 0
        }
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }
    fn launch(&mut self, snapshot: Snapshot, deadline: Option<Instant>) {
        self.start = false;
        match Vm::load(self.package.clone(), snapshot, deadline) {
            Ok(vm) => {
                self.slot_mask = [
                    Slot::Dashboard,
                    Slot::Sidebar,
                    Slot::Status,
                    Slot::Toolbar,
                    Slot::Reader,
                    Slot::Graph,
                    Slot::Metadata,
                ]
                .into_iter()
                .filter(|s| {
                    s.lua_name()
                        .is_some_and(|n| vm.host.borrow().slots.contains_key(n))
                })
                .fold(0, |mask, s| mask | (1 << s as u8));
                self.strikes = 0;
                self.vm = Some(vm)
            }
            Err(e) if e.to_string().contains("budget") => {
                self.strikes += 1;
                if self.strikes >= 3 {
                    self.fail("Disabled: exceeded CPU budget")
                } else {
                    self.start = true
                }
            }
            Err(e) => self.fail(e),
        }
    }

    fn stop(&mut self) {
        self.cache.clear();
        self.actions.clear();
        self.slot_mask = 0;
        self.vm = None;
    }
    fn revoke(&mut self) {
        self.start = false;
        self.events = Default::default();
        if let Some(vm) = &mut self.vm {
            vm.unload = false;
            if let Ok(mut h) = vm.host.try_borrow_mut() {
                h.revoked = true;
                h.effects.clear();
            }
        }
        self.stop();
    }
    fn fail(&mut self, e: impl ToString) {
        self.error = e.to_string().chars().take(512).collect();
        if let Some(vm) = &mut self.vm {
            vm.unload = false;
        }
        self.stop()
    }
    fn run(&mut self, f: Function, args: impl mlua::IntoLuaMulti) {
        if let Some(vm) = &self.vm {
            let result = vm.call::<()>(f, args);
            self.check(result);
            self.invalidate();
        }
    }
    fn render(&mut self, ui: &mut Ui, name: &str, f: Function) {
        if !self.cache.contains_key(name) || self.stale.contains(name) {
            if self.exhausted() {
                ui.ctx().request_repaint()
            } else if let Some(vm) = &self.vm {
                let result = vm
                    .render(f, name)
                    .and_then(|t| Widget::parse(t, 1, &mut 256));
                {
                    let h = vm.host.borrow();
                    if !h.effects.is_empty() || h.pending.is_dirty() {
                        ui.ctx().request_repaint()
                    }
                }
                if let Some(tree) = self.check(result) {
                    self.stale.remove(name);
                    self.cache.insert(name.into(), tree);
                } else if self.vm.is_some() {
                    ui.ctx().request_repaint()
                }
            }
        }
        let Some(vm) = &self.vm else { return };
        let mut click = None;
        if let Some(w) = self.cache.get_mut(name) {
            ui.push_id((&self.scope, name), |ui| w.show(ui, &mut click));
        }
        if click.is_some() {
            ui.ctx().request_repaint()
        }
        match click {
            Some(Click::Call(f, v)) => match vm.argument(&v) {
                Ok(arg) if self.exhausted() => {
                    if self.actions.len() < 32 {
                        self.actions.push_back((f, arg))
                    }
                }
                Ok(arg) => self.run(f, arg),
                Err(e) => self.fail(e),
            },
            Some(Click::Note(path)) => {
                if self.package.manifest.allows("navigation.open") {
                    vm.host.borrow_mut().navigate(Effect::Note(path))
                } else {
                    self.fail("permission denied: navigation.open")
                }
            }
            None => {}
        }
    }
}

#[derive(Default)]
struct WatchState {
    touched: BTreeSet<String>,
    rescan_all: bool,
}

enum WatchImpact {
    Ignore,
    Plugins(BTreeSet<String>),
    RescanAll,
}

fn record_watch_event(
    roots: &[PathBuf],
    state: &std::sync::Mutex<WatchState>,
    dirty: &AtomicU64,
    event: notify::Result<notify::Event>,
) -> bool {
    let impact = match event {
        Ok(e) => watch_impact(roots, &e),
        Err(_) => WatchImpact::RescanAll,
    };
    match impact {
        WatchImpact::Ignore => return false,
        WatchImpact::RescanAll => {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.rescan_all = true;
            guard.touched.clear();
        }
        WatchImpact::Plugins(ids) => {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.rescan_all {
                if guard.touched.len() + ids.len() > 128 {
                    guard.rescan_all = true;
                    guard.touched.clear();
                } else {
                    guard.touched.extend(ids);
                }
            }
        }
    }
    dirty.store(tick(), Ordering::Release);
    true
}

#[derive(Default)]
pub(in crate::ui) struct Engine {
    plugins: BTreeMap<String, Plugin>,
    errors: Vec<String>,
    initialized: bool,
    safe: bool,
    watcher: Option<notify::RecommendedWatcher>,
    dirty: Arc<AtomicU64>,
    watch_state: Arc<std::sync::Mutex<WatchState>>,
    roots: Vec<PathBuf>,
    selected: Option<usize>,
    view: Option<View>,
    theme: std::cell::Cell<Option<(Tokens, Tokens)>>,
    shortcuts: std::cell::RefCell<std::collections::HashSet<(Modifiers, Key)>>,
    last: Option<Instant>,
    watched: Vec<PathBuf>,
    graph: std::sync::Weak<Graph>,
    page: String,
    query: String,
    pub(super) community: bool,
    remote: registry::Community,
    session_stopped: BTreeSet<String>,
    registry_draft: Option<String>,
    registry_draft_source: String,
    registry_notice: String,
}
impl Engine {
    pub(in crate::ui) fn invalidate(&mut self) {
        for p in self.plugins.values_mut() {
            if let Some(vm) = &mut p.vm {
                vm.unload = false
            }
        }
        self.plugins.clear();
        self.theme.set(None);
        self.initialized = false;
    }
    #[cfg(test)]
    fn discover(&mut self, roots: &[PathBuf], s: &Extensions, safe: bool, snapshot: &Snapshot) {
        self.scan(roots, s, safe);
        for p in self.plugins.values_mut().filter(|p| p.start) {
            p.launch(snapshot.clone(), None)
        }
    }
    fn scan(&mut self, roots: &[PathBuf], s: &Extensions, safe: bool) {
        let (rescan_all, touched) = {
            let mut guard = self.watch_state.lock().unwrap_or_else(|e| e.into_inner());
            let rescan = std::mem::take(&mut guard.rescan_all);
            let touched = std::mem::take(&mut guard.touched);
            (rescan, touched)
        };
        self.theme.set(None);
        self.errors.clear();
        if safe {
            for p in self.plugins.values_mut() {
                if let Some(vm) = &mut p.vm {
                    vm.unload = false
                }
            }
        }
        let mut old = std::mem::take(&mut self.plugins);
        for (index, root) in roots.iter().enumerate() {
            if check_dir(root).is_err() {
                continue;
            }
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten().take(512) {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !id(&name) || index > 0 && self.remote.updating.as_ref() == Some(&name) {
                    continue;
                }
                let dir = entry.path();
                if let Some(vault) = self.plugins.get_mut(&name) {
                    if index > 0 && dir.is_dir() {
                        vault.shadow = true;
                        self.errors
                            .push(format!("Space plugin {name} shadows global plugin"))
                    }
                    continue;
                }
                if self.plugins.len() + self.errors.len() >= 64 {
                    continue;
                }
                let scope = format!("{index}:{name}");
                let grant = s.grants.get(&scope);
                let session_stopped = self.session_stopped.contains(&scope);
                let force_rehash = rescan_all || touched.contains(&name);
                let mut reloaded_package = None;
                if let Some(prev) = old
                    .get(&name)
                    .filter(|p| p.scope == scope && p.package.dir == dir && check_dir(&dir).is_ok())
                {
                    let prev_enabled = !safe && !session_stopped && prev.package.approved(grant);
                    let prev_active = prev.vm.is_some() || prev.start || !prev.error.is_empty();
                    if !force_rehash
                        && prev.stamp == metadata(&dir, &prev.package.manifest.entry)
                        && prev_active == prev_enabled
                    {
                        if let Some(mut p) = old.remove(&name) {
                            p.shadow = false;
                            self.plugins.insert(name, p);
                            continue;
                        }
                    } else if force_rehash {
                        match Package::load(&dir, &name) {
                            Ok(reloaded) => {
                                let new_enabled =
                                    !safe && !session_stopped && reloaded.approved(grant);
                                let new_source =
                                    registry::Entry::source(&dir).filter(|e| e.id == name);
                                let source_same = new_source.as_ref().map(|e| &e.digest)
                                    == prev.source.as_ref().map(|e| &e.digest);
                                if reloaded.digest == prev.package.digest
                                    && reloaded.manifest == prev.package.manifest
                                    && source_same
                                    && prev_active == new_enabled
                                {
                                    if let Some(mut p) = old.remove(&name) {
                                        p.stamp = metadata(&dir, &reloaded.manifest.entry);
                                        p.source = new_source;
                                        p.shadow = false;
                                        self.plugins.insert(name, p);
                                        continue;
                                    }
                                }
                                reloaded_package = Some(reloaded);
                            }
                            Err(e) => {
                                if let Some(mut prev) = old.remove(&name) {
                                    prev.revoke();
                                }
                                self.errors.push(format!("{name}: {e}"));
                                continue;
                            }
                        }
                    }
                }
                let mut had_prev = false;
                if let Some(mut prev) = old.remove(&name) {
                    had_prev = true;
                    if grant.is_none() {
                        prev.revoke();
                    }
                    drop(prev);
                }
                let package = match reloaded_package {
                    Some(mut p) => {
                        if had_prev {
                            if let Ok(raw) = optional(&dir.join("data.json"), DATA) {
                                if let Ok(data) = serde_json::from_str(&raw) {
                                    p.data = data;
                                }
                            }
                        }
                        p
                    }
                    None => match Package::load(&dir, &name) {
                        Ok(p) => p,
                        Err(e) => {
                            self.errors.push(format!("{name}: {e}"));
                            continue;
                        }
                    },
                };
                let p = Plugin {
                    stamp: metadata(&dir, &package.manifest.entry),
                    start: !safe && !session_stopped && package.approved(grant),
                    shadow: false,
                    style_rejected: Default::default(),
                    slot_mask: 0,
                    strikes: 0,
                    pending: Pending::default(),
                    stale: Default::default(),
                    events: Default::default(),
                    actions: Default::default(),
                    source: registry::Entry::source(&dir).filter(|e| e.id == name),
                    scope,
                    package,
                    vm: None,
                    error: String::new(),
                    cache: BTreeMap::new(),
                };
                self.plugins.insert(name, p);
            }
        }
        for mut leftover in old.into_values() {
            if !s.grants.contains_key(&leftover.scope) {
                leftover.revoke();
            }
        }
        self.initialized = true;
        self.safe = safe;
    }
    fn revoke_plugin(&mut self, id: &str, settings: &mut Extensions) -> bool {
        let Some(p) = self.plugins.get_mut(id) else {
            return false;
        };
        p.revoke();
        self.session_stopped.remove(&p.scope);
        let removed = settings.grants.remove(&p.scope).is_some();
        self.theme.set(None);
        self.initialized = false;
        removed
    }
    fn stop_for_session(&mut self, id: &str) -> bool {
        let Some(p) = self.plugins.get_mut(id) else {
            return false;
        };
        let was_active = p.vm.is_some() || p.start;
        p.revoke();
        let newly_stopped = self.session_stopped.insert(p.scope.clone());
        self.theme.set(None);
        was_active || newly_stopped
    }
    fn watch(&mut self, roots: &[PathBuf], ctx: &Context) {
        let available = roots
            .iter()
            .filter(|p| p.is_dir() && check_dir(p).is_ok())
            .cloned()
            .collect::<Vec<_>>();
        if available == self.watched {
            return;
        }
        let dirty = self.dirty.clone();
        let watch_state = self.watch_state.clone();
        let ctx = ctx.clone();
        self.watched.clear();
        self.watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if !record_watch_event(&available, &watch_state, &dirty, event) {
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(200));
        })
        .ok();
        if let Some(w) = &mut self.watcher {
            for root in roots {
                if root.is_dir()
                    && check_dir(root).is_ok()
                    && w.watch(root, notify::RecursiveMode::Recursive).is_ok()
                {
                    self.watched.push(root.clone());
                }
            }
        }
    }
}
fn watch_impact(roots: &[PathBuf], e: &notify::Event) -> WatchImpact {
    use notify::{event::ModifyKind, EventKind};
    if e.need_rescan() {
        return WatchImpact::RescanAll;
    }
    if matches!(e.kind, EventKind::Access(_)) {
        return WatchImpact::Ignore;
    }
    let mut ids = BTreeSet::new();
    for p in &e.paths {
        for root in roots {
            let Ok(rel) = p.strip_prefix(root) else {
                continue;
            };
            let mut parts = rel.iter();
            let Some(folder) = parts.next() else {
                return WatchImpact::RescanAll;
            };
            let Some(folder_name) = folder.to_str().filter(|s| id(s)) else {
                continue;
            };
            let Some(file) = parts.next() else {
                if matches!(
                    e.kind,
                    EventKind::Create(_)
                        | EventKind::Remove(_)
                        | EventKind::Modify(ModifyKind::Name(_))
                ) {
                    ids.insert(folder_name.to_owned());
                }
                continue;
            };
            if parts.next().is_none()
                && file.to_str().is_some_and(|n| {
                    matches!(n, "manifest.json" | "styles.json" | "source.json")
                        || n.ends_with(".lua")
                })
            {
                ids.insert(folder_name.to_owned());
            }
        }
    }
    if ids.is_empty() {
        WatchImpact::Ignore
    } else {
        WatchImpact::Plugins(ids)
    }
}
#[cfg(test)]
fn watch_event(roots: &[PathBuf], e: &notify::Event) -> bool {
    !matches!(watch_impact(roots, e), WatchImpact::Ignore)
}
impl App {
    fn lua_safe(&self) -> bool {
        self.ws.extensions.safe || self.platform.host.forced_safe
    }
    pub(in crate::ui) fn lua_frame(&mut self, ctx: &Context) {
        let deadline = Instant::now() + Duration::from_millis(6);
        let safe = self.lua_safe();
        let page = &self.ws.layout.tabs[self.ws.layout.active].page;
        let engine = &mut self.lua;
        let graph_changed = !engine.graph.ptr_eq(&Arc::downgrade(&self.g));
        let selected_changed = engine.selected != self.selected;
        let changed = engine.view != Some(page.view) || engine.page != page.path;
        let searched = engine.query != self.query;
        engine.remote.poll(
            ctx,
            &mut engine.plugins,
            &mut engine.initialized,
            &mut self.ws.extensions,
        );
        if engine.roots.is_empty() {
            engine.roots.push(self.root.join(".viro/plugins"));
            if !cfg!(test) {
                engine.roots.extend(cache::plugins(&self.root))
            }
        }
        let dirty = engine.dirty.load(Ordering::Acquire);
        let elapsed = tick().saturating_sub(dirty);
        let due = dirty != 0
            && elapsed >= 200
            && engine
                .dirty
                .compare_exchange(dirty, 0, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok();
        if dirty != 0 && !due {
            ctx.request_repaint_after(Duration::from_millis(200u64.saturating_sub(elapsed)))
        }
        let missing = engine.watched.len() != engine.roots.len();
        let refresh = !engine.initialized || engine.safe != safe || due;
        if refresh
            || missing
                && engine
                    .last
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            let roots = engine.roots.clone();
            if refresh
                || roots
                    .iter()
                    .any(|r| r.is_dir() != engine.watched.contains(r))
            {
                engine.watch(&roots, ctx);
                engine.scan(&roots, &self.ws.extensions, safe);
            }
            engine.last = Some(Instant::now());
        }
        if engine.watched.len() != engine.roots.len() {
            ctx.request_repaint_after(Duration::from_secs(5))
        }
        let mut effects = Vec::new();
        let view_name = changed.then(|| format!("{:?}", page.view));
        for plugin in engine.plugins.values_mut() {
            if let Err(e) = plugin.pending.flush(&mut plugin.package, Some(ctx)) {
                plugin.error = e.to_string()
            }
            let launched = plugin.start;
            if launched {
                if Instant::now() >= deadline {
                    ctx.request_repaint();
                    continue;
                }
                plugin.launch(
                    Snapshot {
                        root: self.root.clone(),
                        graph: self.g.clone(),
                        active: self.selected,
                    },
                    Some(deadline),
                );
                if plugin.start {
                    ctx.request_repaint();
                }
                engine.theme.set(None);
            }
            let Some(vm) = &plugin.vm else { continue };
            if !launched {
                vm.begin_frame(deadline);
            }
            if launched || graph_changed || selected_changed || changed || searched {
                if graph_changed {
                    vm.update_graph(&self.g)
                }
                let mut h = vm.host.borrow_mut();
                if selected_changed {
                    h.snapshot.active = self.selected
                }
                for (event, fire, value, perm) in [
                    (Event::Graph, launched || graph_changed, "", ""),
                    (
                        Event::View,
                        changed,
                        view_name.as_deref().unwrap_or_default(),
                        "",
                    ),
                    (
                        Event::Note,
                        changed && page.view == View::Note,
                        page.path.as_str(),
                        "vault.read",
                    ),
                    (Event::Search, searched, self.query.as_str(), "search.run"),
                ] {
                    let i = event as usize;
                    if fire && h.events[i].is_some() {
                        plugin.events[i] =
                            Some(if perm.is_empty() || plugin.package.manifest.allows(perm) {
                                value.to_owned()
                            } else {
                                String::new()
                            })
                    }
                }
                drop(h);
                plugin.invalidate();
            }
            while !plugin.actions.is_empty() {
                if plugin.exhausted() {
                    ctx.request_repaint();
                    break;
                }
                if let Some((f, arg)) = plugin.actions.pop_front() {
                    plugin.run(f, arg)
                }
            }
            if plugin.events.iter().any(Option::is_some) {
                for i in 0..4 {
                    if plugin.exhausted() {
                        ctx.request_repaint();
                        break;
                    }
                    let Some(payload) = plugin.events[i].take() else {
                        continue;
                    };
                    if let Some(f) = plugin
                        .vm
                        .as_ref()
                        .and_then(|v| v.host.borrow().events[i].clone())
                    {
                        plugin.run(f, payload)
                    }
                }
            }
            if let Some(vm) = &plugin.vm {
                let mut h = vm.host.borrow_mut();
                effects.append(&mut h.effects);
                if let Err(e) = h.flush(Some(ctx)) {
                    plugin.error = e.to_string()
                }
            } else {
                engine.theme.set(None)
            }
        }
        if graph_changed {
            engine.graph = Arc::downgrade(&self.g)
        }
        engine.selected = self.selected;
        if changed {
            engine.view = Some(page.view);
            engine.page.clone_from(&page.path)
        }
        if searched {
            engine.query.clone_from(&self.query)
        }
        if !safe
            && !matches!(self.ws.view(), View::Extensions | View::Settings)
            && engine.theme.get().is_none()
            && !engine.plugins.is_empty()
        {
            self.plugin_theme(self.base_theme(ctx));
        }
        for effect in effects.into_iter().take(64) {
            match effect {
                Effect::Notify(msg) => self.platform.notify(&msg, false),
                _ if matches!(self.ws.view(), View::Extensions | View::Settings) => continue,
                Effect::Note(path) => {
                    if let Some(i) = self.g.path_id(&path) {
                        self.open_note(i, None, 0)
                    }
                }
                Effect::View(name) => {
                    let view = match name.as_str() {
                        // Retired views stay valid names for older plugins.
                        "home" | "health" => View::Home,
                        "network" | "graph" | "learning" => View::Graph,
                        "library" => View::Library,
                        "collections" | "database" => View::Database,
                        "board" | "canvas" => View::Canvas,

                        _ => {
                            if self.plugin_view(&name).is_some() {
                                if let Some(j) = self.ws.tabs.iter().position(|t| {
                                    t.page.view == View::Plugin && t.page.path == name
                                }) {
                                    self.focus_tab(j)
                                } else {
                                    self.visit(
                                        Place {
                                            view: View::Plugin,
                                            path: name,
                                            ..Default::default()
                                        },
                                        1,
                                    )
                                }
                            }
                            continue;
                        }
                    };
                    self.show_view(view)
                }
            }
        }
    }
    pub(in crate::ui) fn plugin_theme(&self, mut p: Tokens) -> Tokens {
        if !self.lua_safe() && !matches!(self.ws.view(), View::Extensions | View::Settings) {
            if let Some((base, merged)) = self.lua.theme.get() {
                if base == p {
                    return merged;
                }
            }
            let base = p;
            for plugin in self.lua.plugins.values().filter(|p| p.vm.is_some()) {
                plugin.style_rejected.set(
                    !plugin.package.styles.is_empty()
                        && apply(&mut p, &plugin.package.styles).is_err(),
                );
            }
            self.lua.theme.set(Some((base, p)));
        }
        p
    }
    pub(super) fn plugin_rows(&self, rows: &mut Vec<Row>) {
        if self.lua_safe() {
            return;
        }
        let mut taken = self.lua.shortcuts.borrow_mut();
        taken.clear();
        taken.extend(rows.iter().filter_map(|r| commands::chord(&r.shortcut)));

        for (id, p) in &self.lua.plugins {
            if let Some(vm) = &p.vm {
                for (k, c) in &vm.host.borrow().commands {
                    let conflict = c
                        .key
                        .as_ref()
                        .filter(|s| {
                            commands::chord(s).is_some_and(|pair| {
                                self.ws.keys.reserved(pair) || !taken.insert(pair)
                            })
                        })
                        .cloned();
                    rows.push(Row {
                        id: format!("lua:{id}:{k}"),
                        title: c.label.clone(),
                        shortcut: if conflict.is_none() {
                            c.key.clone().unwrap_or_default()
                        } else {
                            String::new()
                        },
                        conflict,
                    });
                }
            }
        }
    }
    pub(super) fn invoke_plugin(&mut self, id: &str) -> bool {
        if self.lua_safe() {
            return false;
        }
        let Some((name, key)) = id.strip_prefix("lua:").and_then(|s| s.split_once(':')) else {
            return false;
        };
        let Some(p) = self.lua.plugins.get_mut(name) else {
            return false;
        };
        let Some(f) =
            p.vm.as_ref()
                .and_then(|vm| vm.host.borrow().commands.get(key).map(|c| c.run.clone()))
        else {
            return false;
        };
        if p.exhausted() {
            if p.actions.len() < 32 {
                p.actions.push_back((f, mlua::Value::Nil))
            }
        } else {
            p.run(f, ());
            if p.vm.is_none() {
                self.lua.theme.set(None)
            }
        }
        true
    }
    pub(super) fn has_plugin_slots(&self, slots: &[Slot]) -> bool {
        !self.lua_safe()
            && self.lua.plugins.values().any(|p| {
                slots
                    .iter()
                    .any(|slot| p.slot_mask & (1 << *slot as u8) != 0)
            })
    }
    pub(super) fn plugin_slot(&mut self, ui: &mut Ui, slot: Slot) {
        if self.lua_safe() {
            return;
        }
        let Some(name) = slot.lua_name() else { return };
        for p in self.lua.plugins.values_mut() {
            if let Some(f) =
                p.vm.as_ref()
                    .and_then(|vm| vm.host.borrow().slots.get(name).cloned())
            {
                p.render(ui, name, f);
                if p.vm.is_none() {
                    self.lua.theme.set(None)
                }
            }
        }
    }
    fn plugin_view(&self, path: &str) -> Option<(String, Function)> {
        if self.lua_safe() {
            return None;
        }
        let (id, key) = path.split_once(':')?;
        self.lua
            .plugins
            .get(id)?
            .vm
            .as_ref()?
            .host
            .borrow()
            .views
            .get(key)
            .cloned()
    }
    pub(in crate::ui) fn plugin_page(&mut self, ui: &mut Ui, path: &str) {
        if let Some((title, f)) = self.plugin_view(path) {
            ScrollArea::vertical().show(ui, |ui| {
                ui.heading(title);
                if let Some(p) = path
                    .split_once(':')
                    .and_then(|(id, _)| self.lua.plugins.get_mut(id))
                {
                    p.render(ui, path, f);
                    if p.vm.is_none() {
                        self.lua.theme.set(None)
                    }
                }
            });
        } else {
            ui.label("This plugin view is unavailable. Check Extensions or safe mode.");
        }
    }
}
