mod author;
mod batch;
pub(super) mod catalog;
pub mod chrome;
mod dashboard;
mod dock;
mod editor;
mod extensions;
mod folio;
mod frontmatter;
mod platform;
mod squircle;
mod storage;
use squircle::*;
mod theme;
#[cfg(test)]
mod verification;
use extensions::Contribution;
use theme::*;
mod components;
use components::*;
mod board;
mod collections;
mod commands;
use commands::Action;
mod explorer;
mod graph_controls;
mod graph_tools;
mod settings;
mod shell;
pub(crate) mod update;
mod workspace;
use workspace::*;
mod canvas;
pub mod gpu;
mod knowledge;
mod panels;
mod reader;
mod refactor;
mod replace;
mod route;
mod search;
use crate::{
    cache,
    graph::{
        filters::{score, Filters},
        Graph, Kind,
    },
    layout::{self, Cmd, Forces, Frame, Saved, Worker},
    watch,
};
use eframe::egui::*;
use std::{path::PathBuf, sync::Arc};
const INDEX_ATTENTION_WARNING: &str =
    "Index needs attention. Choose Retry indexing in the space warning.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CatalogExit {
    Close,
    Restart,
    Switch,
}

#[derive(PartialEq)]
struct SessionMirror {
    sidebar: bool,
    frozen: bool,
    selected: Option<usize>,
    reader_offset: u32,
    reader_mark: Option<usize>,
    reader_source: bool,
    active_tab: usize,
    tab_count: usize,
    section: usize,
    restore_error: bool,
    pins_dirty: bool,
    font_size: u32,
}

pub struct App {
    author: author::Desk,
    batch: Option<batch::Job>,
    rename: Option<refactor::Review>,
    replace: replace::State,
    folio: folio::Folio,
    update: update::Updater,
    knowledge: knowledge::State,
    lua: extensions::lua::Engine,
    platform: platform::Platform,
    pending_root: Option<PathBuf>,
    catalog_exit: Option<CatalogExit>,
    media_epoch: u64,
    session_epoch: u64,
    saved_session_epoch: u64,
    #[cfg(test)]
    session_serializations: usize,
    inspector_docks: bool,
    nav_popup: bool,
    inspector_popup: bool,
    /// Inline property text, kept here so replacing the Reader never drops it.
    property_text: reader::PropertyText,
    category: usize,
    restore_error: bool,
    writer: Option<std::fs::File>,
    storage_error: String,
    save_error: String,
    pins_dirty: bool,
    ws: Workspace,
    prefs: reader::Preferences,
    discovery: search::Discovery,
    graph_runtime: graph_tools::Runtime,
    aux: reader::Reader,
    drawing_other: bool,
    deferred: Option<(usize, Option<usize>, u8)>,
    last_saved: Vec<u8>,
    saved_at: f64,
    follow: bool,
    nav: explorer::Explorer,
    commands: commands::Palette,
    library: collections::Library,
    zen: bool,
    full: bool,
    root: PathBuf,
    feed: watch::Feed,
    g: Arc<Graph>,
    worker: Option<Worker>,
    layout_worker_id: u64,
    layout_requested_seq: u64,
    frame: Frame,
    filters: Filters,
    forces: Forces,
    frozen: bool,
    shown: Vec<bool>,
    dirty: bool,
    query: String,
    hits: Vec<bool>,
    results: search::Results,
    route: route::Route,
    selected: Option<usize>,
    drag: Option<usize>,
    offset: Vec2,
    zoom: f32,
    fit: bool,
    fly: Option<usize>,
    error: String,
    sidebar: bool,
    reader: reader::Reader,
    details_at: f64,
}
fn load_session(
    root: &std::path::Path,
    profile: &cache::Profile,
) -> std::io::Result<(std::fs::File, Option<Vec<u8>>)> {
    let (lock, path) = cache::lease(root, profile)?;
    Ok((lock, read_session(&path)?))
}
fn read_session(path: &std::path::Path) -> std::io::Result<Option<Vec<u8>>> {
    let data = match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    Ok(data)
}
impl App {
    fn batch_dialog(&mut self, ctx: &Context) {
        if self.batch.is_some()
            || self.platform.close_failed
            || self.pending_root.is_some()
            || self.catalog_exit.is_some()
        {
            return;
        }
        if self.author.batch_recovery.is_some() {
            self.replace.close_review();
            self.recovery_dialog(ctx);
        } else if self.replace.open() {
            self.replace_dialog(ctx);
        } else {
            self.rename_dialog(ctx);
        }
    }

    #[cfg(test)]
    pub fn new(root: PathBuf, ctx: &Context) -> Self {
        Self::open(root, ctx, Default::default(), false)
    }
    pub fn open(root: PathBuf, ctx: &Context, profile: cache::Profile, safe: bool) -> Self {
        let update = if cfg!(test) {
            Default::default()
        } else {
            update::Updater::start(ctx)
        };
        Self::open_with(root, ctx, profile, safe, update)
    }
    /// Opens a vault, keeping the update state of the window it replaces.
    fn open_with(
        root: PathBuf,
        ctx: &Context,
        profile: cache::Profile,
        safe: bool,
        mut update: update::Updater,
    ) -> Self {
        update.relaunch_with(&root, profile.name(), safe);
        theme::install(ctx);
        let (writer, last_saved, storage_error) = if cfg!(test) {
            (None, None, String::new())
        } else {
            match load_session(&root, &profile) {
                Ok((lock, bytes)) => (Some(lock), bytes, String::new()),
                Err(e) => {
                    // The OS writer lease protects changes. Concurrent readers can
                    // still load the last atomically committed session.
                    let bytes = cache::workspace(&root, &profile)
                        .and_then(|p| read_session(&p).ok().flatten());
                    (None, bytes, e.to_string())
                }
            }
        };
        let parsed = last_saved
            .as_deref()
            .map(Workspace::decode_repaired)
            .transpose();
        let restore_error = parsed.is_err();
        let last_saved = last_saved.unwrap_or_default();
        let (mut ws, repaired) = parsed.unwrap_or_default().unwrap_or_default();
        if last_saved.is_empty() && !cfg!(test) {
            ws.tabs[0].page.view = View::Library;
            ws.section = 0;
            ws.right = false;
        }
        let knowledge =
            knowledge::State::start(&root, writer.is_some() && last_saved.is_empty() && !safe);
        let mut platform = platform::Platform::new(&ws.extensions, profile, safe);
        if !repaired.is_empty() {
            platform.notify(
                &format!(
                    "Reset settings this version can't use: {}",
                    repaired.join(", ")
                ),
                true,
            );
        }
        if !cfg!(test) {
            platform.catalog = catalog::Editor::open(&root, writer.is_some() && !restore_error);
        }
        if let Some(layout) = ws
            .startup_layout
            .as_ref()
            .and_then(|key| ws.layouts.get(key))
            .cloned()
        {
            ws.previous_session = Some(std::mem::replace(&mut ws.layout, layout));
        }
        ws.fix();
        if ws.start_home && ws.view() != View::Home {
            let j = ws
                .tabs
                .iter()
                .position(|t| t.page.view == View::Home)
                .unwrap_or_else(|| {
                    ws.tabs.push(Tab {
                        page: Place {
                            view: View::Home,
                            ..Default::default()
                        },
                        ..Default::default()
                    });
                    ws.tabs.len() - 1
                });
            ws.focus(j);
            ws.section = 11;
        }
        ctx.set_zoom_factor(ws.scale.unwrap_or(1.).clamp(0.75, 2.));
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = ws.delay.unwrap_or(0.15);
            if ws.reduced_motion {
                s.animation_time = 0.;
            }
        });
        Self {
            knowledge,
            author: author::Desk::open(&root, writer.is_some() && !restore_error),
            batch: None,
            rename: None,
            replace: Default::default(),
            folio: Default::default(),
            update,
            lua: Default::default(),
            platform,
            pending_root: None,
            catalog_exit: None,
            media_epoch: 0,
            session_epoch: 1,
            saved_session_epoch: 0,
            #[cfg(test)]
            session_serializations: 0,
            inspector_docks: true,
            nav_popup: false,
            inspector_popup: false,
            property_text: Default::default(),
            category: 0,
            restore_error,
            writer,
            storage_error,
            save_error: String::new(),
            pins_dirty: false,
            feed: if cfg!(test) {
                watch::Feed::default()
            } else {
                watch::start(root.clone(), ctx.clone())
            },
            root,
            g: Default::default(),
            worker: None,
            layout_worker_id: 0,
            layout_requested_seq: 0,
            frame: Frame::default(),
            filters: ws.filters.clone(),
            forces: ws.forces,
            frozen: ws.frozen,
            shown: vec![],
            dirty: true,
            query: String::new(),
            hits: vec![],
            results: Default::default(),
            route: Default::default(),
            selected: None,
            drag: None,
            offset: Vec2::ZERO,
            zoom: 1.,
            fit: true,
            fly: None,
            error: String::new(),
            sidebar: ws.left,
            prefs: ws.prefs.clone(),
            ws,
            discovery: Default::default(),
            graph_runtime: Default::default(),
            aux: Default::default(),
            drawing_other: false,
            deferred: None,
            last_saved,
            saved_at: 0.,
            follow: false,
            nav: Default::default(),
            commands: Default::default(),
            library: Default::default(),
            zen: false,
            full: false,
            details_at: 0.,
            reader: Default::default(),
        }
    }
    pub(super) fn mark_session_dirty(&mut self) {
        self.session_epoch = self.session_epoch.wrapping_add(1);
    }
    fn session_mirror(&self) -> SessionMirror {
        SessionMirror {
            sidebar: self.sidebar,
            frozen: self.frozen,
            selected: self.selected,
            reader_offset: self.reader.offset.to_bits(),
            reader_mark: self.reader.mark,
            reader_source: self.reader.source,
            active_tab: self.ws.active,
            tab_count: self.ws.tabs.len(),
            section: self.ws.section,
            restore_error: self.restore_error,
            pins_dirty: self.pins_dirty,
            font_size: self.prefs.size.to_bits(),
        }
    }
    pub(super) fn invalidate_media(&mut self, ctx: &Context) {
        self.media_epoch = self.media_epoch.wrapping_add(1);
        reader::invalidate_media(ctx);
    }
    pub(super) fn repair_workspace(&mut self) {
        self.recover_workspace();
        if self.restore_error {
            return;
        }
        self.mark_session_dirty();
        if let Err(err) = self.save_session() {
            self.restore_error = true;
            self.platform.backup_error = format!("Reset failed · {err}");
            return;
        }
        self.save_error.clear();
        if self.writer.is_some() && !self.author.is_open() {
            self.author.reopen(&self.root);
            if !self.author.warning().is_empty() {
                self.platform.warning(self.author.warning());
            }
        }
    }
    fn saved(&self) -> Saved {
        self.g
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind != Kind::Ghost)
            .map(|(i, n)| (n.path.clone(), (self.frame.pos[i], self.frame.pinned[i])))
            .collect()
    }
    fn pin(&mut self, i: usize, point: Option<Vec2>) {
        self.pins_dirty = true;
        self.mark_session_dirty();
        self.frame.pinned[i] = point.is_some();
        if let Some(p) = point {
            self.frame.pos[i] = p;
        }
        self.send(Cmd::Pin(i, point));
    }
    fn send(&mut self, c: Cmd) {
        if let Some(w) = &self.worker {
            let is_barrier = matches!(c, Cmd::Pin(..) | Cmd::Reset);
            let seq = w.send_seq(c);
            if is_barrier {
                self.layout_requested_seq = seq;
            }
        }
    }
    fn select(&mut self, id: Option<usize>, fly: bool) {
        self.mark_session_dirty();
        if self.route.start.is_some() && id.is_none_or(|i| !self.route.contains(i)) {
            self.route = Default::default();
        }
        if id != self.selected {
            self.reader.doc = None;
            self.reader.mark = None;
            self.reader.scroll = false;
            self.reader.links = false;
            self.reader.source = false;
        }
        if id.is_none() {
            self.reader = Default::default()
        } else if id.is_some_and(|j| self.g.nodes[j].kind != Kind::Note) {
            self.reader.expanded = false
        }
        self.selected = id;
        self.dirty = true;
        if id.is_none() {
            self.filters.local = false
        }
        self.fly = None;
        self.details_at = 0.;
        if fly {
            self.fit = false;
            self.fly = id
        }
    }
    fn sync(&mut self) {
        if self.dirty {
            self.shown = self.filters.visible(&self.g, self.selected);
            // Local focus is only a view. Leave the global coordinates intact.
            self.send(Cmd::Visible(if self.filters.local {
                self.filters.visible(&self.g, None)
            } else {
                self.shown.clone()
            }));
            self.route.refresh(&self.g, &self.shown);
            self.search();
            self.dirty = false
        }
    }
    fn load(&mut self, ctx: &Context) {
        if let Some(update) = self.feed.take() {
            let was_rebuilding = self.platform.rebuilding;
            self.platform.rebuilding = false;
            let error_changed = update.error != self.error;
            let uncertain_media = was_rebuilding
                || (error_changed && (!update.error.is_empty() || !self.error.is_empty()));
            if self.worker.is_some() && !update.error.is_empty() && error_changed {
                self.platform.warning(INDEX_ATTENTION_WARNING);
            }
            self.error = update.error;
            if update.graph.is_some() || error_changed {
                self.knowledge.invalidate(self.error.is_empty());
            }
            if update.media_changed || uncertain_media {
                self.invalidate_media(ctx);
            }
            if let Some(g) = update.graph {
                let old = if self.worker.is_some() {
                    self.saved()
                } else {
                    cache::read(&self.root, &self.platform.profile).unwrap_or_default()
                };
                if self.worker.is_some() {
                    self.capture()
                }
                self.selected = self.selected.and_then(|i| g.path_id(&self.g.nodes[i].path));
                if self.selected.is_none() {
                    self.filters.local = false
                }
                self.fly = None;
                self.drag = None;
                self.reader.doc = None;
                self.reader.mark = None;
                self.reader.scroll = false;
                if !self.selected.is_some_and(|i| g.nodes[i].kind == Kind::Note) {
                    self.reader = Default::default()
                }
                self.route.rebind(&self.g, &g);

                self.platform.readers = Default::default();
                self.graph_runtime.selection.clear();
                self.graph_runtime.history.clear();
                self.graph_runtime.isolate = false;
                self.platform.theme.observe_graph(&g);
                self.author.index_changed(&g);
                let old_g = std::mem::replace(&mut self.g, g);
                self.nav.rebind(&old_g, &self.g);
                self.library = Default::default();
                let section = self.ws.section;
                self.bind();
                if self.worker.is_some() || (1..=3).contains(&section) {
                    self.ws.section = section;
                }
                let (w, f) =
                    layout::spawn(self.g.clone(), old, ctx.clone(), self.forces, self.frozen);
                self.layout_worker_id = w.worker_id();
                self.layout_requested_seq = 0;
                self.worker = Some(w);
                self.frame = f;
                self.dirty = true;
            }
        }
        if let Some(w) = &self.worker {
            if let Some(vf) = w.take_versioned(self.layout_requested_seq) {
                if vf.is_current(self.layout_worker_id, self.layout_requested_seq) {
                    self.frame = vf.frame;
                }
            }
        }
        self.sync();
    }
    /// Settle the inline field before the desk checkpoints its drafts. A
    /// conflict needs a decision, so cancel any queued switch as well.
    fn drafts_ready_to_leave(&mut self, ctx: &Context) -> bool {
        if !self.property_text_ready_to_leave() {
            self.pending_root = None;
            self.platform.pending_profile = None;
            return false;
        }
        self.author.ready_to_leave(ctx)
    }
    fn handle_close_request(&mut self, ctx: &Context) {
        let restarting = update::RESTART
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let author_ready = self.drafts_ready_to_leave(ctx);
        let updater_ready = self.update.ready_to_close(ctx);
        if !author_ready || !updater_ready {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        } else if self.platform.catalog.dirty() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.catalog_exit = Some(if restarting {
                CatalogExit::Restart
            } else {
                CatalogExit::Close
            });
        } else if let Err(reason) = self.checkpoint_forced() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.save_error = reason;
            self.platform.close_failed = true;
        }
    }
    fn catalog_exit_decision(&mut self, ctx: &Context, exit: CatalogExit, choice: u8) -> bool {
        match choice {
            0 => match self.platform.catalog.save() {
                Ok(()) => {
                    self.catalog_exit = None;
                    match exit {
                        CatalogExit::Switch => return true,
                        CatalogExit::Close | CatalogExit::Restart => {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                }
                Err(e) => self.platform.notify(e, true),
            },
            1 => {
                self.platform.catalog.discard();
                self.catalog_exit = None;
                match exit {
                    CatalogExit::Switch => return true,
                    CatalogExit::Close | CatalogExit::Restart => {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
            _ => {
                self.catalog_exit = None;
                match exit {
                    CatalogExit::Switch => {
                        self.pending_root = None;
                        self.platform.pending_profile = None;
                    }
                    CatalogExit::Close | CatalogExit::Restart => {
                        *update::RESTART.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    }
                }
            }
        }
        false
    }
    /// Completes a confirmed switch. The destination is resolved again here,
    /// after any confirmation wait and before anything is released, so a
    /// folder that vanished meanwhile leaves the current session intact.
    fn finish_switch(&mut self, ctx: &Context) {
        let Some(root) = self.pending_root.take() else {
            return;
        };
        let profile = self
            .platform
            .pending_profile
            .take()
            .unwrap_or_else(|| self.platform.profile.clone());
        let Some(target) = root.canonicalize().ok().filter(|p| p.is_dir()) else {
            self.platform
                .warning("The destination folder is no longer available. Stayed in this space.");
            return;
        };
        if self.writer.is_none()
            || profile != self.platform.profile
            || self.root.canonicalize().ok().as_ref() != Some(&target)
        {
            if let Err(e) = self.checkpoint_forced() {
                self.save_error = e
            } else {
                self.invalidate_media(ctx);
                ctx.memory_mut(|m| m.data.clear());
                self.author.release();
                // Keep the update state across vault and profile switches.
                let update = std::mem::take(&mut self.update);
                let safe = self.platform.host.forced_safe;
                *self = Self::open_with(root, ctx, profile, safe, update);
            }
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        if self.writer.is_some() && !self.restore_error {
            if self.save_session().is_err() {
                eprintln!("Viro could not save the layout");
            }
            if self.worker.is_some()
                && cache::save(&self.root, &self.platform.profile, self.saved()).is_err()
            {
                eprintln!("Viro could not save network positions");
            }
        }
    }
}
impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        // The window is transparent outside the squircle `chrome::ground` paints.
        [0.; 4]
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        // Keep editing, workspace switches and partial watcher snapshots out
        // of the session until all writes (or rollback) have finished.
        if self.batch_frame(ctx) {
            return;
        }
        let had_input = ctx.input(|i| {
            !i.events.is_empty()
                || i.pointer.any_down()
                || i.pointer.any_pressed()
                || i.pointer.any_released()
                || i.raw_scroll_delta != Vec2::ZERO
                || i.smooth_scroll_delta != Vec2::ZERO
        });
        let before_mirror = self.session_mirror();
        self.tick_author(ctx);
        self.update.tick(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            self.handle_close_request(ctx);
        }
        // Close/switch dialogs precede the regular frame's appearance scope.
        let dialog_theme = (self.platform.close_failed
            || self.pending_root.is_some()
            || self.catalog_exit.is_some())
        .then(|| {
            let mut p = self.plugin_theme(self.base_theme(ctx));
            p.font_delta = self.ws.layout.appearance.font_size;
            theme::scope(p)
        });
        if self.platform.close_failed {
            ui_modal(
                ctx,
                Id::new("failed-close"),
                "Changes could not be saved",
                500.,
                |ui| {
                    ui.colored_label(tokens().warning, &self.save_error);
                    ui.label("The previous layout is intact. Check storage before retrying.");
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), CONTROL_MD),
                        Layout::right_to_left(Align::Center).with_main_wrap(true),
                        |ui| {
                            if ui_button(ui, "Keep working", ButtonVariant::Secondary).clicked() {
                                self.platform.close_failed = false;
                                *update::RESTART.lock().unwrap_or_else(|e| e.into_inner()) = None;
                            }
                            if ui_button(ui, "Retry and close", ButtonVariant::Primary).clicked() {
                                self.platform.close_failed = false;
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                            if ui_button(ui, "Discard and close", ButtonVariant::Danger).clicked() {
                                self.writer = None;
                                self.platform.close_failed = false;
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        },
                    );
                },
            );
        }
        let mut switch_ready = self.pending_root.is_some() && self.drafts_ready_to_leave(ctx);
        if self.author.cancel_switch {
            self.pending_root = None;
            self.platform.pending_profile = None;
            self.author.cancel_switch = false;
            if self.catalog_exit == Some(CatalogExit::Switch) {
                self.catalog_exit = None;
            }
            switch_ready = false;
        }
        if switch_ready && self.platform.catalog.dirty() {
            switch_ready = false;
            self.catalog_exit = Some(CatalogExit::Switch);
        }
        if !self.platform.catalog.dirty()
            || (self.catalog_exit == Some(CatalogExit::Switch) && self.pending_root.is_none())
        {
            self.catalog_exit = None;
        }
        if let Some(exit) = self.catalog_exit {
            let (prompt, save_label) = match exit {
                CatalogExit::Close => (
                    "Closing Viro will discard unsaved catalog edits.",
                    "Save and close",
                ),
                CatalogExit::Restart => (
                    "Restarting Viro will discard unsaved catalog edits.",
                    "Save and restart",
                ),
                CatalogExit::Switch => (
                    "Switching spaces will discard unsaved catalog edits.",
                    "Save and continue",
                ),
            };
            let mut decision = None;
            let confirm = ui_modal(
                ctx,
                Id::new("catalog-switch"),
                "Save changes to the space catalog?",
                440.,
                |ui| {
                    ui.label(prompt);
                    if let Some(error) = self.platform.catalog.error() {
                        ui.colored_label(tokens().warning, error);
                    }
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), CONTROL_MD),
                        Layout::right_to_left(Align::Center).with_main_wrap(true),
                        |ui| {
                            if ui_button(ui, save_label, ButtonVariant::Primary).clicked() {
                                decision = Some(0u8);
                            }
                            if ui_button(ui, "Discard edits", ButtonVariant::Danger).clicked() {
                                decision = Some(1u8);
                            }
                            if ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked() {
                                decision = Some(2u8);
                            }
                        },
                    );
                },
            );
            if decision.is_none() && confirm.should_close() {
                decision = Some(2u8);
            }
            if let Some(choice) = decision {
                switch_ready |= self.catalog_exit_decision(ctx, exit, choice);
            }
        }
        drop(dialog_theme);
        if switch_ready {
            self.finish_switch(ctx);
        }
        self.load(ctx);
        self.lua_frame(ctx);
        let _scope = self.apply_appearance(ctx);
        chrome::ground(ctx);
        self.extension_frame(ctx);
        if self.platform.host.tick(ctx) {
            self.platform.notify("Focus session complete", false);
        }
        self.platform.overlays(ctx, &self.ws);
        self.update.bar(ctx);
        self.knowledge.frame(
            ctx,
            &self.root,
            &self.g,
            self.worker.is_some() && self.error.is_empty(),
        );
        self.poll_search(ctx);
        self.poll_records_export(ctx);
        if self.route.poll(ctx) {
            self.fit = true;
        }
        if !self.platform.close_failed
            && self.pending_root.is_none()
            && self.catalog_exit.is_none()
            && !self.platform.confirm_reload
            && !self.author.modal()
            && self.rename.is_none()
            && !self.replace.open()
            && !reader::viewer(ctx)
        {
            self.shortcuts(ctx);
        }
        self.draft_strip(ctx);
        self.property_recovery(ctx);
        let search_displayed = self.panels(ctx);
        self.sync();
        if !search_displayed {
            chrome::main_pane(ctx, |ui| self.desktop(ui));
        }
        self.settle_property_text(ctx);
        chrome::caption(ctx);
        self.palette(ctx);
        self.author_dialogs(ctx);
        self.batch_dialog(ctx);
        chrome::resize_edges(ctx);
        chrome::outline(ctx);
        if had_input || self.session_mirror() != before_mirror {
            self.mark_session_dirty();
        }
        let now = ctx.input(|i| i.time);
        if !self.platform.close_failed && now - self.saved_at > 5. {
            self.saved_at = now;
            self.save_error = self.checkpoint().err().unwrap_or_default();
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(5));
    }
}
fn egui_frame(fill: Color32, margin: i8) -> eframe::egui::Frame {
    eframe::egui::Frame::NONE.fill(fill).inner_margin(margin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{File, Info};
    #[test]
    fn search_enter_flies_to_best_title() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures"), &ctx);
        let files = ["A/Longer home.md", "B/Home.md"]
            .into_iter()
            .map(|path| {
                (
                    path.into(),
                    File {
                        stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                        data: Some((Info::default(), vec![])),
                    },
                )
            })
            .collect();
        app.g = Arc::new(Graph::build(&files));
        app.frame.pinned = vec![false; app.g.nodes.len()];
        app.frame.pos = vec![Vec2::ZERO; app.g.nodes.len()];
        app.sync();
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut step = |events, modifiers| {
            let input = RawInput {
                events,
                modifiers,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                app.shortcuts(ctx);
                app.panels(ctx);
            });
        };
        // A fast shortcut can release Ctrl in the same frame as the key event.
        step(vec![key(Key::K, Modifiers::COMMAND)], Modifiers::NONE);
        step(vec![Event::Text("hme".into())], Modifiers::NONE);
        step(vec![key(Key::Enter, Modifiers::NONE)], Modifiers::NONE);
        assert_eq!(app.selected, Some(1));
        assert_eq!(app.fly, Some(1));
    }
}
#[cfg(test)]
mod interaction_tests {
    use super::*;
    #[test]
    fn responsive_panels_and_shortcuts() {
        let ctx = Context::default();
        let mut app = App::new("tests/fixtures/responsive".into(), &ctx);
        app.g = Arc::new(Graph::build(
            &[(
                "Page.md".into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan("# Page\n\nSome text.")),
                },
            )]
            .into_iter()
            .collect(),
        ));
        app.nav.index(&app.g);
        let (worker, frame) = layout::spawn(
            app.g.clone(),
            Default::default(),
            ctx.clone(),
            app.forces,
            true,
        );
        app.worker = Some(worker);
        app.frame = frame;
        app.open_note(0, None, 0);
        app.sync();
        for (w, h) in [
            (1280, 720),
            (1366, 768),
            (1600, 900),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
        ] {
            for scale in [0.75, 1., 1.25, 1.5, 1.75, 2.] {
                ctx.set_pixels_per_point(scale);
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        vec2(w as f32, h as f32) / scale,
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    assert!(!app.panels(ctx));
                    let area = ctx.available_rect();
                    assert!(area.width() > 450., "{w} at {scale}: {area:?}");
                    assert!(area.height() > 300.);
                    CentralPanel::default().show(ctx, |ui| app.desktop(ui));
                    assert!(app.reader.doc.is_some());
                    assert!((ctx.pixels_per_point() - scale).abs() < 0.01);
                });
            }
        }
        app.execute(Action::Sidebar, &ctx);
        assert!(!app.sidebar);
        app.execute(Action::SplitVertical, &ctx);
        assert!(app.ws.other.is_some() && !app.ws.horizontal);
        app.execute(Action::SplitHorizontal, &ctx);
        assert!(app.ws.other.is_some() && app.ws.horizontal);
        app.execute(Action::Merge, &ctx);
        assert!(app.ws.other.is_none());
    }
    #[test]
    fn only_not_found_creates_a_fresh_workspace() {
        let temp = crate::fixture::Fixture::new();
        assert!(read_session(&temp.0).is_err());
        let file = temp.0.join("workspace.json");
        assert!(read_session(&file).unwrap().is_none());
        for bytes in ["", "{", "{}"] {
            std::fs::write(&file, bytes).unwrap();
            let actual = read_session(&file).unwrap().unwrap();
            assert_eq!(
                serde_json::from_slice::<Workspace>(&actual).is_ok(),
                bytes == "{}"
            );
            assert_eq!(actual, bytes.as_bytes());
        }
    }
    #[test]
    fn home_extensions_settings_and_palette_render_with_zoom_and_empty_data() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        for (width, height, scale) in [(1280., 720., 2.), (1360., 870., 1.), (3840., 2160., 0.75)] {
            ctx.set_pixels_per_point(scale);
            for view in [View::Home, View::Extensions, View::Settings] {
                app.show_view(view);
                let last = if view == View::Settings {
                    settings::VAULT
                } else {
                    0
                };
                for category in 0..=last {
                    app.category = category;
                    let output = ctx.run(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                vec2(width, height) / scale,
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            let _paint = app.apply_appearance(ctx);
                            app.panels(ctx);
                            CentralPanel::default().show(ctx, |ui| app.desktop(ui));
                        },
                    );
                    assert!(!output.shapes.is_empty());
                }
            }
            app.execute(Action::Palette, &ctx);
            let output = ctx.run(RawInput::default(), |ctx| app.palette(ctx));
            assert!(!output.shapes.is_empty());
            app.commands = Default::default();
        }
    }
    #[test]
    fn palette_blocks_search_shortcut() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.execute(Action::Palette, &ctx);
        let original = app.ws.section;
        let _ = ctx.run(
            RawInput {
                events: vec![Event::Key {
                    key: Key::K,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.panels(ctx);
                assert_eq!(app.ws.section, original);
            },
        );
    }
    #[test]
    fn keyboard_can_follow_inline_links_with_pointer_parked() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let files = [
            ("A.md", "[[B]] and [[C]]"),
            ("B.md", "Second"),
            ("C.md", "Third"),
        ]
        .into_iter()
        .map(|(path, source)| {
            (
                path.into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan(source)),
                },
            )
        })
        .collect();
        app.g = Arc::new(Graph::build(&files));
        app.open_note(0, None, 0);
        for key in [
            None,
            Some(Key::Tab),
            Some(Key::Enter),
            Some(Key::Tab),
            Some(Key::Enter),
        ] {
            let mut events = vec![Event::PointerMoved(pos2(600., 400.))];
            if let Some(key) = key {
                for pressed in [true, false] {
                    events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.shortcuts(ctx);
                    CentralPanel::default().show(ctx, |ui| app.read_note(ui, 0));
                },
            );
            if app.selected == Some(1) {
                break;
            }
        }
        assert_eq!(app.selected, Some(1));
    }
    #[test]
    fn reader_click_and_history() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/reader-click"), &ctx);
        let files = [("A.md", "[[B|Open this note]]"), ("B.md", "Body")]
            .into_iter()
            .map(|(p, s)| {
                (
                    p.into(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(s)),
                    },
                )
            })
            .collect();
        app.g = Arc::new(Graph::build(&files));
        app.open_note(0, None, 0);
        app.reader.offset = 177.;
        let pos = pos2(25., 18.);
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| app.read_note(ui, 0));
                },
            );
        }
        assert_eq!(app.selected, Some(1));
        app.travel(false);
        assert_eq!(app.selected, Some(0));
        assert_eq!(app.reader.offset, 177.);
        app.travel(true);
        assert_eq!(app.selected, Some(1));
    }

    #[test]
    fn b7_media_invalidates_on_rebuild_and_uncertainty_not_markdown_save() {
        let fixture = crate::fixture::Fixture::new();
        let ctx = Context::default();
        let mut app = App::new(fixture.0.clone(), &ctx);
        let (worker, frame) = layout::spawn(
            app.g.clone(),
            Default::default(),
            ctx.clone(),
            app.forces,
            true,
        );
        app.worker = Some(worker);
        app.frame = frame;
        let initial_epoch = app.media_epoch;

        // Explicit Rebuild immediately invalidates media and starts rebuilding.
        app.execute(Action::Rebuild, &ctx);
        assert_eq!(app.media_epoch, initial_epoch + 1);
        assert!(app.platform.rebuilding);

        // Wait for the rebuild's first update to arrive and verify completion invalidates media.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.platform.rebuilding {
            app.load(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let epoch_after_rebuild = app.media_epoch;
        assert!(epoch_after_rebuild >= initial_epoch + 2);

        // Normal Markdown-only save must NOT invalidate media.
        let note = fixture.0.join("Note.md");
        std::fs::write(&note, "# Hello").unwrap();
        let _ = app.feed.written(note);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.g.notes == 0 {
            app.load(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.media_epoch, epoch_after_rebuild);
        assert!(INDEX_ATTENTION_WARNING.contains("Retry indexing"));
        assert!(!INDEX_ATTENTION_WARNING.contains("status bar"));
    }

    #[test]
    fn b10_idle_checkpoint_skips_serialization_until_mutation_or_pin() {
        let fixture = crate::fixture::Fixture::new();
        let ctx = Context::default();
        let mut app = App::new(fixture.0.clone(), &ctx);
        let (lock, ws_path) = cache::lease(&app.root, &app.platform.profile).unwrap();
        app.writer = Some(lock);

        // First checkpoint serializes once.
        app.checkpoint().unwrap();
        assert_eq!(app.session_serializations, 1);

        // Repeated idle checkpoints skip redundant serialization.
        app.checkpoint().unwrap();
        app.checkpoint().unwrap();
        assert_eq!(app.session_serializations, 1);

        // Real state mutation bumps epoch and triggers serialization.
        app.execute(Action::Sidebar, &ctx);
        app.checkpoint().unwrap();
        assert_eq!(app.session_serializations, 2);

        // Subsequent idle checkpoint skips again.
        app.checkpoint().unwrap();
        assert_eq!(app.session_serializations, 2);

        // Forced checkpoint (exit path) always serializes even without epoch bump.
        app.checkpoint_forced().unwrap();
        assert_eq!(app.session_serializations, 3);

        app.writer = None;
        let _ = std::fs::remove_file(&ws_path);
        let _ = std::fs::remove_file(ws_path.with_extension("lock"));
    }

    #[test]
    fn f5_catalog_gate_protects_close_restart_and_switch_paths() {
        let fixture = crate::fixture::Fixture::new();
        let catalog_file = fixture.0.join("catalog.json");
        let ctx = Context::default();
        let mut app = App::new(fixture.0.clone(), &ctx);
        app.platform.catalog = catalog::Editor::open_at_for_test(catalog_file.clone(), &fixture.0);
        assert!(app.platform.catalog.dirty());

        // Window Close with dirty catalog sets CatalogExit::Close.
        *update::RESTART.lock().unwrap_or_else(|e| e.into_inner()) = None;
        app.handle_close_request(&ctx);
        assert_eq!(app.catalog_exit, Some(CatalogExit::Close));

        // Cancel clears catalog_exit without discarding edits.
        assert!(!app.catalog_exit_decision(&ctx, CatalogExit::Close, 2));
        assert_eq!(app.catalog_exit, None);
        assert!(app.platform.catalog.dirty());

        // Update Restart with dirty catalog sets CatalogExit::Restart and Cancel clears RESTART.
        *update::RESTART.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((PathBuf::from("viro.exe"), vec![]));
        app.handle_close_request(&ctx);
        assert_eq!(app.catalog_exit, Some(CatalogExit::Restart));
        assert!(!app.catalog_exit_decision(&ctx, CatalogExit::Restart, 2));
        assert!(update::RESTART
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none());

        // Save persists the catalog and clears dirty state on Close/Restart.
        app.handle_close_request(&ctx);
        assert_eq!(app.catalog_exit, Some(CatalogExit::Close));
        assert!(!app.catalog_exit_decision(&ctx, CatalogExit::Close, 0));
        assert!(!app.platform.catalog.dirty());
        assert_eq!(app.catalog_exit, None);
        assert!(catalog_file.exists());

        // Space Switch with Discard clears dirty state and allows switch to proceed.
        app.platform.catalog = catalog::Editor::open_at_for_test(catalog_file, &fixture.0);
        assert!(app.platform.catalog.dirty());
        app.pending_root = Some(fixture.0.clone());
        app.catalog_exit = Some(CatalogExit::Switch);
        assert!(app.catalog_exit_decision(&ctx, CatalogExit::Switch, 1));
        assert!(!app.platform.catalog.dirty());
        assert_eq!(app.catalog_exit, None);
    }

    #[test]
    fn switch_aborts_when_the_destination_vanishes_during_confirmation() {
        let fixture = crate::fixture::Fixture::new();
        let here = fixture.0.join("here");
        let there = fixture.0.join("there");
        std::fs::create_dir(&here).unwrap();
        std::fs::create_dir(&there).unwrap();
        let ctx = Context::default();
        let mut app = App::new(here.clone(), &ctx);
        app.platform.catalog =
            catalog::Editor::open_at_for_test(fixture.0.join("catalog.json"), &here);
        assert!(app.platform.catalog.dirty());
        app.pending_root = Some(there.canonicalize().unwrap());
        app.platform.pending_profile = Some("Study".parse().unwrap());
        app.catalog_exit = Some(CatalogExit::Switch);
        // The folder disappears while the catalog prompt waits.
        std::fs::remove_dir(&there).unwrap();
        assert!(app.catalog_exit_decision(&ctx, CatalogExit::Switch, 1));
        let (root, profile) = (app.root.clone(), app.platform.profile.clone());
        app.finish_switch(&ctx);
        assert_eq!(app.root, root, "current session kept");
        assert_eq!(app.platform.profile, profile);
        assert!(app.pending_root.is_none());
        assert!(app.platform.pending_profile.is_none());
    }

    #[test]
    fn f6_workspace_repair_reopens_author_only_with_writer_lease() {
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.0.join("space");
        std::fs::create_dir(&root).unwrap();
        let ctx = Context::default();
        let mut app = App::new(root.clone(), &ctx);
        app.restore_error = true;
        app.last_saved = b"{corrupt".to_vec();
        assert!(!app.author.is_open());

        // Without writer lease, repair_workspace does not reopen authoring.
        app.writer = None;
        app.repair_workspace();
        assert!(!app.restore_error);
        assert!(!app.author.is_open());

        // With writer lease, repair_workspace backs up, persists repaired session, and reopens author.
        let (lock, ws_path) = cache::lease(&app.root, &app.platform.profile).unwrap();
        app.writer = Some(lock);
        app.restore_error = true;
        app.last_saved = b"{corrupt".to_vec();
        app.repair_workspace();
        assert!(!app.restore_error);
        assert!(app.save_error.is_empty());
        assert!(app.author.is_open());

        // Author reopen failure surfaces a clear warning without panicking.
        app.author.release();
        app.author
            .reopen_from(Err(std::io::Error::other("simulated lock held")));
        assert!(!app.author.is_open());
        assert!(app.author.warning().contains("simulated lock held"));

        app.writer = None;
        let _ = std::fs::remove_file(&ws_path);
        let _ = std::fs::remove_file(ws_path.with_extension("lock"));
        if let Some(parent) = ws_path.parent() {
            if let Ok(entries) = std::fs::read_dir(parent) {
                let stem = ws_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str() {
                        if !stem.is_empty() && name.starts_with(stem) && name.ends_with(".bak") {
                            let _ = std::fs::remove_file(entry.path());
                        }
                    }
                }
            }
        }
    }
}
