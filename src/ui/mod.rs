mod author;
pub(super) mod catalog;
pub mod chrome;
mod dashboard;
mod dock;
mod editor;
mod extensions;
mod folio;
mod platform;
mod storage;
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
mod panels;
mod reader;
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
pub struct App {
    author: author::Desk,
    folio: folio::Folio,
    update: update::Updater,
    lua: extensions::lua::Engine,
    platform: platform::Platform,
    pending_root: Option<PathBuf>,
    inspector_docks: bool,
    nav_popup: bool,
    inspector_popup: bool,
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
            author: author::Desk::open(&root, writer.is_some() && !restore_error),
            folio: Default::default(),
            update,
            lua: Default::default(),
            platform,
            pending_root: None,
            inspector_docks: true,
            nav_popup: false,
            inspector_popup: false,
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
            frame: Frame {
                pos: vec![],
                pinned: vec![],
                active: false,
            },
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
        self.frame.pinned[i] = point.is_some();
        if let Some(p) = point {
            self.frame.pos[i] = p;
        }
        self.send(Cmd::Pin(i, point));
    }
    fn send(&self, c: Cmd) {
        if let Some(w) = &self.worker {
            w.send(c);
        }
    }
    fn select(&mut self, id: Option<usize>, fly: bool) {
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
            self.platform.rebuilding = false;
            if self.worker.is_some() && !update.error.is_empty() && update.error != self.error {
                self.platform
                    .warning("Index needs attention. See the status bar for recovery.");
            }
            self.error = update.error;
            if update.media_changed {
                reader::invalidate_media(ctx);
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
                self.g = g;
                self.nav = Default::default();
                self.nav.index(&self.g);
                self.library = Default::default();
                let section = self.ws.section;
                self.bind();
                if self.worker.is_some() || (1..=3).contains(&section) {
                    self.ws.section = section;
                }
                let (w, f) =
                    layout::spawn(self.g.clone(), old, ctx.clone(), self.forces, self.frozen);
                self.worker = Some(w);
                self.frame = f;
                self.dirty = true;
            }
        }
        if let Some(w) = &self.worker {
            if let Some(f) = w.frame.lock().unwrap().take() {
                self.frame = f
            }
        }
        self.sync();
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
    fn clear_color(&self, visuals: &Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.author
            .tick(ctx, &mut self.feed, &self.root, &self.ws.tabs);
        if ctx.input(|i| i.viewport().close_requested()) && !self.author.ready_to_leave(ctx) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        } else if ctx.input(|i| i.viewport().close_requested()) {
            if let Err(reason) = self.checkpoint() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.save_error = reason;
                self.platform.close_failed = true;
            }
        }
        if self.platform.close_failed {
            Modal::new(Id::new("failed-close")).show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 48.).clamp(200., 440.));
                ui.heading("Changes could not be saved");
                ui.colored_label(tokens().warning, &self.save_error);
                ui.label("The previous layout is intact. Check storage before retrying.");
                if ui.button("Keep working").clicked() {
                    self.platform.close_failed = false;
                    *update::RESTART.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
                if ui.button("Retry and close").clicked() {
                    self.platform.close_failed = false;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.button("Discard unsaved changes and close").clicked() {
                    self.writer = None;
                    self.platform.close_failed = false;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
        }
        let mut switch_ready = self.pending_root.is_some() && self.author.ready_to_leave(ctx);
        if self.author.cancel_switch {
            self.pending_root = None;
            self.platform.pending_profile = None;
            self.author.cancel_switch = false;
            switch_ready = false;
        }
        if switch_ready && self.platform.catalog.dirty() {
            switch_ready = false;
            let confirm = Modal::new(Id::new("catalog-switch")).show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 48.).clamp(200., 420.));
                ui.heading("Save changes to the space catalog?");
                ui.label("Switching spaces will discard unsaved catalog edits.");
                if ui.button("Save and continue").clicked() {
                    match self.platform.catalog.save() {
                        Ok(()) => switch_ready = true,
                        Err(e) => self.platform.notify(e, true),
                    }
                }
                if ui.button("Discard edits and continue").clicked() {
                    switch_ready = true;
                }
                ui.button("Cancel").clicked()
            });
            if confirm.inner || confirm.should_close() {
                self.pending_root = None;
                self.platform.pending_profile = None;
            }
        }
        if switch_ready {
            if let Some(root) = self.pending_root.take() {
                let profile = self
                    .platform
                    .pending_profile
                    .take()
                    .unwrap_or_else(|| self.platform.profile.clone());
                if self.writer.is_none()
                    || profile != self.platform.profile
                    || self.root.canonicalize().ok() != root.canonicalize().ok()
                {
                    if let Err(e) = self.checkpoint() {
                        self.save_error = e
                    } else {
                        reader::invalidate_media(ctx);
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
        self.load(ctx);
        self.lua_frame(ctx);
        let _scope = self.apply_appearance(ctx);
        self.extension_frame(ctx);
        if self.platform.host.tick(ctx) {
            self.platform.notify("Focus session complete", false);
        }
        self.platform.overlays(ctx, &self.ws);
        self.update.bar(ctx);
        self.poll_search(ctx);
        self.poll_records_export(ctx);
        if self.route.poll(ctx) {
            self.fit = true;
        }
        if !self.platform.close_failed
            && self.pending_root.is_none()
            && !self.platform.confirm_reload
            && !self.author.modal()
            && !reader::viewer(ctx)
        {
            self.shortcuts(ctx);
        }
        self.draft_strip(ctx);
        let search_displayed = self.panels(ctx);
        self.sync();
        if !search_displayed {
            CentralPanel::default()
                .frame(surface(tokens().bg, 0).outer_margin(GAP))
                .show(ctx, |ui| self.desktop(ui));
        }
        chrome::caption(ctx);
        self.palette(ctx);
        self.author_dialogs(ctx);
        chrome::resize_edges(ctx);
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
}
