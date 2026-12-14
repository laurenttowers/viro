//! One working copy per relative path, independent of tab and graph lifetimes.
use super::*;
use reader::{Preview, PreviewAction};
use std::{
    collections::BTreeMap,
    io,
    path::Path,
    time::{Duration, Instant},
};
use storage::{Snapshot, Store};

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    Read,
    Write,
    #[default]
    Split,
}

#[derive(Default)]
struct Create {
    copy_of: Option<(String, u64)>,
    name: String,
    text: String,
    focus: bool,
    error: String,
}

enum Written {
    Journal,
    Saved(Snapshot),
}
struct Pending {
    revision: u64,
    save: bool,
    job: search::Job<Option<io::Result<Written>>>,
}

struct Copy {
    base: Arc<Snapshot>,
    text: String,
    revision: u64,
    journal: u64,
    last_edit: Instant,
    unprotected_since: Option<Instant>,
    pending: Option<Pending>,
    requested: bool,
    error: String,
    journal_error: String,
    mode: Mode,
    focus: bool,
    editor: editor::Editor,
    preview: Preview,
    ratio: f32,
    confirm: bool,
    dirty: bool,
}
impl Copy {
    fn new(base: Snapshot) -> Self {
        Self {
            text: base.text.clone(),
            base: Arc::new(base),
            revision: 0,
            journal: 0,
            last_edit: Instant::now(),
            unprotected_since: None,
            pending: None,
            requested: false,
            error: String::new(),
            journal_error: String::new(),
            mode: Mode::Split,
            focus: true,
            editor: Default::default(),
            preview: Default::default(),
            ratio: 0.5,
            confirm: false,
            dirty: false,
        }
    }
    fn changed(&mut self) {
        self.revision += 1;
        self.last_edit = Instant::now();
        self.unprotected_since.get_or_insert(self.last_edit);
        self.dirty = self.text != self.base.text;
        self.journal_error.clear();
    }
    fn poll(&mut self, ctx: &Context) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        let Some(result) = pending.job.poll(ctx) else {
            return false;
        };
        let revision = pending.revision;
        let saving = pending.save;
        self.pending = None;
        match result
            .unwrap_or_else(|| Err(io::Error::other("Storage worker stopped. Retry saving.")))
        {
            Ok(Written::Journal) => self.journal = revision,
            Ok(Written::Saved(next)) => {
                self.base = Arc::new(next);
                self.dirty = self.text != self.base.text;
                self.journal = revision;
                self.error.clear();
                self.journal_error.clear();
                return true;
            }
            Err(e) if saving && e.kind() == io::ErrorKind::PermissionDenied => {
                self.error = "Write access denied. Save a copy or restore access and retry.".into()
            }
            Err(e) if saving => self.error = e.to_string(),
            Err(e) => self.journal_error = e.to_string(),
        }
        false
    }
    fn schedule(&mut self, ctx: &Context, store: &Arc<Store>, path: &str) {
        if self.pending.is_some() {
            return;
        }
        let elapsed = self.last_edit.elapsed();
        let journal = self.revision != self.journal && self.journal_error.is_empty();
        let auto = self.dirty && self.error.is_empty();
        let save = self.dirty && (self.requested || auto && elapsed >= Duration::from_secs(8));
        self.requested = false;
        let delay = if journal {
            Duration::from_millis(450)
        } else if auto {
            Duration::from_secs(8)
        } else if !save {
            return;
        } else {
            Duration::ZERO
        };
        // Long, uninterrupted typing must also reach recovery storage.
        let due = journal
            && self
                .unprotected_since
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(3));
        if !save && !due && elapsed < delay {
            ctx.request_repaint_after(delay - elapsed);
            return;
        }
        self.unprotected_since = None;
        let store = store.clone();
        let path = path.to_owned();
        let base = self.base.clone();
        let text = self.text.clone();
        let job = search::Job::new(move |_| {
            Some((|| {
                if text == base.text {
                    store.clear(&path)?;
                } else {
                    store.checkpoint(&path, &base, &text)?;
                    if save {
                        let result = store.save(&path, &base, &text)?;
                        // The journal will also be recognized as committed on restart.
                        let _ = store.clear(&path);
                        return Ok(Written::Saved(result));
                    }
                }
                Ok(Written::Journal)
            })())
        });
        self.pending = Some(Pending {
            revision: self.revision,
            save,
            job,
        });
        ctx.request_repaint();
    }
}

#[derive(Default)]
pub(super) struct Desk {
    store: Option<Arc<Store>>,
    docs: BTreeMap<String, Copy>,
    create: Option<Create>,
    pub(super) cancel_switch: bool,
    warning: String,
    blocked: String,
    close_again: bool,
}
impl Desk {
    pub(super) fn open(root: &Path, writable: bool) -> Self {
        let mut desk = Self::default();
        if !writable {
            return desk;
        }
        let (store, drafts) = match Store::open(root).and_then(|s| s.recover().map(|d| (s, d))) {
            Ok(v) => v,
            Err(e) => {
                desk.warning = format!("Read-only · Cannot open note storage. {e}");
                return desk;
            }
        };
        for draft in drafts {
            if store.load(&draft.name).is_ok_and(|s| s.text == draft.text) {
                let _ = store.clear(&draft.name);
                continue;
            }
            let mut doc = Copy::new(draft.base);
            doc.text = draft.text;
            doc.changed();
            doc.journal = doc.revision;
            doc.error = "Recovered draft. Review the disk version before saving.".into();
            desk.docs.insert(draft.name, doc);
        }
        desk.store = Some(Arc::new(store));
        desk
    }
    pub(super) fn writable(&self) -> bool {
        self.store.is_some()
    }
    pub(super) fn release(&mut self) {
        self.store = None
    }
    pub(super) fn focused(&self, ctx: &Context) -> bool {
        self.docs.values().any(|d| d.editor.focused(ctx))
    }
    pub(super) fn completing(&self) -> bool {
        self.docs.values().any(|d| d.editor.completing())
    }
    pub(super) fn modal(&self) -> bool {
        self.create.is_some() || !self.blocked.is_empty()
    }
    pub(super) fn tick(
        &mut self,
        ctx: &Context,
        feed: &mut watch::Feed,
        root: &Path,
        tabs: &[Tab],
    ) {
        let Some(store) = &self.store else { return };
        for (path, doc) in &mut self.docs {
            if doc.poll(ctx) && !feed.written(root.join(path)) {
                *feed = watch::start(root.to_owned(), ctx.clone());
            }
            doc.schedule(ctx, store, path);
        }
        // Clean, closed documents no longer need an undo stack or a layout.
        self.docs.retain(|path, d| {
            d.dirty
                || d.pending.is_some()
                || d.journal != d.revision
                || !d.error.is_empty()
                || tabs.iter().any(|t| t.page.path == *path)
        });
        if self.close_again && self.docs.values().all(|d| d.pending.is_none()) {
            self.close_again = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    pub(super) fn ready_to_leave(&mut self, ctx: &Context) -> bool {
        if !self.blocked.is_empty() {
            return false;
        }
        if self.docs.values().any(|d| d.pending.is_some()) {
            self.close_again |= ctx.input(|i| i.viewport().close_requested());
            ctx.request_repaint_after(Duration::from_millis(20));
            return false;
        }
        let Some(store) = &self.store else {
            return true;
        };
        for (path, d) in &mut self.docs {
            if d.journal == d.revision {
                continue;
            }
            let result = if d.dirty {
                store.checkpoint(path, &d.base, &d.text)
            } else {
                store.clear(path)
            };
            if let Err(e) = result {
                self.blocked = format!("Could not protect {path}. {e}");
                return false;
            }
            d.journal = d.revision;
        }
        true
    }
    pub(super) fn index_changed(&mut self, g: &Graph) {
        let Some(store) = &self.store else { return };
        for (path, doc) in &mut self.docs {
            if doc.pending.as_ref().is_some_and(|p| p.save) {
                continue;
            }
            if g.path_id(path)
                .filter(|&i| i < g.notes)
                .is_some_and(|i| g.nodes[i].info.source.as_ref() == doc.base.text)
            {
                continue;
            }
            match store.load(path) {
                Ok(s) if s == *doc.base => {}
                Ok(s) if !doc.dirty && doc.pending.is_none() && doc.journal == doc.revision => {
                    let mode = doc.mode;
                    *doc = Copy::new(s);
                    doc.mode = mode;
                    doc.focus = false;
                }
                Ok(_) => {
                    doc.error = "Changed on disk. Save a copy or compare before reloading.".into()
                }
                Err(e) => doc.error = format!("File moved, deleted or unavailable. {e}"),
            }
        }
    }
    pub(super) fn dirty(&self, path: &str) -> bool {
        self.docs.get(path).is_some_and(|d| d.dirty)
    }
}

impl App {
    pub(super) fn new_note(&mut self, name: &str) {
        if self.author.store.is_none() {
            self.platform.warning(
                "This window is read-only. Close the other writer or check local storage.",
            );
            return;
        }
        self.author.create = Some(Create {
            name: name.to_owned(),
            focus: true,
            ..Default::default()
        });
    }
    pub(super) fn edit_current(&mut self, split: bool) {
        let path = self.ws.current().page.path.clone();
        if self.ws.view() != View::Note {
            return;
        }
        if let Some(doc) = self.author.docs.get_mut(&path) {
            doc.mode = if split {
                Mode::Split
            } else if doc.mode == Mode::Read {
                Mode::Write
            } else {
                Mode::Read
            };
            doc.focus = doc.mode != Mode::Read;
            return;
        }
        self.begin(&path, if split { Mode::Split } else { Mode::Write });
    }
    fn begin(&mut self, path: &str, mode: Mode) {
        let Some(store) = &self.author.store else {
            self.platform
                .warning("Editing unavailable in this read-only window.");
            return;
        };
        match store.load(path) {
            Ok(s) => {
                let mut doc = Copy::new(s);
                doc.mode = mode;
                self.author.docs.insert(path.to_owned(), doc);
            }
            Err(e) => self
                .platform
                .notify(&format!("Could not open {path} · {e}"), true),
        }
    }
    pub(super) fn save_current(&mut self) {
        if let Some(doc) = self.author.docs.get_mut(&self.ws.current().page.path) {
            doc.requested = true;
        }
    }
    pub(super) fn author_dialogs(&mut self, ctx: &Context) {
        if !self.author.blocked.is_empty() {
            Modal::new("keep-draft".into()).show(ctx, |ui| {
                ui.heading("Keep this window open");
                ui.label(&self.author.blocked);
                if ui.button("Return to note").clicked() {
                    self.author.blocked.clear();
                    self.author.cancel_switch = true;
                }
            });
        }
        let Some(mut form) = self.author.create.take() else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        let modal = Modal::new("new-note".into()).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 72.).clamp(200., 418.));
            ui.label(
                RichText::new(if form.copy_of.is_none() {
                    "New note"
                } else {
                    "Save a copy"
                })
                .font(semibold(23.)),
            );
            ui.add_space(7.);
            ui.label("Name or path inside this folder");
            let enter = !form.focus
                && ui.input(|i| {
                    i.key_pressed(Key::Enter)
                        && !i.events.iter().any(|e| matches!(e, Event::Ime(_)))
                });
            let response = ui.add(
                TextEdit::singleline(&mut form.name)
                    .desired_width(f32::INFINITY)
                    .hint_text("Research/Field notes"),
            );
            if std::mem::take(&mut form.focus) {
                response.request_focus();
            }
            if response.changed() {
                form.error.clear()
            }
            if form.error.is_empty() {
                ui.weak(if form.copy_of.is_some() {
                    "Keep the original file and move this draft to a new note."
                } else {
                    "Use an existing folder. The .md extension is optional."
                });
            } else {
                ui.colored_label(tokens().warning, &form.error);
            }
            ui.add_space(9.);
            ui.horizontal(|ui| {
                submit = ui.button("Create note").clicked() || enter;
                cancel = ui.button("Cancel").clicked();
            });
        });
        if modal.should_close() || cancel {
            return;
        }
        if submit {
            let mut path = form.name.replace('\\', "/");
            if !path.to_ascii_lowercase().ends_with(".md") {
                path.push_str(".md")
            }
            if form.name.trim().is_empty() || form.name.ends_with([' ', '.']) {
                form.error = "Choose a name without a trailing space or period.".into();
            } else if self
                .author
                .docs
                .keys()
                .any(|p| p.eq_ignore_ascii_case(&path))
            {
                form.error = "A working copy already uses that name. Choose another.".into();
            } else if let Some(store) = &self.author.store {
                match store.create(&path, &form.text) {
                    Ok(snapshot) => {
                        // Retire only the version actually published, including
                        // drafts whose original has been moved or deleted.
                        if let Some((old, revision)) = &form.copy_of {
                            if self.author.docs.get(old).is_some_and(|d| {
                                d.revision == *revision
                                    && d.pending.is_none()
                                    && d.text == snapshot.text
                            }) && store.clear(old).is_ok()
                            {
                                self.author.docs.remove(old);
                            }
                        }
                        self.author.docs.insert(path.clone(), Copy::new(snapshot));
                        if !self.feed.written(self.root.join(&path)) {
                            self.feed = watch::start(self.root.clone(), ctx.clone());
                        }
                        self.close_search();
                        self.visit(
                            Place {
                                view: View::Note,
                                path,
                                ..Default::default()
                            },
                            1,
                        );
                        ctx.request_repaint();
                        return;
                    }
                    Err(e) => {
                        form.error = match e.kind() {
                            io::ErrorKind::AlreadyExists => "A note already uses that name.".into(),
                            io::ErrorKind::NotFound => {
                                "Choose an existing folder inside this space.".into()
                            }
                            _ => e.to_string(),
                        }
                    }
                }
            }
            form.focus = true;
        }
        self.author.create = Some(form);
    }
    pub(super) fn draft_strip(&mut self, ctx: &Context) {
        let active = &self.ws.current().page;
        let hidden = self
            .author
            .docs
            .iter()
            .find(|(p, d)| {
                d.dirty && (active.view != View::Note || *p != &active.path || self.ws.section == 1)
            })
            .map(|(p, _)| p.clone());
        if hidden.is_none() && self.author.warning.is_empty() {
            return;
        }
        TopBottomPanel::bottom("draft-strip")
            .frame(egui_frame(tokens().panel, 5))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if !self.author.warning.is_empty() {
                        ui.colored_label(tokens().warning, &self.author.warning);
                    }
                    if let Some(path) = hidden {
                        ui.label("Unsaved note");
                        if ui.link(&path).clicked() {
                            self.close_search();
                            self.visit(
                                Place {
                                    view: View::Note,
                                    path,
                                    ..Default::default()
                                },
                                0,
                            );
                        }
                    }
                });
            });
    }
}

impl App {
    pub(super) fn note_desk(
        &mut self,
        ui: &mut Ui,
        path: &str,
        id: Option<usize>,
        other: bool,
    ) -> bool {
        let mut mode = self.author.docs.get(path).map_or(Mode::Read, |d| d.mode);
        if id.is_none() && self.author.docs.contains_key(path) && (other || mode == Mode::Read) {
            if other {
                ui.weak("This note is missing. Focus this pane to recover its draft.");
                return true;
            }
            mode = Mode::Write;
        }
        let can_write = self.author.store.is_some();
        let mut save = false;
        let mut links = false;
        if !other && (!self.zen || mode != Mode::Read) {
            let available = ui.available_width();
            egui_frame(tokens().bg, 0)
                .inner_margin(Margin::symmetric(12, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        for (m, name, tip) in [
                            (Mode::Read, "Read", "Read the note"),
                            (Mode::Write, "Write", "Edit Markdown · Ctrl+E"),
                            (Mode::Split, "Split", "Live preview · Ctrl+Shift+E"),
                        ] {
                            let r = ui
                                .add_enabled(
                                    can_write || m == Mode::Read,
                                    Button::new(RichText::new(name).font(medium(14.)).color(
                                        if mode == m {
                                            tokens().lavender
                                        } else {
                                            tokens().secondary
                                        },
                                    ))
                                    .frame_when_inactive(false)
                                    .min_size(vec2(54., 27.)),
                                )
                                .on_hover_text(tip);
                            if r.clicked() {
                                mode = m;
                            }
                            active_rule(ui, &r, mode == m);
                        }
                        if id.is_some()
                            && ui
                                .add(Button::new("Connections").frame_when_inactive(false))
                                .on_hover_text("Explore links · Ctrl+Alt+G")
                                .clicked()
                        {
                            links = true
                        }
                        if let Some(i) =
                            id.filter(|_| mode == Mode::Read && !self.author.dirty(path))
                        {
                            self.reading_tools(ui, i);
                        }
                        if let Some(d) = self.author.docs.get(path) {
                            let busy = d.pending.as_ref().is_some_and(|p| p.save);
                            let label = if busy {
                                "Saving…"
                            } else if !d.error.is_empty() {
                                "Check file"
                            } else if d.dirty {
                                "Unsaved"
                            } else {
                                "Saved"
                            };
                            if available > 455. {
                                ui.add_space((ui.available_size_before_wrap().x - 145.).max(0.));
                            }
                            ui.label(RichText::new(label).size(13.).color(if d.dirty {
                                tokens().lavender
                            } else {
                                tokens().muted
                            }));
                            save = ui
                                .add_enabled(d.dirty && !busy, Button::new("Save"))
                                .on_hover_text("Save to disk · Ctrl+S")
                                .clicked();
                        } else if !can_write {
                            ui.weak("Read-only");
                        }
                    });
                });
        }
        if links {
            self.connections();
            return true;
        }
        if mode != Mode::Read && !self.author.docs.contains_key(path) {
            self.begin(path, mode)
        }
        let Some(mut d) = self.author.docs.remove(path) else {
            return false;
        };
        if !other && mode != d.mode {
            d.mode = mode;
            d.focus = mode != Mode::Read;
        }
        if save {
            d.requested = true;
            ui.ctx().request_repaint();
        }
        if !other && (!d.error.is_empty() || !d.journal_error.is_empty()) {
            egui_frame(tokens().panel, 9).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !d.error.is_empty() {
                    ui.colored_label(tokens().warning, &d.error);
                }
                if !d.journal_error.is_empty() {
                    ui.colored_label(
                        tokens().error,
                        format!("Draft backup failed · {}", d.journal_error),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Save a copy…").clicked() {
                        self.author.create = Some(Create {
                            copy_of: Some((path.to_owned(), d.revision)),
                            name: format!("{} copy", &path[..path.len() - 3]),
                            text: d.text.clone(),
                            focus: true,
                            error: String::new(),
                        });
                    }
                    ui.toggle_value(&mut d.confirm, "Compare with disk");
                });
                if d.confirm {
                    if let Some(i) = id {
                        ScrollArea::vertical().max_height(130.).show(ui, |ui| {
                            ui.monospace(self.g.nodes[i].info.source.as_ref());
                        });
                    } else {
                        ui.weak("The original file is absent from the index.");
                    }
                    if ui
                        .add_enabled(
                            d.pending.is_none(),
                            Button::new("Discard draft and reload disk version"),
                        )
                        .clicked()
                    {
                        if let Some(store) = &self.author.store {
                            match store.load(path).and_then(|s| store.clear(path).map(|_| s)) {
                                Ok(s) => d = Copy::new(s),
                                Err(e) => d.error = e.to_string(),
                            }
                        }
                    }
                }
            });
        }
        let rendered = if other || mode == Mode::Read {
            d.dirty
                || id.is_none()
                || id.is_some_and(|i| self.g.nodes[i].info.source.as_ref() != d.text)
        } else {
            true
        };
        let mut action = None;
        let mut create = None;
        if rendered {
            if !other && self.reader.find_open {
                if mode == Mode::Read {
                    mode = Mode::Write;
                    d.mode = mode;
                }
                d.focus = false;
                if let Some(found) = self.reader.find_draft(ui, &d.text) {
                    d.editor.select_match(&d.text, found);
                }
            }
            let area = ui.available_rect_before_wrap().shrink2(vec2(12., 5.));
            let (source, preview) = if other || mode == Mode::Read {
                (None, Some(area))
            } else if mode == Mode::Write || id.is_none() {
                (Some(area), None)
            } else {
                let stacked = area.width() < 560.;
                let span = if stacked { area.height() } else { area.width() }.max(1.);
                let pos = if stacked { area.top() } else { area.left() } + span * d.ratio;
                let line = if stacked {
                    Rect::from_center_size(pos2(area.center().x, pos), vec2(area.width(), 10.))
                } else {
                    Rect::from_center_size(pos2(pos, area.center().y), vec2(10., area.height()))
                };
                let r = ui
                    .interact(line, ui.id().with("split-source"), Sense::drag())
                    .on_hover_cursor(if stacked {
                        CursorIcon::ResizeVertical
                    } else {
                        CursorIcon::ResizeHorizontal
                    });
                if r.dragged() {
                    let delta = r.drag_delta();
                    d.ratio = (d.ratio + if stacked { delta.y } else { delta.x } / span)
                        .clamp(0.29, 0.71);
                }
                if r.double_clicked() {
                    d.ratio = 0.5;
                }
                let stroke = Stroke::new(
                    1_f32,
                    if r.hovered() || r.dragged() {
                        tokens().accent
                    } else {
                        tokens().border
                    },
                );
                if stacked {
                    ui.painter().hline(area.x_range(), pos, stroke);
                    (
                        Some(area.with_max_y(pos - 6.)),
                        Some(area.with_min_y(pos + 6.)),
                    )
                } else {
                    ui.painter().vline(pos, area.y_range(), stroke);
                    (
                        Some(area.with_max_x(pos - 12.)),
                        Some(area.with_min_x(pos + 12.)),
                    )
                }
            };
            if let Some(rect) = source {
                let mut child = pane(ui, rect, "markdown");
                child
                    .style_mut()
                    .text_styles
                    .insert(TextStyle::Monospace, FontId::monospace(self.prefs.size));
                let focus = d.focus && !self.author.modal() && !self.commands.is_open();
                let out = d.editor.show(&mut child, &mut d.text, &self.g, path, focus);
                if focus {
                    d.focus = false;
                    child.ctx().request_repaint();
                }
                if out.changed {
                    d.changed();
                    ui.ctx().request_repaint();
                }
                create = out.create;
            }
            if let (Some(rect), Some(i)) = (preview, id) {
                let mut child = pane(ui, rect, "live");
                if !other && mode == Mode::Split {
                    child.label(
                        RichText::new("Live preview")
                            .font(semibold(14.))
                            .color(tokens().secondary),
                    );
                    child.add_space(8.);
                }
                action = d.preview.show(&mut child, self, i, d.revision, &d.text);
                if let Some(PreviewAction::Toggle(offset)) = action {
                    if !other && d.editor.toggle_task(&mut d.text, offset) {
                        d.focus = mode != Mode::Read;
                        d.changed();
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        self.author.docs.insert(path.to_owned(), d);
        if let Some(name) = create {
            self.new_note(&name);
        }
        if let Some(PreviewAction::Open(i, m, k)) = action {
            self.open_note(i, m, k);
        }
        rendered
    }
    pub(super) fn first_note(&mut self, ui: &mut Ui) {
        let space = self
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let top = (ui.available_height() * 0.37 - 90.).max(4.);
        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(top);
            ui.vertical_centered(|ui| {
                brand(ui, 98.);
                ui.add_space(15.);
                ui.label(
                    RichText::new(space)
                        .font(semibold(30.))
                        .color(tokens().text),
                );
                ui.label(
                    RichText::new("Write your first Markdown note in this folder.")
                        .size(16.)
                        .color(tokens().secondary),
                );
                ui.add_space(20.);
                if ui
                    .add(
                        Button::new(RichText::new("New note      Ctrl+N").color(tokens().lavender))
                            .fill(tokens().purple_bg)
                            .min_size(vec2(182., 38.)),
                    )
                    .clicked()
                {
                    self.new_note("");
                }
                ui.add_space(4.);
                if ui.link("Open another folder…").clicked() {
                    self.pick_vault(ui.ctx());
                }
            });
        });
    }
}
fn pane(ui: &mut Ui, rect: Rect, key: &str) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(key)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}
impl App {
    pub(super) fn toggle_read_task(&mut self, i: usize, offset: usize) {
        let path = self.g.nodes[i].path.clone();
        if !self.author.docs.contains_key(&path) {
            self.begin(&path, Mode::Read);
        }
        if let Some(doc) = self.author.docs.get_mut(&path) {
            if doc.text == self.g.nodes[i].info.source.as_ref()
                && doc.editor.toggle_task(&mut doc.text, offset)
            {
                doc.changed();
                doc.focus = false;
            }
        }
    }
}
impl App {
    pub(super) fn start_split(&mut self) {
        self.edit_current(true);
        if let Some(d) = self.author.docs.get_mut(&self.ws.current().page.path) {
            d.focus = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;
    use std::fs;

    fn store() -> (Fixture, Arc<Store>) {
        let dir = Fixture::new();
        let root = dir.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Arc::new(Store::at(&root, &dir.0).unwrap());
        (dir, store)
    }

    fn finish(doc: &mut Copy, ctx: &Context) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while doc.pending.is_some() {
            doc.poll(ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn later_typing_survives_save_completion_and_navigation() {
        let (_fixture, store) = store();
        let ctx = Context::default();
        let path = "Albedo.md";
        let mut doc = Copy::new(store.create(path, "# Field").unwrap());
        doc.text.push_str("\nFirst");
        doc.changed();
        doc.requested = true;
        doc.schedule(&ctx, &store, path);
        doc.text.push_str("\nSecond");
        doc.changed();
        finish(&mut doc, &ctx);
        assert!(doc.dirty);
        assert_eq!(doc.base.text, "# Field\nFirst");
        assert_eq!(store.load(path).unwrap(), *doc.base);
        let mut desk = Desk {
            store: Some(store.clone()),
            ..Default::default()
        };
        desk.docs.insert(path.into(), doc);
        assert!(desk.ready_to_leave(&ctx));
        assert_eq!(store.recover().unwrap()[0].text, "# Field\nFirst\nSecond");
        let doc = desk.docs.get_mut(path).unwrap();
        doc.last_edit = Instant::now() - Duration::from_secs(9);
        doc.schedule(&ctx, &store, path);
        finish(doc, &ctx);
        assert!(!doc.dirty);
        assert!(store.recover().unwrap().is_empty());
        assert_eq!(store.load(path).unwrap().text, doc.text);
    }

    #[test]
    fn continuous_input_gets_a_checkpoint_without_autosaving() {
        let (_fixture, store) = store();
        let ctx = Context::default();
        let path = "Series.md";
        let mut doc = Copy::new(store.create(path, "old").unwrap());
        doc.text.push_str(" observations");
        doc.changed();
        doc.unprotected_since = Some(Instant::now() - Duration::from_secs(4));
        doc.changed();
        doc.schedule(&ctx, &store, path);
        finish(&mut doc, &ctx);
        assert_eq!(store.recover().unwrap()[0].text, doc.text);
        assert_eq!(store.load(path).unwrap().text, "old");
    }

    #[test]
    fn conflicting_autosave_does_not_repeat_or_destroy_the_draft() {
        let (fixture, store) = store();
        let path = "Notes.md";
        let ctx = Context::default();
        let mut doc = Copy::new(store.create(path, "one").unwrap());
        doc.text = "two".into();
        doc.changed();
        fs::write(fixture.0.join("space").join(path), "external").unwrap();
        doc.last_edit = Instant::now() - Duration::from_secs(10);
        doc.schedule(&ctx, &store, path);
        finish(&mut doc, &ctx);
        assert!(doc.dirty && !doc.error.is_empty());
        assert_eq!(store.load(path).unwrap().text, "external");
        assert_eq!(store.recover().unwrap()[0].text, "two");
        doc.schedule(&ctx, &store, path);
        finish(&mut doc, &ctx);
        doc.schedule(&ctx, &store, path);
        assert!(doc.pending.is_none());
    }

    #[test]
    fn saved_edit_rebuilds_tasks_backlinks_and_search() {
        let (fixture, store) = store();
        let root = fixture.0.join("space");
        let mut files = crate::parse::Files::new();
        store.create("Origin.md", "# Origin").unwrap();
        let base = store
            .create("Sample.md", "#research\n- [ ] Trace a line")
            .unwrap();
        crate::parse::refresh_index(&root, &mut files, &[], false).unwrap();
        let matches = |g: &Graph| {
            search::color_matches(g, "tag:research task-todo:trace")
                .unwrap()
                .into_iter()
                .any(|x| x)
        };
        assert!(matches(&Graph::build(&files)));
        store
            .save(
                "Sample.md",
                &base,
                "#research\n- [x] Trace a line\n[[Origin]]",
            )
            .unwrap();
        crate::parse::refresh_index(&root, &mut files, &[root.join("Sample.md")], false).unwrap();
        let g = Graph::build(&files);
        assert!(!matches(&g));
        assert_eq!(g.nodes[0].incoming, vec![1]);
        assert_eq!(g.nodes[1].outgoing, vec![0]);
    }
}
