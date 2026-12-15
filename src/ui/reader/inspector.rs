use super::*;

fn property(ui: &mut Ui, key: &str, add_value: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        let label_width = (width * 0.36).min(120.);
        ui.allocate_ui_with_layout(vec2(label_width, 20.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(label_width);
            ui.add(Label::new(RichText::new(key).size(12.).color(tokens().muted)).wrap());
        });
        ui.vertical(|ui| {
            ui.set_width(ui.available_width().max(24.));
            add_value(ui);
        });
    });
    let x = ui.max_rect().x_range();
    ui.painter().hline(
        x,
        ui.next_widget_position().y - 3.,
        Stroke::new(1_f32, tokens().subtle),
    );
}

/// An inline property edit in progress.
pub(in crate::ui) struct PropertyEdit {
    path: String,
    key: String,
    /// The decoded value when editing started, or the newer value a conflict
    /// notice showed. The write must still find it, so a value written
    /// elsewhere is never silently replaced.
    original: String,
    buffer: String,
    focus: bool,
    /// The last root pass that showed this edit.
    pass: u64,
    /// The inspector state that last showed it.
    owner: Owner,
    notice: Option<String>,
    /// The value changed elsewhere. Only a fresh Enter press or Replace
    /// overwrites it, against the value the notice shows; leaving the field,
    /// switching rows or a held, repeating Enter never does.
    conflict: bool,
}

/// Typed property text that could not be saved. Only Discard removes it.
struct Unsaved {
    id: Id,
    path: String,
    key: String,
    text: String,
    why: String,
}

/// Inline property text. It lives on the app, not the Reader, so replacing
/// the Reader (selection, reindex, navigation) can never drop it; replacing
/// or closing the app first asks [`App::property_text_ready_to_leave`].
#[derive(Default)]
pub(in crate::ui) struct PropertyText {
    edit: Option<PropertyEdit>,
    unsaved: Vec<Unsaved>,
    next_recovery: u64,
    recovery_keys: [RecoveryKey; 2],
}

#[derive(Clone, Copy, Default)]
enum RecoveryKey {
    #[default]
    Ready,
    AwaitPress,
    AwaitRelease,
}

enum RecoveryInput {
    Allow,
    Repeat,
    Rearming,
}

impl PropertyText {
    /// egui clears held keys on blur and recomputes repeat, so even the first
    /// "fresh" press after refocus can be a repeat. Ignore the entire focus
    /// transition (including synthetic releases), then require a full cycle
    /// for each key before trusting that key again, across all drafts.
    fn recovery_input(&mut self, input: &InputState) -> RecoveryInput {
        use eframe::egui::Event;
        if !input.focused
            || input
                .raw
                .events
                .iter()
                .any(|e| matches!(e, Event::WindowFocused(_)))
        {
            self.recovery_keys = [RecoveryKey::AwaitPress; 2];
            return RecoveryInput::Rearming;
        }
        let mut blocked = RecoveryInput::Repeat;
        let mut pressed = false;
        let mut fresh = false;
        for (key, state) in [Key::Enter, Key::Space]
            .into_iter()
            .zip(&mut self.recovery_keys)
        {
            let ready = matches!(state, RecoveryKey::Ready);
            for event in &input.events {
                let Event::Key {
                    key: k,
                    pressed: down,
                    repeat,
                    ..
                } = event
                else {
                    continue;
                };
                if *k != key {
                    continue;
                }
                pressed |= down;
                match (ready, down) {
                    (true, true) => fresh |= !repeat,
                    (false, true) => {
                        *state = RecoveryKey::AwaitRelease;
                        blocked = RecoveryInput::Rearming;
                    }
                    (_, false) if matches!(state, RecoveryKey::AwaitRelease) => {
                        *state = RecoveryKey::Ready;
                    }
                    (_, false) => {}
                }
            }
        }
        if fresh || !pressed {
            RecoveryInput::Allow // Fresh press or accessibility click.
        } else {
            blocked
        }
    }
}

/// The root window's pass counter. The detached inspector draws in its own
/// viewport, whose counter differs, so every check uses this one.
fn root_pass(ctx: &Context) -> u64 {
    ctx.cumulative_pass_nr_for(ViewportId::ROOT)
}

/// The shell state that puts a note's properties on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    right: bool,
    popup: bool,
    section: usize,
    view: View,
}

impl PropertyEdit {
    fn new(path: &str, key: &str, value: &str, pass: u64, owner: Owner) -> Self {
        Self {
            path: path.to_owned(),
            key: key.to_owned(),
            original: value.to_owned(),
            buffer: value.to_owned(),
            focus: true,
            pass,
            owner,
            notice: None,
            conflict: false,
        }
    }
    /// Whether the edit was on screen in this pass or the previous one.
    fn shown_since(&self, pass: u64) -> bool {
        self.pass + 1 >= pass
    }
    fn id(&self) -> Id {
        Id::new(("viro-property-edit", &self.path, &self.key))
    }
}

/// Starts editing another row. The last row's changed value is returned to be
/// committed, unless it waits on a conflict: then it keeps the keyboard and
/// the click is ignored, so switching never approves an overwrite.
fn switch_property(editing: &mut Option<PropertyEdit>, next: PropertyEdit) -> Option<PropertyEdit> {
    if let Some(old) = editing.as_mut().filter(|old| old.conflict) {
        old.focus = true;
        return None;
    }
    editing
        .replace(next)
        .filter(|old| old.buffer != old.original)
}

/// The text the inspector rows were built from.
#[derive(Clone)]
enum Version {
    Draft(u64, u64),
    Indexed(Arc<str>),
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Draft(a, b), Self::Draft(c, d)) => (a, b) == (c, d),
            (Self::Indexed(a), Self::Indexed(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Inspector rows of the shown note, built once per text version.
pub(super) struct PropertyCache {
    path: String,
    version: Version,
    editable: bool,
    /// (name, shown value, index of the top-level property the row edits).
    rows: Vec<(String, String, Option<usize>)>,
    scan: Option<frontmatter::FrontmatterScan>,
}

impl PropertyCache {
    fn build(path: &str, version: Version, editable: bool, source: &str) -> Self {
        let scan = editable.then(|| frontmatter::inspect(source));
        let rows = search::property_rows(source)
            .into_iter()
            .map(|(key, value, line)| {
                let target = line.and_then(|line| scan.as_ref()?.at_line(line));
                // A writable row shows the name and decoded value the writer
                // sees, so its label never names another key than it edits.
                // Read-only rows keep the display parser's text, except that
                // invisible or unusual characters in a name are spelled out.
                let decoded = target.and_then(|i| {
                    let scan = scan.as_ref()?;
                    let s = scan.writable_at(i).ok()?;
                    Some((scan.properties[i].key.clone(), s.text.clone()))
                });
                let unclear = || {
                    let i = target?;
                    frontmatter::visible_name(&scan.as_ref()?.properties[i].key)
                };
                let (key, value) = match decoded {
                    Some(decoded) => decoded,
                    None => (unclear().unwrap_or(key), value),
                };
                (key, value, target)
            })
            .collect();
        Self {
            path: path.to_owned(),
            version,
            editable,
            rows,
            scan,
        }
    }

    /// The property name and decoded value a row edits, or why it can't.
    /// Rows without a top-level identity (nested keys) are never editable.
    fn target(&self, target: Option<usize>) -> Option<Result<(&str, &str), &'static str>> {
        let scan = self.scan.as_ref()?;
        Some(match target {
            Some(i) => scan
                .writable_at(i)
                .map(|s| (scan.properties[i].key.as_str(), s.text.as_str())),
            None => Err(scan.issue.unwrap_or(frontmatter::NESTED)),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PropertyOutcome {
    Keep,
    /// Enter, or Replace on a conflict: commit. The only way to replace a
    /// conflicting value.
    Enter,
    /// Tab, a click elsewhere or another blur.
    Leave,
    /// Esc, or Keep newer on a conflict.
    Cancel,
}

/// A press of Enter that is not a key repeat. egui marks every press of a
/// key that is still held as a repeat, so this needs a release in between.
fn fresh_enter(i: &InputState) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            eframe::egui::Event::Key {
                key: Key::Enter,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } if modifiers.is_none()
        )
    })
}

fn edit_property(ui: &mut Ui, edit: &mut PropertyEdit) -> PropertyOutcome {
    let id = edit.id();
    // While a conflict waits, Enter no longer ends the field: the press that
    // raised the notice, held down and repeating, can't also confirm it.
    let return_key = (!edit.conflict).then(|| KeyboardShortcut::new(Modifiers::NONE, Key::Enter));
    let r = ui.add(
        TextEdit::singleline(&mut edit.buffer)
            .id(id)
            .return_key(return_key)
            .desired_width(f32::INFINITY)
            .font(TextStyle::Body),
    );
    if let Some(notice) = &edit.notice {
        ui.add(Label::new(RichText::new(notice).size(12.).color(tokens().warning)).wrap());
    }
    let mut choice = None;
    if edit.conflict {
        ui.horizontal(|ui| {
            // egui also synthesizes button clicks from repeating Enter
            // when Tab has moved focus from the field onto a button.
            let allow = ui.input(|i| !i.key_pressed(Key::Enter) || fresh_enter(i));
            if ui
                .small_button("Replace")
                .on_hover_text("Write your value over the newer one")
                .clicked()
                && allow
            {
                choice = Some(PropertyOutcome::Enter);
            }
            if ui
                .small_button("Keep newer")
                .on_hover_text("Discard your value")
                .clicked()
                && allow
            {
                choice = Some(PropertyOutcome::Cancel);
            }
        });
    }
    if let Some(choice) = choice {
        return choice;
    }
    if std::mem::take(&mut edit.focus) {
        r.request_focus();
        return PropertyOutcome::Keep;
    }
    if edit.conflict && r.has_focus() && ui.input(fresh_enter) {
        r.surrender_focus();
        return PropertyOutcome::Enter;
    }
    if !r.lost_focus() {
        return PropertyOutcome::Keep;
    }
    ui.input(|i| {
        if i.key_pressed(Key::Escape) {
            PropertyOutcome::Cancel
        } else if i.key_pressed(Key::Enter) && !edit.conflict {
            PropertyOutcome::Enter
        } else {
            PropertyOutcome::Leave
        }
    })
}

impl App {
    pub(in crate::ui) fn note_properties(&mut self, ui: &mut Ui, i: usize) {
        let graph = self.g.clone();
        let n = &graph.nodes[i];
        ui.visuals_mut().widgets.noninteractive.fg_stroke.color = tokens().text;
        ui.spacing_mut().item_spacing = vec2(8., 10.);
        ui.add_space(4.);
        property(ui, "Domain", |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.), Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.5, n.color());
                ui.add(Label::new(RichText::new(&n.domain).color(tokens().text)).wrap());
            });
        });
        if n.info.modified > 0 {
            property(ui, "Modified", |ui| {
                ui.label(collections::date(n.info.modified));
            });
        }
        property(ui, "References", |ui| {
            ui.label(format!(
                "{} in  ·  {} out",
                n.incoming.len(),
                n.outgoing.len()
            ));
        });
        if self.enabled(Contribution::Words) {
            property(ui, "Reading time", |ui| {
                ui.label(format!(
                    "{} min",
                    n.info.words.div_ceil(self.reading_speed()).max(1)
                ));
            });
        }
        if !n.info.tags.is_empty() {
            property(ui, "Tags", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4., 4.);
                    for tag in &n.info.tags {
                        badge(ui, tag, tokens().lavender);
                    }
                });
            });
        }
        let pass = root_pass(ui.ctx());
        let owner = self.property_owner();
        // An edit belongs to one note and panel and lives while it stays on screen.
        self.settle_property_edit(ui.ctx(), Some(&n.path));
        // Show the working draft when one exists, so an edit is visible at once.
        // Rows are rebuilt only when that text changes, never every frame.
        let editable = self.author.can_edit(&n.path);
        let version = match self.author.draft_version(&n.path) {
            Some((id, revision)) => Version::Draft(id, revision),
            None => Version::Indexed(n.info.source.clone()),
        };
        let cache = match self.reader.property_cache.take() {
            Some(c) if c.path == n.path && c.version == version && c.editable == editable => c,
            _ => {
                let source = self.author.draft_text(&n.path).unwrap_or(&n.info.source);
                PropertyCache::build(&n.path, version, editable, source)
            }
        };
        let mut editing = self.property_text.edit.take();
        let mut commit: Option<PropertyEdit> = None;
        for (key, value, target) in &cache.rows {
            if key == "tags" && !n.info.tags.is_empty() {
                continue;
            }
            let status = cache.target(*target);
            property(ui, key, |ui| {
                match (&status, editing.as_mut()) {
                    (Some(Ok((name, _))), Some(edit)) if edit.key == *name => {
                        edit.pass = pass;
                        edit.owner = owner;
                        match edit_property(ui, edit) {
                            PropertyOutcome::Keep => {}
                            // A conflicting value waits for Enter, Replace or Esc.
                            PropertyOutcome::Leave if edit.conflict => {}
                            PropertyOutcome::Cancel => editing = None,
                            PropertyOutcome::Enter | PropertyOutcome::Leave => {
                                // Compare with the value editing started from,
                                // not with whatever the index shows now.
                                let changed = edit.buffer != edit.original;
                                let edit = editing.take();
                                if changed {
                                    commit = edit;
                                }
                            }
                        }
                        return;
                    }
                    (Some(Ok((name, current))), _) => {
                        let text = if value.is_empty() {
                            RichText::new("Empty").color(tokens().muted)
                        } else {
                            RichText::new(value)
                        };
                        let r = ui
                            .add(Label::new(text).wrap().sense(Sense::click()))
                            .on_hover_cursor(CursorIcon::Text)
                            .on_hover_text("Click to edit · Enter to save · Esc to cancel");
                        if r.clicked() {
                            // Switching rows keeps a changed value from the last one.
                            let next = PropertyEdit::new(&n.path, name, current, pass, owner);
                            if let Some(old) = switch_property(&mut editing, next) {
                                commit = Some(old);
                            }
                        }
                    }
                    (Some(Err(reason)), _) => {
                        ui.add(Label::new(value).wrap().selectable(true))
                            .on_hover_text(*reason);
                    }
                    (None, _) => {
                        ui.add(Label::new(value).wrap().selectable(true));
                    }
                }
                if value.contains("[[") {
                    let key = Id::new("viro-reader-documents");
                    let docs = ui
                        .data(|d| d.get_temp::<Documents>(key))
                        .filter(|d| d.snapshot.ptr_eq(&Arc::downgrade(&graph)))
                        .unwrap_or_else(|| Documents::new(&graph));
                    let index = docs.index.clone();
                    ui.data_mut(|d| d.insert_temp(key, docs));
                    for target in value
                        .split("[[")
                        .skip(1)
                        .filter_map(|s| s.split_once("]]").map(|pair| pair.0))
                    {
                        let path = target.split(['|', '#']).next().unwrap_or("").trim();
                        let Some(j) = index.resolve(i, true, path).filter(|&j| j < graph.notes)
                        else {
                            continue;
                        };
                        if ui.link(&graph.nodes[j].title).clicked() {
                            self.open_note(j, None, commands::open_mode(ui.ctx()))
                        }
                    }
                }
            });
        }
        // The field it edits is gone or can no longer be edited here.
        if let Some(edit) = editing.take_if(|e| e.pass != pass) {
            let why = match &cache.scan {
                Some(scan) => scan
                    .writable(&edit.key)
                    .err()
                    .unwrap_or("It can no longer be edited here."),
                None => "This window can't edit notes.",
            };
            self.strand_property_edit(edit, why);
        }
        self.reader.property_cache = Some(cache);
        if let Some(edit) = commit {
            if let Some(failed) = self.commit_property(edit) {
                editing = Some(PropertyEdit { pass, ..failed });
            }
        }
        self.property_text.edit = editing;
    }

    /// Writes an inline edit to the note's draft while the property still holds
    /// the value the edit started from. On a conflict or error the edit comes
    /// back with the typed text intact and a notice, or, when the property can
    /// no longer be edited here, the text is kept for the user to recover.
    fn commit_property(&mut self, mut edit: PropertyEdit) -> Option<PropertyEdit> {
        let expected = frontmatter::Expected::Text(edit.original.clone());
        let (key, value) = (edit.key.clone(), edit.buffer.clone());
        let e = self
            .edit_frontmatter(&edit.path, false, |src| {
                frontmatter::set_expected(src, &key, &expected, &value)
            })
            .err()?;
        let now = self.author.draft_text(&edit.path).map(|text| {
            frontmatter::inspect(text)
                .writable(&edit.key)
                .map(|s| s.text.clone())
        });
        let Some(Ok(current)) = now else {
            self.strand_property_edit(edit, &e);
            return None;
        };
        edit.notice = Some(if e == frontmatter::CHANGED {
            let shown = if current.is_empty() {
                "to an empty value".to_owned()
            } else {
                format!("to “{current}”")
            };
            edit.original = current;
            edit.conflict = true;
            format!("Changed elsewhere {shown}. Press Enter again or Replace to overwrite it; Esc keeps it.")
        } else {
            e
        });
        edit.focus = true;
        Some(edit)
    }

    /// Settles inline property text before the window closes or the space
    /// switches, and tells whether leaving may go on. A changed value that
    /// can be written safely goes to its note's draft first, so the draft
    /// journal keeps it; a conflict, or text that can't be saved, keeps the
    /// window open with that text on screen. Nothing is approved implicitly.
    pub(in crate::ui) fn property_text_ready_to_leave(&mut self) -> bool {
        if let Some(edit) = self.property_text.edit.take() {
            let key = edit.key.clone();
            let kept = if edit.conflict {
                Some(PropertyEdit {
                    focus: true,
                    ..edit
                })
            } else if edit.buffer != edit.original {
                self.commit_property(edit)
            } else {
                None
            };
            if let Some(kept) = kept {
                self.property_text.edit = Some(kept);
                self.platform.warning(&format!(
                    "Your change to {key} needs a decision in the inspector first."
                ));
                return false;
            }
        }
        if self.property_text.unsaved.is_empty() {
            return true;
        }
        self.platform.warning(
            "Copy the property text you need and paste it elsewhere. Choose Discard to continue.",
        );
        false
    }

    /// The canvas can clear the selection after the inspector drew its row.
    /// Recover that text in the same pass, just like a row no longer drawn.
    pub(in crate::ui) fn settle_property_text(&mut self, ctx: &Context) {
        if self.property_text.edit.is_none() {
            return;
        }
        let pass = root_pass(ctx);
        let path = self
            .selected
            .and_then(|i| self.g.nodes.get(i))
            .map(|n| n.path.as_str());
        if let Some(edit) = self
            .property_text
            .edit
            .take_if(|e| e.pass != pass || path != Some(&e.path))
        {
            self.strand_property_edit(edit, "The inspector stopped showing it.");
            ctx.request_repaint();
        }
    }

    /// Keep unsaved text available even after Copy. The clipboard backend
    /// does not report whether the write succeeded.
    pub(in crate::ui) fn property_recovery(&mut self, ctx: &Context) {
        // A draft can first enter recovery after a focus transition.
        let input = ctx.input(|i| self.property_text.recovery_input(i));
        if self.property_text.unsaved.is_empty() {
            return;
        }
        let mut hint = false;
        let mut recovery_clicked = |button: Response| {
            if !button.clicked() {
                return false;
            }
            if button.clicked_by(PointerButton::Primary) {
                return true;
            }
            hint |= matches!(input, RecoveryInput::Rearming);
            matches!(input, RecoveryInput::Allow)
        };
        let mut chosen = None;
        TopBottomPanel::bottom("property-recovery")
            .frame(bottom_bar_frame())
            .show(ctx, |ui| {
                bottom_bar_fill(ui);
                // Keep both actions reachable even for a long paste, a
                // narrow window or several recovered edits.
                ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.3)
                    .show(ui, |ui| {
                        for (k, u) in self.property_text.unsaved.iter().enumerate() {
                            // A global scope keeps button IDs with this draft even
                            // when a preceding row disappears or two texts match.
                            ui.scope_builder(UiBuilder::new().id(u.id), |ui| {
                                ui.horizontal(|ui| {
                                    glyph(ui, Icon::Warning, tokens().warning);
                                    let copy = ui_button(ui, "Copy", ButtonVariant::Secondary)
                                        .on_hover_text(
                                        "Copy to clipboard. Verify the paste before discarding.",
                                    );
                                    let discard = ui_button(ui, "Discard", ButtonVariant::Ghost);
                                    if recovery_clicked(copy) {
                                        chosen = Some((k, true));
                                    }
                                    if recovery_clicked(discard) {
                                        chosen = Some((k, false));
                                    }
                                    ui.add(
                                        Label::new(format!(
                                            "Unsaved {} in {} · “{}”",
                                            u.key, u.path, u.text
                                        ))
                                        .truncate(),
                                    )
                                    .on_hover_text(&u.why);
                                });
                            });
                        }
                    });
            });
        if let Some((k, copy)) = chosen {
            if copy {
                ctx.copy_text(self.property_text.unsaved[k].text.clone());
            } else {
                self.property_text.unsaved.remove(k);
            }
        } else if hint {
            self.platform.notify(
                "Release the key and press it again to confirm, or click the button.",
                false,
            );
        }
    }

    fn property_owner(&self) -> Owner {
        Owner {
            right: self.ws.right,
            popup: self.inspector_popup,
            section: self.ws.inspector,
            view: self.ws.view(),
        }
    }

    /// Takes the inline edit when its inspector no longer shows it: hidden,
    /// switched to another panel or note, or not drawn since the last pass.
    fn settle_property_edit(&mut self, ctx: &Context, note: Option<&str>) {
        let (owner, pass) = (self.property_owner(), root_pass(ctx));
        let stale = self.property_text.edit.as_ref().is_some_and(|e| {
            !e.shown_since(pass) || e.owner != owner || note != Some(e.path.as_str())
        });
        if let Some(edit) = self.property_text.edit.take_if(|_| stale) {
            self.strand_property_edit(edit, "The inspector stopped showing it.");
        }
    }

    /// Gives an active property edit first refusal on Escape, before any
    /// shell shortcut can use the key to close Find or the inspector popup.
    /// Only an edit the inspector still shows this frame, by the same layout
    /// rules the panels use, in the same panel and holding the keyboard,
    /// takes it.
    pub(in crate::ui) fn cancel_property_edit(&mut self, ctx: &Context) -> bool {
        if self.property_text.edit.is_none() || !ctx.input(|i| i.key_pressed(Key::Escape)) {
            return false;
        }
        let g = self.g.clone();
        let note = self
            .selected
            .and_then(|i| g.nodes.get(i))
            .filter(|_| self.inspector_visible(ctx));
        self.settle_property_edit(ctx, note.map(|n| n.path.as_str()));
        let Some(edit) = &self.property_text.edit else {
            return false;
        };
        // egui drops focus on Escape before this runs, so last pass counts.
        let id = edit.id();
        let owned = ctx.memory(|m| m.has_focus(id) || m.had_focus_last_frame(id));
        if !edit.focus && !owned {
            return false;
        }
        let cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if cancel {
            self.property_text.edit = None;
        }
        cancel
    }

    /// Typed text that can't be saved here is kept with the reason, on screen
    /// until explicitly discarded and never put on the clipboard unasked.
    fn strand_property_edit(&mut self, edit: PropertyEdit, why: &str) {
        if edit.buffer == edit.original {
            return;
        }
        self.platform.warning(&format!(
            "Your change to {} was not saved. {why} Your text is kept at the bottom of the window.",
            edit.key
        ));
        let id = Id::new(("viro-property-recovery", self.property_text.next_recovery));
        self.property_text.next_recovery += 1;
        self.property_text.unsaved.push(Unsaved {
            id,
            path: edit.path,
            key: edit.key,
            text: edit.buffer,
            why: why.to_owned(),
        });
    }

    pub(in crate::ui) fn note_outline(&mut self, ui: &mut Ui, i: usize) {
        let g = self.g.clone();
        let n = &g.nodes[i];
        let headings = &n.info.headings;
        if headings.is_empty() {
            ui.label(RichText::new("This note has no headings.").color(tokens().secondary));
            return;
        }
        filter_field(ui, &mut self.nav.outline, "Filter headings");
        ui.add_space(4.);
        ui.spacing_mut().item_spacing = vec2(2., 1.);
        let query = self.nav.outline.to_lowercase();
        let mut hidden = usize::MAX;
        let mut count = 0;
        for (k, &pos) in headings.iter().enumerate() {
            let line = n.info.source[pos..].lines().next().unwrap_or_default();
            let title = line.trim_start_matches('#');
            let depth = line.len() - title.len();
            let title = title.trim();
            if depth > hidden && query.is_empty() {
                continue;
            }
            hidden = usize::MAX;
            if !query.is_empty() && !title.to_lowercase().contains(&query) {
                continue;
            }
            count += 1;
            let key = (n.path.clone(), pos);
            let folded = self.ws.folded.contains(&key);
            let can_fold = headings.get(k + 1).is_some_and(|&p| {
                n.info.source[p..]
                    .bytes()
                    .take_while(|&b| b == b'#')
                    .count()
                    > depth
            });
            let active = self.reader.visible_heading == Some(pos);
            let indent = depth.saturating_sub(1).min(5) as f32 * 12.;
            let bg = ui.painter().add(Shape::Noop);
            let row = ui.horizontal(|ui| {
                ui.add_space(indent);
                if can_fold && query.is_empty() {
                    if icon_button(
                        ui,
                        if folded {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        },
                        if folded {
                            "Expand headings"
                        } else {
                            "Collapse headings"
                        },
                    )
                    .clicked()
                        && !self.ws.folded.remove(&key)
                    {
                        self.ws.folded.insert(key);
                    }
                } else {
                    ui.add_space(28.);
                }
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                child.add(
                    Label::new(
                        RichText::new(title)
                            .font(if depth == 1 || active {
                                semibold(13.)
                            } else {
                                FontId::proportional(13.)
                            })
                            .color(if active {
                                tokens().lavender
                            } else if depth == 1 {
                                tokens().text
                            } else {
                                tokens().secondary
                            }),
                    )
                    .selectable(false)
                    .truncate(),
                );
                r.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        active,
                        title,
                    )
                });
                let r = r
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(title);
                if r.clicked() {
                    self.open_note(i, Some(pos), 0)
                }
                studio_context_menu(&r, 252., |ui| {
                    if ui_menu_item(ui, Some(Icon::Link), "Copy heading link", "", false, true)
                        .clicked()
                    {
                        ui.ctx()
                            .copy_text(format!("[[{}#{title}]]", n.path.trim_end_matches(".md")));
                        ui.close()
                    }
                    if ui_menu_item(
                        ui,
                        Some(Icon::Split),
                        "Open section in split",
                        "",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.open_note(i, Some(pos), 2);
                        ui.close();
                    }
                    if ui_menu_item(
                        ui,
                        Some(Icon::Copy),
                        "Copy section Markdown",
                        "",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        let end = headings[k + 1..]
                            .iter()
                            .copied()
                            .find(|&start| {
                                n.info.source[start..]
                                    .bytes()
                                    .take_while(|&b| b == b'#')
                                    .count()
                                    <= depth
                            })
                            .unwrap_or(n.info.source.len());
                        ui.ctx().copy_text(n.info.source[pos..end].to_string());
                        ui.close();
                    }
                    if ui_menu_item(
                        ui,
                        Some(Icon::Bookmark),
                        "Bookmark heading",
                        "",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.ws.bookmarks.push(Bookmark {
                            name: title.into(),
                            page: Place {
                                view: View::Note,
                                path: n.path.clone(),
                                mark: Some(pos),
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                        ui.close()
                    }
                });
                r
            });
            let rect = row.response.rect;
            if active || row.inner.hovered() || row.inner.has_focus() {
                ui.painter().set(
                    bg,
                    squircle::shape(
                        rect,
                        [radius_sm(); 4],
                        if active {
                            tokens().selected
                        } else {
                            tokens().hover
                        },
                        Stroke::NONE,
                    ),
                );
            }
            for d in 0..depth.saturating_sub(1).min(5) {
                ui.painter().vline(
                    rect.left() + 14. + d as f32 * 12.,
                    rect.y_range().expand(0.5),
                    Stroke::new(1_f32, tokens().border),
                );
            }
            if active {
                ui.painter().vline(
                    rect.left() + 1.,
                    rect.y_range().shrink(5.),
                    Stroke::new(2_f32, tokens().accent),
                );
            }
            if folded {
                hidden = depth;
            }
        }
        if count == 0 {
            ui.weak("No matching headings.");
        }
    }
}

#[derive(Default)]
pub(super) struct LinksHeightCache {
    graph: std::sync::Weak<Graph>,
    note: Option<usize>,
    ends: Vec<f32>,
}

impl LinksHeightCache {
    fn ends(&mut self, g: &Arc<Graph>, i: usize, incoming: bool) -> &[f32] {
        let same_graph = self.graph.ptr_eq(&Arc::downgrade(g));
        if !same_graph || self.note != Some(i) {
            self.graph = Arc::downgrade(g);
            self.note = Some(i);
            self.ends.clear();
            let list = if incoming {
                &g.nodes[i].incoming
            } else {
                &g.nodes[i].outgoing
            };
            self.ends.reserve(list.len());
            let mut total = 0_f32;
            for &j in list {
                let occ = if incoming {
                    g.occurrences.get(&(j, i)).map_or(0, Vec::len)
                } else {
                    0
                };
                total += 52. + occ as f32 * 86.;
                self.ends.push(total);
            }
        }
        &self.ends
    }
}

impl App {
    pub(in crate::ui) fn note_links(&mut self, ui: &mut Ui, i: usize, incoming: bool) {
        let g = self.g.clone();
        let n = &g.nodes[i];
        let list = if incoming { &n.incoming } else { &n.outgoing };
        if list.is_empty() {
            ui.label(
                RichText::new(if incoming {
                    "No notes link here yet."
                } else {
                    "This note has no outgoing links."
                })
                .color(tokens().secondary),
            );
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let width = ui.available_width();
        let slot = usize::from(incoming);
        let origin_y = ui.next_widget_position().y;
        let clip = ui.clip_rect();
        let scroll_top = (clip.top() - origin_y).max(0.);
        let scroll_bottom = (clip.bottom() - origin_y).max(0.);
        let (first_group, total_height, prefix_height) = {
            let ends = self.reader.links_cache[slot].ends(&g, i, incoming);
            let total = ends.last().copied().unwrap_or(0.);
            let first = ends.partition_point(|&end| end <= scroll_top);
            let prefix = first.checked_sub(1).map_or(0., |k| ends[k]);
            (first, total, prefix)
        };
        if prefix_height > 0. {
            ui.allocate_space(vec2(0., prefix_height));
        }
        let mut cursor_y = prefix_height;
        for &j in &list[first_group..] {
            if cursor_y > scroll_bottom {
                break;
            }
            let other = &g.nodes[j];
            let positions = g
                .occurrences
                .get(&if incoming { (j, i) } else { (i, j) })
                .map_or(&[][..], Vec::as_slice);
            let group_height = 52.
                + if incoming {
                    positions.len() as f32 * 86.
                } else {
                    0.
                };
            let group_end = cursor_y + group_height;
            let header_visible = cursor_y + 52. > scroll_top && cursor_y <= scroll_bottom;
            let header_rect = if header_visible {
                let (rect, r) = ui.allocate_exact_size(vec2(width, 52.), Sense::click());
                row_fill(ui, &r, false);
                r.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &other.title)
                });
                let mut header = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(6., 4.)))
                        .layout(Layout::top_down(Align::Min)),
                );
                header.spacing_mut().item_spacing = vec2(6., 0.);
                header.horizontal(|ui| {
                    glyph(
                        ui,
                        if other.kind == Kind::Ghost {
                            Icon::Warning
                        } else {
                            Icon::File
                        },
                        other.color(),
                    );
                    ui.add(
                        Label::new(
                            RichText::new(&other.title)
                                .font(semibold(14.))
                                .color(tokens().text),
                        )
                        .truncate()
                        .selectable(false),
                    );
                });
                let folder = other
                    .path
                    .rsplit_once('/')
                    .map_or("Root", |(folder, _)| folder);
                header.add(
                    Label::new(RichText::new(folder).size(12.).color(tokens().muted))
                        .truncate()
                        .selectable(false),
                );
                if r.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_ui(|ui| self.preview(ui, j))
                    .clicked()
                {
                    if j < g.notes {
                        self.open_note(j, None, commands::open_mode(ui.ctx()));
                    } else {
                        if other.kind == Kind::Ghost {
                            self.filters.ghosts = true;
                        }
                        if other.kind == Kind::Attachment {
                            self.filters.attachments = true;
                        }
                        self.show_graph(false);
                        self.jump(j, None)
                    }
                    return;
                }
                rect
            } else {
                ui.allocate_space(vec2(width, 52.)).1
            };
            if incoming && !positions.is_empty() {
                let occ_origin = cursor_y + 52.;
                let first_occ = ((scroll_top - occ_origin).max(0.) / 86.).floor() as usize;
                let first_occ = first_occ.min(positions.len());
                if first_occ > 0 {
                    ui.allocate_space(vec2(0., first_occ as f32 * 86.));
                }
                let mut rendered = first_occ;
                for &pos in &positions[first_occ..] {
                    let occ_y = occ_origin + rendered as f32 * 86.;
                    if occ_y > scroll_bottom {
                        break;
                    }
                    rendered += 1;
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 86.), Sense::click());
                    row_fill(ui, &r, false);
                    let mut body = ui.new_child(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(8., 6.)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    let info = &other.info;
                    let line = info.lines.partition_point(|&start| start <= pos);
                    r.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            ui.is_enabled(),
                            format!("{} · Line {line}", other.title),
                        )
                    });
                    let h = info.headings.partition_point(|&start| start <= pos);
                    let heading = if h == 0 {
                        "Introduction"
                    } else {
                        heading(&info.source[info.headings[h - 1]..])
                    };
                    body.add(
                        Label::new(
                            RichText::new(format!("L{line}  ·  {heading}"))
                                .font(medium(12.))
                                .color(tokens().secondary),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    let excerpt = backlink_excerpt(&info.source, pos, body.available_width());
                    let galley = body.fonts_mut(|f| f.layout_job(excerpt));
                    body.add(Label::new(galley).selectable(false));
                    if r.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&other.path)
                        .clicked()
                    {
                        self.open_note(j, Some(pos), commands::open_mode(ui.ctx()));
                        return;
                    }
                }
                let remaining_occ = positions.len() - rendered;
                if remaining_occ > 0 {
                    ui.allocate_space(vec2(0., remaining_occ as f32 * 86.));
                }
            }
            ui.painter().hline(
                header_rect.x_range(),
                ui.next_widget_position().y,
                Stroke::new(1_f32, tokens().border),
            );
            cursor_y = group_end;
        }
        let trailing = total_height - cursor_y;
        if trailing > 0. {
            ui.allocate_space(vec2(0., trailing));
        }
    }
}

// The index stores the opening bracket's byte offset. Use that exact occurrence
// so repeated references, aliases and multibyte text remain distinguishable.
fn backlink_excerpt(source: &str, pos: usize, width: f32) -> LayoutJob {
    let before = source[..pos].rsplit('\n').next().unwrap_or("");
    let tail = source[pos..].lines().next().unwrap_or("");
    let start = before.char_indices().rev().nth(23).map_or(0, |(p, _)| p);
    let end = if tail.starts_with("[[") {
        tail.find("]]").map(|p| p + 2)
    } else {
        tail.find("](").map(|p| p + 1)
    }
    .unwrap_or(tail.len());
    let mut job = LayoutJob::default();
    let mut add = |s: &str, color: Color32, bg: Color32| {
        job.append(
            s,
            0.,
            TextFormat {
                font_id: FontId::proportional(13.),
                line_height: Some(18.),
                color,
                background: bg,
                ..Default::default()
            },
        );
    };
    if start > 0 {
        add("…", tokens().muted, Color32::TRANSPARENT);
    }
    add(
        before[start..].trim_start(),
        tokens().secondary,
        Color32::TRANSPARENT,
    );
    add(
        &tail[..end].chars().take(132).collect::<String>(),
        tokens().lavender,
        tokens().purple_bg,
    );
    add(
        &tail[end..].chars().take(120).collect::<String>(),
        tokens().secondary,
        Color32::TRANSPARENT,
    );
    job.wrap.max_width = width.max(40.);
    job.wrap.max_rows = 3;
    job
}

#[test]
fn excerpt_highlights_exact_repeated_reference() {
    let src = "Été [[A]] puis [[A]]";
    let job = backlink_excerpt(src, src.rfind("[[").unwrap(), 230.);
    let hit = job
        .sections
        .iter()
        .find(|s| s.format.color == tokens().lavender)
        .unwrap();
    assert_eq!(&job.text[hit.byte_range.clone()], "[[A]]");
    assert_eq!(hit.byte_range.end, src.len());
}

#[cfg(test)]
mod property_tests {
    use super::*;
    use eframe::egui::{Event, OutputCommand, PointerButton, RawInput};

    const SOURCE: &str = "---\nstatus: todo\nother: x\n---\n# N\n";

    struct Shell {
        _fixture: crate::fixture::Fixture,
        root: std::path::PathBuf,
        ctx: Context,
        app: App,
        /// Clipboard requests emitted by the frames so far.
        copied: Vec<String>,
    }

    impl Shell {
        fn new() -> Self {
            let fixture = crate::fixture::Fixture::new();
            let root = fixture.0.join("space");
            std::fs::create_dir(&root).unwrap();
            let store = crate::ui::storage::Store::at(&root, &fixture.0).unwrap();
            store.create("N.md", SOURCE).unwrap();
            let ctx = Context::default();
            let mut app = App::new(root.clone(), &ctx);
            app.author.reopen_from(Ok(store));
            let mut s = Self {
                _fixture: fixture,
                root,
                ctx,
                app,
                copied: Vec::new(),
            };
            s.app.g = s.graph(&["N.md"]);
            s.app.open_note(0, None, 0);
            s
        }
        /// The index of these notes as they are on disk.
        fn graph(&self, names: &[&str]) -> Arc<Graph> {
            let files: crate::parse::Files = names
                .iter()
                .map(|name| {
                    let text = std::fs::read_to_string(self.root.join(name)).unwrap();
                    (
                        (*name).into(),
                        crate::parse::File {
                            stamp: (std::time::UNIX_EPOCH, 0),
                            data: Some(crate::parse::scan(&text)),
                        },
                    )
                })
                .collect();
            Arc::new(Graph::build(&files))
        }
        /// Delivers a new index through the shell's own update path, which
        /// rebinds the workspace and replaces the Reader.
        fn refresh(&mut self, names: &[&str]) {
            let g = self.graph(names);
            self.app.feed.publish(crate::watch::Update {
                graph: Some(g),
                error: String::new(),
                media_changed: false,
            });
            self.app.load(&self.ctx);
        }
        /// One frame in the shell's order: shortcuts first, then the inspector.
        fn frame(&mut self, events: Vec<Event>, inspector: bool) -> FullOutput {
            let app = &mut self.app;
            let focused = events
                .iter()
                .rev()
                .find_map(|event| match event {
                    Event::WindowFocused(focused) => Some(*focused),
                    _ => None,
                })
                .unwrap_or_else(|| self.ctx.input(|i| i.raw.focused));
            let out = self.ctx.run(
                RawInput {
                    focused,
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320., 820.))),
                    ..Default::default()
                },
                |ctx| {
                    app.shortcuts(ctx);
                    app.property_recovery(ctx);
                    if app.ws.view() == View::Graph {
                        app.panels(ctx);
                        CentralPanel::default().show(ctx, |ui| app.canvas(ui));
                    } else if inspector {
                        let i = app.selected.unwrap_or(0);
                        CentralPanel::default().show(ctx, |ui| app.note_properties(ui, i));
                    }
                    app.settle_property_text(ctx);
                },
            );
            self.copied
                .extend(out.platform_output.commands.iter().filter_map(|c| match c {
                    OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                }));
            out
        }
        fn key(&mut self, key: Key) {
            self.frame(vec![key_event(key), release(key)], true);
        }
        /// A press and release of the pointer far from any row.
        fn click_away(&mut self) {
            self.click(pos2(440., 610.));
        }
        fn click(&mut self, pos: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos), button(true)], true);
            self.frame(vec![button(false)], true);
        }
        fn label_pos(&mut self, label: &str, index: usize) -> Pos2 {
            let out = self.frame(vec![], true);
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .nth(index)
                .unwrap_or_else(|| panic!("missing {label} {index}"))
        }
        fn click_label(&mut self, label: &str) {
            let pos = self.label_pos(label, 0);
            self.click(pos);
        }
        fn focus_label(&mut self, label: &str, index: usize) -> Id {
            let pos = self.label_pos(label, index);
            for _ in 0..12 {
                self.key(Key::Tab);
                self.frame(vec![], true);
                let Some(id) = self.ctx.memory(|m| m.focused()) else {
                    continue;
                };
                if self
                    .ctx
                    .read_response(id)
                    .is_some_and(|r| r.sense == Sense::click() && r.rect.contains(pos))
                {
                    return id;
                }
            }
            panic!("couldn't focus {label} {index}");
        }
        fn with_recovery() -> Self {
            let mut s = Self::new();
            for text in ["same", "same", "last"] {
                s.start("todo");
                s.edit().unwrap().buffer = text.into();
                s.frame(vec![], false);
            }
            s.frame(vec![], true);
            assert_eq!(s.app.property_text.unsaved.len(), 3);
            s
        }
        /// Starts editing `status` as a click would, then focuses the field.
        fn start(&mut self, original: &str) {
            let owner = self.app.property_owner();
            self.app.property_text.edit = Some(PropertyEdit::new(
                "N.md",
                "status",
                original,
                self.ctx.cumulative_pass_nr(),
                owner,
            ));
            self.frame(vec![], true);
            self.frame(vec![], true);
        }
        /// Puts the keyboard back in the field, as clicking it does.
        fn refocus(&mut self) {
            self.edit().unwrap().focus = true;
            self.frame(vec![], true);
            self.frame(vec![], true);
        }
        fn type_text(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.into())], true);
        }
        fn edit(&mut self) -> Option<&mut PropertyEdit> {
            self.app.property_text.edit.as_mut()
        }
        fn assert_recovery(&self, expected: &str) {
            assert!(self.copied.is_empty());
            let saved = &self.app.property_text.unsaved;
            assert_eq!(saved.len(), 1);
            assert_eq!(saved[0].path, "N.md");
            assert_eq!(saved[0].key, "status");
            assert_eq!(saved[0].text, expected);
        }
        fn assert_exit_blocked(&mut self) {
            let out = self.ctx.run(RawInput::default(), |ctx| {
                self.app.handle_close_request(ctx)
            });
            assert!(out.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|cmd| matches!(cmd, ViewportCommand::CancelClose)));
            self.app.pending_root = Some(self._fixture.0.join("next"));
            assert!(!self.app.drafts_ready_to_leave(&self.ctx));
            assert!(self.app.pending_root.is_none());
        }
        fn draft(&self) -> Option<&str> {
            self.app.author.draft_text("N.md")
        }
        fn disk(&self) -> String {
            std::fs::read_to_string(self.root.join("N.md")).unwrap()
        }
        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.root.join(name), text).unwrap()
        }
        fn set_draft(&mut self, value: &str) {
            self.app
                .edit_frontmatter("N.md", false, |s| {
                    frontmatter::set_or_insert_scalar(s, "status", value)
                })
                .unwrap();
        }
    }

    fn key_event(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn release(key: Key) -> Event {
        let mut event = key_event(key);
        if let Event::Key { pressed, .. } = &mut event {
            *pressed = false;
        }
        event
    }

    fn repeat(key: Key) -> Event {
        let mut event = key_event(key);
        if let Event::Key { repeat, .. } = &mut event {
            *repeat = true;
        }
        event
    }

    #[test]
    fn a_held_enter_cannot_accept_a_conflict() {
        let mut s = Shell::new();
        s.start("todo");
        s.type_text("X");
        let typed = s.edit().unwrap().buffer.clone();
        s.set_draft("blocked");
        // egui computes repeat from key state, even if the backend didn't.
        for _ in 0..5 {
            s.frame(vec![key_event(Key::Enter)], true);
            let edit = s.edit().expect("confirmation is still pending");
            assert!(edit.conflict);
            assert_eq!(edit.buffer, typed);
            assert_eq!(s.draft(), Some(SOURCE.replace("todo", "blocked").as_str()));
        }
        s.frame(vec![release(Key::Enter)], true);
        s.key(Key::Enter);
        assert!(s.edit().is_none());
        assert_eq!(s.draft(), Some(SOURCE.replace("todo", &typed).as_str()));
    }

    #[test]
    fn recovery_copy_requires_a_fresh_press_and_keeps_all_text() {
        for key in [Key::Enter, Key::Space] {
            let mut s = Shell::with_recovery();
            s.focus_label("Copy", 0);
            for _ in 0..4 {
                s.frame(vec![key_event(key)], true);
            }
            assert_eq!(s.copied, ["same"]);
            assert_eq!(s.app.property_text.unsaved.len(), 3);
            s.frame(vec![release(key)], true);
            s.key(key);
            assert_eq!(s.copied, ["same", "same"]);
            assert_eq!(s.app.property_text.unsaved.len(), 3);
        }
    }

    #[test]
    fn recovery_discard_never_transfers_focus_or_accepts_repeat() {
        for key in [Key::Enter, Key::Space] {
            let mut s = Shell::with_recovery();
            let first = s.focus_label("Discard", 0);
            let second = s.focus_label("Discard", 1);
            assert_ne!(first, second);
            s.ctx.memory_mut(|m| m.request_focus(first));
            s.frame(vec![key_event(key)], true);
            assert_eq!(s.app.property_text.unsaved.len(), 2);
            for _ in 0..3 {
                s.frame(vec![key_event(key)], true);
            }
            assert_eq!(s.app.property_text.unsaved.len(), 2);
            assert_eq!(s.focus_label("Discard", 0), second);
            // Even after deliberately moving focus, the key is still down.
            s.frame(vec![key_event(key)], true);
            assert_eq!(s.app.property_text.unsaved.len(), 2);
            s.frame(vec![release(key)], true);
            s.key(key);
            s.assert_recovery("last");
        }
    }

    #[test]
    fn recovery_held_key_cannot_activate_another_draft_after_refocus() {
        for key in [Key::Enter, Key::Space] {
            for (action, row) in [("Copy", 2), ("Discard", 1)] {
                let mut s = Shell::with_recovery();
                let first = s.app.property_text.unsaved[0].id;
                s.focus_label("Copy", 0);
                s.frame(vec![key_event(key)], true);
                s.focus_label(action, row);
                s.frame(vec![key_event(key)], true);
                assert_eq!(s.copied, ["same"]);
                assert_eq!(s.app.property_text.unsaved.len(), 3);

                s.frame(vec![release(key), Event::WindowFocused(false)], true);
                s.frame(vec![Event::WindowFocused(true)], true);
                for _ in 0..3 {
                    s.frame(vec![repeat(key)], true);
                }
                assert_eq!(s.copied, ["same"]);
                assert_eq!(s.app.property_text.unsaved.len(), 3);
                assert!(s
                    .app
                    .platform
                    .toast_text()
                    .unwrap()
                    .contains("press it again"));
                assert!(!s.app.drafts_ready_to_leave(&s.ctx));

                s.frame(vec![release(key)], true);
                s.key(key);
                if action == "Copy" {
                    assert_eq!(s.copied, ["same", "last"]);
                    assert_eq!(s.app.property_text.unsaved.len(), 3);
                } else {
                    assert_eq!(s.copied, ["same"]);
                    assert_eq!(s.app.property_text.unsaved.len(), 2);
                    assert_eq!(s.app.property_text.unsaved[0].id, first);
                    assert_eq!(s.app.property_text.unsaved[1].text, "last");
                }
                s.assert_exit_blocked();
            }
        }
    }

    #[test]
    fn recovery_first_draft_after_refocus_rejects_a_held_key() {
        let mut s = Shell::new();
        s.app.show_graph(false);
        s.app.ws.inspector = 4;
        s.app.frame.pos = vec![Vec2::ZERO];
        s.app.frame.pinned = vec![false];
        s.app.sync();
        s.start("todo");
        s.type_text("X");
        let typed = s.edit().unwrap().buffer.clone();
        s.set_draft("blocked");
        s.key(Key::Enter);
        assert!(s.edit().unwrap().conflict);

        s.frame(vec![key_event(Key::Space)], true);
        s.frame(vec![release(Key::Space), Event::WindowFocused(false)], true);
        s.frame(vec![Event::WindowFocused(true)], true);
        assert!(s.app.property_text.unsaved.is_empty());
        s.click_away();
        s.assert_recovery(&typed);
        s.focus_label("Discard", 0);
        s.frame(vec![repeat(Key::Space)], true);
        s.assert_recovery(&typed);
        s.frame(vec![release(Key::Space)], true);
        s.key(Key::Space);
        assert!(s.app.property_text.unsaved.is_empty());
    }

    #[test]
    fn recovery_ignores_keys_in_a_focus_transition_and_requires_a_new_cycle() {
        for key in [Key::Enter, Key::Space] {
            let mut s = Shell::with_recovery();
            s.focus_label("Discard", 0);
            let lost = Event::WindowFocused(false);
            let gained = Event::WindowFocused(true);
            for events in [
                vec![lost.clone(), release(key), gained.clone(), repeat(key)],
                vec![repeat(key), lost.clone(), gained.clone(), release(key)],
                vec![lost, gained, repeat(key), release(key)],
            ] {
                s.frame(events, true);
                assert_eq!(s.app.property_text.unsaved.len(), 3);
            }
            // A stray release alone is insufficient. A complete tap re-arms
            // the button, and only the subsequent press may activate it.
            s.frame(vec![release(key)], true);
            s.key(key);
            assert_eq!(s.app.property_text.unsaved.len(), 3);
            // Cycling Enter must not authorize a held Space or vice versa.
            let other = if key == Key::Enter {
                Key::Space
            } else {
                Key::Enter
            };
            s.frame(vec![repeat(other)], true);
            assert_eq!(s.app.property_text.unsaved.len(), 3);
            s.key(key);
            assert_eq!(s.app.property_text.unsaved.len(), 2);
            assert!(s.copied.is_empty());
        }
    }

    #[test]
    fn recovery_pointer_click_still_works_during_a_repeat_after_refocus() {
        for (key, action) in [(Key::Enter, "Copy"), (Key::Space, "Discard")] {
            let mut s = Shell::with_recovery();
            s.focus_label("Copy", 2);
            s.frame(vec![key_event(key)], true);
            s.frame(vec![Event::WindowFocused(false), release(key)], true);
            s.frame(vec![Event::WindowFocused(true)], true);
            let pos = s.label_pos(action, 0);
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            s.frame(vec![Event::PointerMoved(pos), click(true)], true);
            s.frame(vec![repeat(key), click(false)], true);
            if action == "Copy" {
                assert_eq!(s.copied, ["last", "same"]);
                assert_eq!(s.app.property_text.unsaved.len(), 3);
            } else {
                assert_eq!(s.copied, ["last"]);
                assert_eq!(s.app.property_text.unsaved.len(), 2);
            }
        }
    }

    #[test]
    fn blank_canvas_click_keeps_conflicted_text_until_explicit_discard() {
        for action in ["Copy", "Discard"] {
            let mut s = Shell::new();
            s.app.show_graph(false);
            s.app.ws.inspector = 4;
            s.app.frame.pos = vec![Vec2::ZERO];
            s.app.frame.pinned = vec![false];
            s.app.sync();
            s.start("todo");
            s.type_text("X");
            let typed = s.edit().unwrap().buffer.clone();
            assert_ne!(typed, "todo");
            s.set_draft("blocked");
            s.key(Key::Enter);
            assert!(s.edit().unwrap().conflict);
            s.frame(vec![], true);
            s.click_away();
            assert_eq!(s.app.selected, None);
            assert!(s.edit().is_none());
            s.assert_recovery(&typed);
            assert!(!s.app.drafts_ready_to_leave(&s.ctx));
            s.click_label(action);
            if action == "Copy" {
                assert_eq!(s.app.property_text.unsaved[0].text, typed);
                s.assert_exit_blocked();
                s.click_label("Discard");
                assert_eq!(s.copied, [typed]);
            } else {
                assert!(s.copied.is_empty());
            }
            assert!(s.app.property_text.unsaved.is_empty());
            assert_eq!(s.draft(), Some(SOURCE.replace("todo", "blocked").as_str()));
            assert_eq!(s.disk(), SOURCE);
        }
    }

    #[test]
    fn close_and_space_switch_checkpoint_text_or_stop_for_a_conflict() {
        for switch in [false, true] {
            for conflict in [false, true] {
                let mut s = Shell::new();
                s.start("todo");
                s.type_text("X");
                let typed = s.edit().unwrap().buffer.clone();
                assert_ne!(typed, "todo");
                if conflict {
                    s.set_draft("blocked");
                }
                if switch {
                    let next = s._fixture.0.join("next");
                    std::fs::create_dir(&next).unwrap();
                    s.app.pending_root = Some(next.clone());
                    if s.app.drafts_ready_to_leave(&s.ctx) {
                        s.app.finish_switch(&s.ctx);
                    }
                    assert!(s.app.pending_root.is_none());
                    assert_eq!(s.app.root == next, !conflict);
                } else {
                    let out = s
                        .ctx
                        .run(RawInput::default(), |ctx| s.app.handle_close_request(ctx));
                    let stopped = out.viewport_output[&ViewportId::ROOT]
                        .commands
                        .iter()
                        .any(|cmd| matches!(cmd, ViewportCommand::CancelClose));
                    assert_eq!(stopped, conflict);
                }
                if conflict {
                    let edit = s.edit().unwrap();
                    assert!(edit.conflict);
                    assert_eq!(edit.buffer, typed);
                    assert!(!s.app.drafts_ready_to_leave(&s.ctx));
                    assert_eq!(s.draft(), Some(SOURCE.replace("todo", "blocked").as_str()));
                } else {
                    assert!(s.edit().is_none());
                    s.app.author.release();
                    let store = crate::ui::storage::Store::at(&s.root, &s._fixture.0).unwrap();
                    let recovered = store.recover().unwrap();
                    assert_eq!(recovered.drafts.len(), 1);
                    assert_eq!(recovered.drafts[0].text, SOURCE.replace("todo", &typed));
                }
                assert_eq!(s.disk(), SOURCE);
            }
        }
    }

    #[test]
    fn escape_on_resize_goes_to_find_and_recovers_the_hidden_edit() {
        let mut s = Shell::new();
        s.app.ws.inspector = 4;
        s.app.reader.find_open = true;
        s.start("todo");
        s.type_text("X");
        let typed = s.edit().unwrap().buffer.clone();
        let _ = s.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(610., 700.))),
                events: vec![key_event(Key::Escape)],
                ..Default::default()
            },
            |ctx| {
                s.app.shortcuts(ctx);
                s.app.panels(ctx);
                s.app.settle_property_text(ctx);
            },
        );
        assert!(!s.app.inspector_docks);
        assert!(!s.app.reader.find_open);
        s.assert_recovery(&typed);
    }

    #[test]
    fn escape_cancels_even_when_find_or_the_popup_would_take_it() {
        for popup in [false, true] {
            let mut s = Shell::new();
            s.app.reader.find_open = !popup;
            s.app.inspector_popup = popup;
            s.start("todo");
            s.type_text("X");
            let typed = s.edit().map(|e| e.buffer.clone()).unwrap();
            assert_ne!(typed, "todo", "typing reached the field");
            s.key(Key::Escape);
            s.frame(vec![], true);
            assert!(s.edit().is_none(), "popup {popup}");
            // The edit took Escape; Find and the popup stay open.
            assert_eq!(s.app.reader.find_open, !popup);
            assert_eq!(s.app.inspector_popup, popup);
            assert_eq!(s.draft(), None);
            assert!(!s.app.author.dirty("N.md"));
            assert_eq!(s.disk(), SOURCE);
            assert!(s.copied.is_empty());
        }
    }

    #[test]
    fn enter_commits_to_the_draft_only() {
        let mut s = Shell::new();
        s.app.reader.find_open = true;
        s.start("todo");
        s.type_text("X");
        let typed = s.edit().map(|e| e.buffer.clone()).unwrap();
        s.key(Key::Enter);
        assert!(s.edit().is_none());
        assert_eq!(s.draft(), Some(SOURCE.replace("todo", &typed).as_str()));
        assert_eq!(s.disk(), SOURCE);
    }

    #[test]
    fn a_hidden_inspector_hands_back_its_stale_edit() {
        let mut s = Shell::new();
        s.app.inspector_popup = true;
        s.start("todo");
        s.edit().unwrap().buffer = "typed".into();
        // The popup closes for a while without the inspector being drawn.
        s.app.inspector_popup = false;
        s.frame(vec![], false);
        s.frame(vec![], false);
        s.app.inspector_popup = true;
        s.frame(vec![], true);
        assert!(s.edit().is_none());
        assert_eq!(s.draft(), None);
        assert_eq!(s.disk(), SOURCE);
        s.assert_recovery("typed");
        assert!(s.app.platform.toast_text().unwrap().contains("not saved"));
    }

    /// Hiding the inspector ends its edit at once, so the very next Escape
    /// goes to the shell instead of a field that is no longer drawn.
    #[test]
    fn escape_after_the_inspector_hides_goes_to_the_shell() {
        let mut s = Shell::new();
        s.app.inspector_popup = true;
        s.app.reader.find_open = true;
        s.start("todo");
        s.type_text("X");
        let typed = s.edit().map(|e| e.buffer.clone()).unwrap();
        s.app.inspector_popup = false;
        s.frame(vec![key_event(Key::Escape)], false);
        assert!(s.edit().is_none());
        assert!(!s.app.reader.find_open, "Escape closed Find");
        s.assert_recovery(&typed);
        assert_eq!(s.draft(), None);
    }

    #[test]
    fn a_newer_value_is_never_overwritten_by_a_stale_edit() {
        // Unchanged input commits nothing even after the shown value moved on.
        let mut s = Shell::new();
        s.start("todo");
        s.set_draft("blocked");
        s.frame(vec![], true);
        s.key(Key::Enter);
        assert!(s.edit().is_none());
        assert_eq!(s.draft(), Some(SOURCE.replace("todo", "blocked").as_str()));

        // Changed input is refused with the typed text kept; a second Enter
        // replaces the value the user has now been shown.
        let mut s = Shell::new();
        s.start("todo");
        s.edit().unwrap().buffer = "done".into();
        s.set_draft("blocked");
        // An unrelated body edit in the same draft must survive.
        s.app
            .edit_frontmatter("N.md", false, |src| Ok(format!("{src}more\n")))
            .unwrap();
        let blocked = format!("{}more\n", SOURCE.replace("todo", "blocked"));
        s.key(Key::Enter);
        assert_eq!(s.draft(), Some(blocked.as_str()));
        let edit = s.edit().expect("typed text is kept");
        assert_eq!(edit.buffer, "done");
        assert!(edit.notice.as_deref().unwrap().contains("blocked"));
        s.frame(vec![], true);
        s.key(Key::Enter);
        assert!(s.edit().is_none());
        assert_eq!(
            s.draft(),
            Some(format!("{}more\n", SOURCE.replace("todo", "done")).as_str())
        );
        assert_eq!(s.disk(), SOURCE);
    }

    /// After a conflict, Tab, a click elsewhere or switching rows leave the
    /// newer value alone; only Enter against the value now shown replaces it.
    #[test]
    fn a_conflict_is_replaced_only_by_enter() {
        let mut s = Shell::new();
        s.app.reader.find_open = true;
        s.start("todo");
        s.edit().unwrap().buffer = "done".into();
        s.set_draft("blocked");
        s.key(Key::Enter);
        let blocked = SOURCE.replace("todo", "blocked");
        assert_eq!(s.draft(), Some(blocked.as_str()));
        assert!(s.edit().unwrap().conflict);
        s.frame(vec![], true);

        let id = s.edit().unwrap().id();
        let focused = |s: &Shell| s.ctx.memory(|m| m.has_focus(id));
        assert!(focused(&s));
        s.key(Key::Tab);
        s.frame(vec![], true);
        s.frame(vec![], true);
        assert!(!focused(&s), "Tab moved the keyboard on");
        assert_eq!(s.draft(), Some(blocked.as_str()), "Tab");
        assert_eq!(s.edit().expect("still on screen").buffer, "done");
        // Without the keyboard the field leaves Escape to the shell.
        s.key(Key::Escape);
        assert!(!s.app.reader.find_open);
        assert!(s.edit().is_some());

        s.refocus();
        assert!(focused(&s));
        s.click_away();
        s.frame(vec![], true);
        assert!(!focused(&s), "the click took the keyboard");
        assert_eq!(s.draft(), Some(blocked.as_str()), "pointer blur");
        assert_eq!(s.edit().expect("still on screen").buffer, "done");

        s.refocus();
        let owner = s.app.property_owner();
        let pass = s.ctx.cumulative_pass_nr();
        let other = PropertyEdit::new("N.md", "other", "x", pass, owner);
        assert!(switch_property(&mut s.app.property_text.edit, other).is_none());
        assert_eq!(s.edit().unwrap().key, "status", "switching rows");
        s.frame(vec![], true);
        s.frame(vec![], true);
        assert_eq!(s.draft(), Some(blocked.as_str()), "switching rows");

        // A further change after the notice is caught by Enter as well.
        s.set_draft("waiting");
        s.key(Key::Enter);
        let waiting = SOURCE.replace("todo", "waiting");
        assert_eq!(s.draft(), Some(waiting.as_str()));
        let edit = s.edit().expect("typed text is kept");
        assert_eq!(edit.buffer, "done");
        assert!(edit.notice.as_deref().unwrap().contains("waiting"));
        s.frame(vec![], true);
        s.key(Key::Enter);
        assert!(s.edit().is_none());
        assert_eq!(s.draft(), Some(SOURCE.replace("todo", "done").as_str()));
        assert_eq!(s.disk(), SOURCE);
        assert!(s.copied.is_empty());
    }

    /// The shell replaces the Reader on every index update; an edit of the
    /// note it still shows survives that, and is checked again on commit.
    #[test]
    fn an_index_refresh_keeps_the_edit_of_its_note() {
        // An unrelated note joins the index while a value is typed.
        let mut s = Shell::new();
        s.start("todo");
        s.type_text("X");
        let typed = s.edit().map(|e| e.buffer.clone()).unwrap();
        s.write("Other.md", "# Other\n");
        s.refresh(&["N.md", "Other.md"]);
        assert_eq!(s.app.g.notes, 2);
        s.frame(vec![], true);
        assert_eq!(s.edit().map(|e| e.buffer.clone()), Some(typed.clone()));
        s.key(Key::Enter);
        assert!(s.edit().is_none());
        assert_eq!(s.draft(), Some(SOURCE.replace("todo", &typed).as_str()));

        // The note itself changed on disk: Enter reports it instead of writing.
        let mut s = Shell::new();
        s.start("todo");
        s.type_text("X");
        let blocked = SOURCE.replace("todo", "blocked");
        s.write("N.md", &blocked);
        s.refresh(&["N.md"]);
        s.frame(vec![], true);
        s.key(Key::Enter);
        let edit = s.edit().expect("typed text is kept");
        assert_eq!(edit.buffer, typed);
        assert!(edit.conflict);
        assert!(edit.notice.as_deref().unwrap().contains("blocked"));
        assert_eq!(s.draft(), Some(blocked.as_str()));
        assert_eq!(s.disk(), blocked);

        // The field became read-only or vanished: the typed text comes back.
        for changed in [
            "---\nstatus: [a]\nother: x\n---\n# N\n",
            "---\nother: x\n---\n# N\n",
        ] {
            let mut s = Shell::new();
            s.start("todo");
            s.type_text("X");
            s.write("N.md", changed);
            s.refresh(&["N.md"]);
            s.frame(vec![], true);
            assert!(s.edit().is_none(), "{changed:?}");
            s.assert_recovery(&typed);
            assert!(s.app.platform.toast_text().unwrap().contains("not saved"));
            assert_eq!(s.draft(), None);
            assert_eq!(s.disk(), changed);
        }
    }

    #[test]
    fn nested_rows_never_edit_the_top_level_field() {
        let src = "---\nmeta:\n  status: inner\nstatus: outer\n---\n";
        let cache = PropertyCache::build("N.md", Version::Draft(0, 0), true, src);
        let rows: Vec<_> = cache
            .rows
            .iter()
            .map(|(k, v, t)| (k.as_str(), v.as_str(), cache.target(*t)))
            .collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].0, "status");
        assert_eq!(rows[1].1, "inner");
        assert_eq!(rows[1].2, Some(Err(frontmatter::NESTED)));
        assert_eq!(rows[2].2, Some(Ok(("status", "outer"))));
    }

    /// A writable row shows exactly the key and decoded value it writes.
    #[test]
    fn rows_name_the_key_they_edit() {
        let src = "---\napp:status: todo\napp: x\nq: \"say \\\"hi\\\"\"\nlist: [a]\n---\n";
        let cache = PropertyCache::build("N.md", Version::Draft(0, 0), true, src);
        let rows: Vec<_> = cache
            .rows
            .iter()
            .map(|(k, v, t)| (k.as_str(), v.as_str(), cache.target(*t)))
            .collect();
        assert_eq!(
            rows[0],
            ("app:status", "todo", Some(Ok(("app:status", "todo"))))
        );
        assert_eq!(rows[1], ("app", "x", Some(Ok(("app", "x")))));
        assert_eq!(rows[2], ("q", "say \"hi\"", Some(Ok(("q", "say \"hi\"")))));
        assert_eq!(rows[3].0, "list");
        assert!(matches!(rows[3].2, Some(Err(_))));
    }
}
