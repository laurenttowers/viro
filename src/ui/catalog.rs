//! Global preferences contain only vault identities and profile associations.
use super::*;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: PathBuf,
    name: String,
    favorite: bool,
    icon: String,
    color: [u8; 3],
    profile: String,
}
impl Entry {
    fn fresh(path: PathBuf, profile: String) -> Self {
        Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .chars()
                .take(80)
                .collect(),
            path,
            profile,
            icon: "◆".into(),
            color: [177, 153, 246],
            favorite: false,
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u8,
    startup: Option<PathBuf>,
    default_profile: String,
    entries: Vec<Entry>,
}
impl Default for Catalog {
    fn default() -> Self {
        Self {
            version: 1,
            startup: None,
            default_profile: "default".into(),
            entries: Vec::new(),
        }
    }
}
impl Catalog {
    fn valid(&self) -> bool {
        self.version == 1
            && self.entries.len() <= 64
            && self
                .entries
                .iter()
                .map(|e| &e.path)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.entries.len()
            && self.default_profile.parse::<cache::Profile>().is_ok()
            && self
                .startup
                .as_ref()
                .is_none_or(|p| self.entries.iter().any(|e| &e.path == p))
            && self.entries.iter().all(|e| {
                e.path.is_absolute()
                    && e.profile.parse::<cache::Profile>().is_ok()
                    && e.name.len() <= 320
                    && e.icon.len() <= 16
            })
    }
    fn remember(&mut self, root: &Path) {
        let Ok(path) = root.canonicalize() else {
            return;
        };
        let e = if let Some(i) = self.entries.iter().position(|e| e.path == path) {
            self.entries.remove(i)
        } else {
            Entry::fresh(path, self.default_profile.clone())
        };
        self.entries.insert(0, e);
        if self.entries.len() > 64 {
            let pos = self
                .entries
                .iter()
                .rposition(|e| !e.favorite && Some(&e.path) != self.startup.as_ref())
                .unwrap_or(0);
            self.entries.remove(pos);
        }
    }
}
fn load(file: &Path) -> Result<Catalog, &'static str> {
    match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Catalog::default()),
        Ok(_) => platform::read_json::<Catalog>(file, 256 * 1024).and_then(|c| {
            if c.valid() {
                Ok(c)
            } else {
                Err("unsupported catalog")
            }
        }),
        Err(_) => Err("catalog unavailable"),
    }
}
fn location(root: &Path) -> Option<PathBuf> {
    cache::catalog(root)
}
pub(crate) fn startup(root: &mut PathBuf, explicit: bool) -> cache::Profile {
    let file = if explicit {
        location(root)
    } else {
        cache::global_catalog()
    };
    let Some(c) = file.and_then(|p| load(&p).ok()) else {
        return Default::default();
    };
    selected_profile(c, root, explicit)
}
/// Without an explicit vault, opens the startup vault, else the most recent one.
fn selected_profile(c: Catalog, root: &mut PathBuf, explicit: bool) -> cache::Profile {
    if !explicit {
        if let Some(p) = c
            .startup
            .iter()
            .chain(c.entries.iter().map(|e| &e.path))
            .find(|p| p.is_dir())
        {
            *root = p.clone()
        }
    }
    let canonical = root.canonicalize().ok();
    c.entries
        .iter()
        .find(|e| Some(&e.path) == canonical.as_ref())
        .map_or(c.default_profile.as_str(), |e| &e.profile)
        .parse()
        .unwrap_or_default()
}
#[derive(Default)]
pub(super) struct Editor {
    file: PathBuf,
    previous: Catalog,
    draft: Catalog,
    error: Option<&'static str>,
}
impl Editor {
    pub(super) fn dirty(&self) -> bool {
        self.previous != self.draft
    }
    pub(super) fn error(&self) -> Option<&'static str> {
        self.error
    }
    pub(super) fn discard(&mut self) {
        self.draft = self.previous.clone();
        self.error = None;
    }
    #[cfg(test)]
    pub(super) fn open_at_for_test(file: PathBuf, root: &Path) -> Self {
        let mut editor = Self {
            file,
            ..Default::default()
        };
        editor.draft.remember(root);
        editor
    }
    pub(super) fn available(&self) -> bool {
        !self.draft.entries.is_empty()
    }
    pub(super) fn open(root: &Path, remember: bool) -> Self {
        let mut editor = Self::default();
        if let Some(file) = location(root) {
            editor.file = file;
            match load(&editor.file) {
                Ok(c) => {
                    editor.previous = c.clone();
                    editor.draft = c;
                    if remember {
                        editor.draft.remember(root);
                        if editor.draft != editor.previous {
                            editor.error = editor.save().err();
                        }
                    }
                }
                Err(e) => editor.error = Some(e),
            }
        } else {
            editor.error = Some("catalog unavailable")
        }
        editor
    }
    pub(super) fn save(&mut self) -> Result<(), &'static str> {
        let result = self.save_inner();
        self.error = result.err();
        result
    }
    fn save_inner(&mut self) -> Result<(), &'static str> {
        if !self.draft.valid() {
            if self.draft.entries.iter().enumerate().any(|(i, e)| {
                self.draft.entries[..i]
                    .iter()
                    .any(|other| other.path == e.path)
            }) {
                return Err("This folder is already in the catalog.");
            }
            return Err("check profile names and space labels");
        }
        let _writer = cache::acquire(self.file.clone())
            .map_err(|_| "another window is saving the catalog")?;
        if load(&self.file)? != self.previous {
            return Err("catalog changed in another window. Reload before editing");
        }
        let data = serde_json::to_vec(&self.draft).map_err(|_| "cannot encode catalog")?;
        if data.len() > 256 * 1024 {
            return Err("catalog is too large");
        }
        cache::replace(&self.file, |out| out.write_all(&data))
            .map_err(|_| "cannot save catalog")?;
        self.previous = self.draft.clone();
        Ok(())
    }
}
/// Keyboard space and profile picker state (palette mode 4).
#[derive(Default)]
pub(super) struct Picker {
    q: String,
    row: usize,
    focus: bool,
    error: Option<&'static str>,
    /// Catalog rows and folder availability, probed when the picker opens,
    /// on Refresh or when the catalog changes, never on every redraw.
    snapshot: Option<Snapshot>,
    /// The selected folder, so a refresh keeps the selection by identity.
    selected: Option<PathBuf>,
    #[cfg(test)]
    manage: Option<Id>,
}
impl Picker {
    pub(super) fn reset(&mut self) {
        *self = Self {
            focus: true,
            ..Default::default()
        };
    }
}
/// What the palette does after the picker drew a frame.
pub(super) enum PickerExit {
    Stay,
    Close,
    Settings,
}
/// The single outcome of one picker frame, so a focused control's Enter can
/// never also submit the search.
enum Pick {
    Choose(usize, bool),
    Settings,
    Refresh,
}
/// One picker row with its folder availability cached for the picker's life.
#[derive(Clone)]
struct Row {
    entry: Entry,
    available: bool,
    current: bool,
}
struct Snapshot {
    source: Catalog,
    rows: Vec<Row>,
}
/// Probes the current root and every catalog folder once. A current root that
/// cannot be resolved keeps a stable, unavailable row of its own, so a
/// profile-only query never falls through to an unrelated space.
fn snapshot(c: &Catalog, root: &Path) -> Snapshot {
    let here = root.canonicalize().ok();
    let current = here.clone().unwrap_or_else(|| root.to_path_buf());
    let mut rows: Vec<Row> = c
        .entries
        .iter()
        .map(|e| Row {
            available: e.path.is_dir(),
            current: e.path == current,
            entry: e.clone(),
        })
        .collect();
    if !root.as_os_str().is_empty() && !rows.iter().any(|r| r.current) {
        rows.insert(
            0,
            Row {
                entry: Entry::fresh(current, c.default_profile.clone()),
                available: here.is_some_and(|p| p.is_dir()),
                current: true,
            },
        );
    }
    Snapshot {
        source: c.clone(),
        rows,
    }
}
/// The Enter press among this frame's events with the modifiers held at that
/// press, not the end-of-frame state. `Some(true)` asks for a new window.
fn enter_intent(events: &[Event]) -> Option<bool> {
    events.iter().find_map(|e| match e {
        Event::Key {
            key: Key::Enter,
            pressed: true,
            modifiers,
            ..
        } => Some(modifiers.command || modifiers.ctrl),
        _ => None,
    })
}
const MISSING_FOLDER: &str = "This folder is missing. Locate it in Settings → Space.";
const BAD_PROFILE: &str = "Profile names use 1–40 letters, digits, dashes or underscores.";
/// The stored submit error to show beside the live query validation, which
/// already reports a rejected profile name once.
fn stored_error(error: Option<&'static str>, bad_profile: bool) -> Option<&'static str> {
    error.filter(|e| !(bad_profile && *e == BAD_PROFILE))
}
/// Splits `notes @research` into a lowercase filter and an alternate profile.
fn picker_query(q: &str) -> (String, Option<&str>) {
    let mut profile = None;
    let mut words = Vec::new();
    for word in q.split_whitespace() {
        match word.strip_prefix('@') {
            Some(p) => profile = Some(p),
            None => words.push(word),
        }
    }
    (words.join(" ").to_lowercase(), profile)
}
/// Favorites first, then the catalog's recency order. The current space is
/// listed even before the catalog remembers it, and leads while an alternate
/// profile is typed so Enter reopens it under that profile.
fn picker_rows(rows: &[Row], filter: &str, alternate: bool) -> Vec<Row> {
    let mut rows = rows.to_vec();
    if !filter.is_empty() {
        rows.retain(|r| {
            let e = &r.entry;
            e.name.to_lowercase().contains(filter)
                || e.path.to_string_lossy().to_lowercase().contains(filter)
                || e.profile.to_lowercase().contains(filter)
        });
    }
    rows.sort_by_key(|r| (!(alternate && r.current), !r.entry.favorite));
    rows
}
/// The canonical folder and profile to open, never a missing folder or an
/// invalid name. The folder is rechecked here because cached availability
/// can be stale by the time a row is chosen.
fn launch_target(
    e: &Entry,
    alternate: Option<&str>,
) -> Result<(PathBuf, cache::Profile), &'static str> {
    let profile = alternate
        .unwrap_or(&e.profile)
        .parse::<cache::Profile>()
        .map_err(|_| BAD_PROFILE)?;
    let root = e
        .path
        .canonicalize()
        .ok()
        .filter(|p| p.is_dir())
        .ok_or(MISSING_FOLDER)?;
    Ok((root, profile))
}
/// Command-line arguments that open `space` in a separate Viro window. The
/// profile is always explicit, so `@default` overrides a saved association.
pub(super) fn window_args(
    space: &Path,
    profile: &cache::Profile,
    safe: bool,
) -> Vec<std::ffi::OsString> {
    let mut args = vec![
        "--space".into(),
        space.as_os_str().to_owned(),
        "--profile".into(),
        profile.name().into(),
    ];
    if safe {
        args.push("--safe-mode".into());
    }
    args
}
impl App {
    /// Switches this window through the guarded pending-root path, so drafts,
    /// unsaved catalog edits and authoring locks still confirm first.
    fn switch_space(&mut self, root: PathBuf, profile: cache::Profile) {
        self.platform.pending_profile = Some(profile);
        self.pending_root = Some(root);
    }
    /// A separate window keeps this session's command-line safe mode, the same
    /// flag a switch inside this window carries over.
    fn space_window(&self, root: &Path, profile: &cache::Profile) -> Result<(), &'static str> {
        let exe = std::env::current_exe().map_err(|_| "Cannot locate the Viro program.")?;
        std::process::Command::new(exe)
            .args(window_args(root, profile, self.platform.host.forced_safe))
            .spawn()
            .map(drop)
            .map_err(|_| "Could not open a new Viro window.")
    }
    /// Returns whether the picker should close.
    fn space_choose(&mut self, e: &Entry, alternate: Option<&str>, window: bool) -> bool {
        let result = launch_target(e, alternate).and_then(|(root, profile)| {
            if window {
                self.space_window(&root, &profile)?;
                self.platform
                    .notify(&format!("Opened {} in a new window", e.name), false);
            } else if self.writer.is_some()
                && profile == self.platform.profile
                && self.root.canonicalize().ok().as_ref() == Some(&root)
            {
                // Already open and writable under this profile: nothing to
                // switch, so no catalog-edit prompt. A read-only session
                // still retries through the guarded path below.
            } else {
                self.switch_space(root, profile);
            }
            Ok(())
        });
        self.commands.spaces.error = result.err();
        result.is_ok()
    }
    /// Probes catalog folders once, keeping the selected folder by identity.
    fn refresh_spaces(&mut self) {
        let fresh = snapshot(&self.platform.catalog.draft, &self.root);
        self.commands.spaces.snapshot = Some(fresh);
    }
    pub(super) fn space_picker(&mut self, ui: &mut Ui, ctx: &Context, max: f32) -> PickerExit {
        let id = Id::new(("palette", 4u8));
        let opening = self.commands.spaces.focus;
        let stale = self
            .commands
            .spaces
            .snapshot
            .as_ref()
            .is_none_or(|s| s.source != self.platform.catalog.draft);
        if stale {
            self.refresh_spaces();
        }
        let populated = !self.commands.spaces.q.is_empty();
        let mut clear = false;
        let prompt = if ui.available_width() >= 330. {
            "Space, folder or @profile"
        } else {
            "Find a space"
        };
        let mut r = ui_search_hero(
            ui,
            &mut self.commands.spaces.q,
            prompt,
            id.with("input"),
            |ui| {
                if populated {
                    clear = icon_button(ui, Icon::Close, "Clear search").clicked();
                }
            },
        );
        if clear {
            self.commands.spaces.q.clear();
            r.mark_changed();
        }
        if opening || clear {
            r.request_focus();
            self.commands.spaces.focus = false;
        }
        let q = self.commands.spaces.q.clone();
        let (filter, alternate) = picker_query(&q);
        let p = &mut self.commands.spaces;
        let rows = p.snapshot.as_ref().map_or_else(Vec::new, |s| {
            picker_rows(&s.rows, &filter, alternate.is_some())
        });
        if opening || r.changed() {
            p.error = None;
            // With nothing typed, Enter goes back to the previous space.
            p.row = if filter.is_empty() && alternate.is_none() {
                rows.iter().position(|r| !r.current).unwrap_or(0)
            } else {
                0
            };
        } else if stale {
            if let Some(j) = p
                .selected
                .as_ref()
                .and_then(|s| rows.iter().position(|r| &r.entry.path == s))
            {
                p.row = j;
            }
        }
        let step = ctx.input(|i| {
            i.key_pressed(Key::ArrowDown) as isize - i.key_pressed(Key::ArrowUp) as isize
        });
        if step != 0 && r.has_focus() {
            // Up/Down move the selection, never keyboard focus out of the
            // search field, which owns Enter.
            ctx.memory_mut(|m| m.move_focus(eframe::egui::FocusDirection::None));
        }
        let last = rows.len().saturating_sub(1);
        let moved = p.row.saturating_add_signed(step).min(last);
        if moved != p.row {
            // A row-specific error no longer describes the new selection.
            p.error = None;
        }
        p.row = moved;
        p.selected = rows.get(moved).map(|r| r.entry.path.clone());
        let current = p.row;
        let mut pick = None;
        // The search field owns Enter only while it has (or just lost) focus,
        // so a focused button or row receives its own activation instead.
        if !clear && (r.has_focus() || r.lost_focus()) {
            if let Some(window) = ctx.input(|i| enter_intent(&i.events)) {
                pick = Some(Pick::Choose(current, window));
            }
        }
        let t = tokens();
        ui.horizontal(|ui| {
            ui.add_space(SPACE_SM);
            caption(ui, "Spaces · favorites first");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(SPACE_SM);
                if !rows.is_empty() {
                    caption(ui, &format!("{} of {}", current + 1, rows.len()));
                }
            });
        });
        if let Some(error) = self.platform.catalog.error {
            ui.colored_label(t.warning, error);
        }
        let bad_profile = alternate.is_some_and(|n| n.parse::<cache::Profile>().is_err());
        match alternate {
            Some(_) if bad_profile => {
                ui.colored_label(t.warning, BAD_PROFILE);
            }
            Some(name) => {
                ui.label(
                    RichText::new(format!("Opens with profile “{name}”"))
                        .font(medium(META))
                        .color(t.secondary),
                );
            }
            None => {}
        }
        if let Some(error) = stored_error(self.commands.spaces.error, bad_profile) {
            ui.colored_label(t.warning, error);
        }
        if rows.is_empty() {
            let (title, hint) = if filter.is_empty() {
                ("No spaces yet", "Open a folder from Settings → Space.")
            } else {
                (
                    "No matching spaces",
                    "Try a shorter name, folder or profile.",
                )
            };
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(title).font(semibold(BODY)).color(t.text));
                ui.label(RichText::new(hint).font(medium(META)).color(t.secondary));
            });
        } else {
            let height = 48. + 2. * f32::from(t.font_delta.max(0));
            let mut scroll = ScrollArea::vertical()
                .id_salt(id.with("results"))
                .max_height(max);
            if opening || step != 0 || r.changed() {
                let stride = height + ui.spacing().item_spacing.y;
                let half = (max / stride).floor() as usize / 2;
                scroll =
                    scroll.vertical_scroll_offset(current.saturating_sub(half) as f32 * stride);
            }
            scroll.show_rows(ui, height, rows.len(), |ui, range| {
                for j in range {
                    let e = &rows[j].entry;
                    let active = current == j;
                    let here = rows[j].current;
                    let missing = !rows[j].available;
                    let profile = alternate.unwrap_or(&e.profile);
                    let custom = profile
                        .parse::<cache::Profile>()
                        .map_or(true, |p| p != cache::Profile::default());
                    let mut badge = String::new();
                    if custom {
                        badge = format!("@{}", profile.to_lowercase());
                    }
                    if here {
                        if !badge.is_empty() {
                            badge.push_str(" · ");
                        }
                        badge.push_str("Current");
                    }
                    let detail = if missing {
                        format!("Folder missing · {}", e.path.display())
                    } else {
                        e.path.display().to_string()
                    };
                    let (rect, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
                    res.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            res.enabled(),
                            active,
                            format!("{}, {badge}, {detail}", e.name),
                        )
                    });
                    row_fill(ui, &res, active);
                    if active {
                        ui.painter().vline(
                            rect.left() + 3.,
                            rect.y_range().shrink(11.),
                            Stroke::new(2_f32, t.accent),
                        );
                    }
                    let [red, green, blue] = e.color;
                    ui.painter().text(
                        rect.left_center() + vec2(20., 0.),
                        Align2::CENTER_CENTER,
                        &e.icon,
                        medium(BODY),
                        Color32::from_rgb(red, green, blue),
                    );
                    let mut text = rect.with_min_x(rect.left() + 38.).shrink2(vec2(0., 3.));
                    if !badge.is_empty() {
                        let galley = ui.painter().layout_no_wrap(
                            badge.clone(),
                            semibold(META),
                            if here { t.accent } else { t.secondary },
                        );
                        if text.width() >= galley.size().x + 124. {
                            let at = pos2(
                                text.right() - SPACE_SM - galley.size().x,
                                rect.center().y - galley.size().y * 0.5,
                            );
                            text.max.x = at.x - SPACE_SM;
                            ui.painter().galley(at, galley, t.text);
                        }
                    }
                    let split = rect.center().y + 1.;
                    let title = if e.favorite {
                        format!("★ {}", e.name)
                    } else {
                        e.name.clone()
                    };
                    ellipsis(
                        ui,
                        text.with_max_y(split),
                        &title,
                        semibold(BODY),
                        t.text,
                        Align::Min,
                    );
                    ellipsis(
                        ui,
                        text.with_min_y(split),
                        &detail,
                        medium(META),
                        if missing { t.warning } else { t.secondary },
                        Align::Min,
                    );
                    if res.clicked() {
                        pick = Some(Pick::Choose(j, ui.input(|i| i.modifiers.command)));
                    }
                    res.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&detail);
                }
            });
        }
        ui_menu_separator(ui);
        let mut manage = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = SPACE_XS;
            let any = !rows.is_empty();
            if ui_button_enabled(ui, any, "Switch", ButtonVariant::Primary)
                .on_hover_text("Enter")
                .clicked()
            {
                pick = Some(Pick::Choose(current, false));
            }
            if ui_button_enabled(ui, any, "New window", ButtonVariant::Secondary)
                .on_hover_text("Ctrl+Enter")
                .clicked()
            {
                pick = Some(Pick::Choose(current, true));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui_keycap(ui, "Esc");
                let button = ui_button(ui, "Manage spaces in Settings…", ButtonVariant::Ghost);
                #[cfg(test)]
                {
                    self.commands.spaces.manage = Some(button.id);
                }
                manage = button.clicked();
                if ui_button(ui, "Refresh", ButtonVariant::Ghost)
                    .on_hover_text("Check folders again")
                    .clicked()
                {
                    pick = Some(Pick::Refresh);
                }
            });
        });
        if manage {
            // Settings wins over anything else this frame.
            pick = Some(Pick::Settings);
        }
        if ui.available_width() >= 330. {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                ui_keycap(ui, "Enter");
                ui.small("Switch");
                ui_keycap(ui, "Ctrl+Enter");
                ui.small("New window");
                ui_keycap(ui, "@name");
                ui.small("Other profile");
            });
        }
        match pick {
            None => PickerExit::Stay,
            Some(Pick::Settings) => PickerExit::Settings,
            Some(Pick::Refresh) => {
                self.commands.spaces.snapshot = None;
                r.request_focus();
                ctx.request_repaint();
                PickerExit::Stay
            }
            Some(Pick::Choose(j, window)) => {
                if let Some(row) = rows.get(j) {
                    if self.space_choose(&row.entry, alternate, window) {
                        return PickerExit::Close;
                    }
                    if self.commands.spaces.error == Some(MISSING_FOLDER) {
                        // The submit-time recheck found the folder gone.
                        let path = &row.entry.path;
                        if let Some(s) = self.commands.spaces.snapshot.as_mut() {
                            for cached in s.rows.iter_mut().filter(|c| &c.entry.path == path) {
                                cached.available = false;
                            }
                        }
                    }
                }
                r.request_focus();
                PickerExit::Stay
            }
        }
    }
}
impl App {
    pub(super) fn vault_catalog(&mut self, ui: &mut Ui) {
        ui_section_card(
            ui,
            "Spaces Catalog",
            Some("Global · Recent folders, favorite spaces and startup preferences"),
            |_| {},
            |ui| {
                let editor = &mut self.platform.catalog;
                if let Some(error) = editor.error {
                    ui.colored_label(tokens().warning, error);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Default profile");
                    if ui_text_input(ui, &mut editor.draft.default_profile, "Profile", Some(140.))
                        .changed()
                    {
                        editor.draft.default_profile.truncate(
                            editor
                                .draft
                                .default_profile
                                .char_indices()
                                .nth(40)
                                .map_or(editor.draft.default_profile.len(), |(i, _)| i),
                        );
                    }
                    if ui_button(
                        ui,
                        "Save catalog",
                        if editor.dirty() {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                    )
                    .clicked()
                    {
                        editor.error = editor.save().err();
                    }
                    if editor.dirty() {
                        ui.colored_label(tokens().warning, "Unsaved changes");
                    }
                    if ui_button(
                        ui,
                        if editor.dirty() {
                            "Discard edits and reload"
                        } else {
                            "Reload"
                        },
                        ButtonVariant::Ghost,
                    )
                    .clicked()
                    {
                        *editor = Editor::open(&self.root, false);
                    }
                });
                let mut open = None;
                let mut ordered = editor.draft.entries.iter_mut().collect::<Vec<_>>();
                ordered.sort_by_key(|e| !e.favorite);
                for e in ordered {
                    ui.push_id(e.path.clone(), |ui| {
                        ui.painter().hline(
                            ui.available_rect_before_wrap().x_range(),
                            ui.cursor().top() - ui.spacing().item_spacing.y * 0.5,
                            Stroke::new(1_f32, tokens().subtle),
                        );
                        ui.horizontal_wrapped(|ui| {
                            let [r, g, b] = e.color;
                            ui.colored_label(Color32::from_rgb(r, g, b), &e.icon);
                            if ui_chip_button(ui, &e.name, e.path == self.root)
                                .on_hover_text(e.path.display().to_string())
                                .clicked()
                            {
                                if e.path.is_dir() {
                                    open = Some((e.path.clone(), e.profile.clone()))
                                } else {
                                    editor.error = Some("folder missing. Locate it under Edit")
                                }
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut startup = editor.draft.startup.as_ref() == Some(&e.path);
                                ui_menu_button_open_close(
                                    ui,
                                    None,
                                    "Edit",
                                    ButtonVariant::Ghost,
                                    PopupCloseBehavior::CloseOnClickOutside,
                                    |ui| {
                                        ui.set_width(304.);
                                        ui.label("Icon, color and display name");
                                        ui.horizontal(|ui| {
                                            if ui_text_input(ui, &mut e.icon, "Icon", Some(56.))
                                                .changed()
                                            {
                                                e.icon.truncate(
                                                    e.icon
                                                        .char_indices()
                                                        .nth(4)
                                                        .map_or(e.icon.len(), |(i, _)| i),
                                                );
                                            }
                                            ui_color_swatch(ui, &mut e.color);
                                            if ui_text_input(ui, &mut e.name, "Display name", None)
                                                .changed()
                                            {
                                                e.name.truncate(
                                                    e.name
                                                        .char_indices()
                                                        .nth(80)
                                                        .map_or(e.name.len(), |(i, _)| i),
                                                );
                                            }
                                        });
                                        ui.label("Associated profile");
                                        if ui_text_input(ui, &mut e.profile, "Profile", Some(140.))
                                            .changed()
                                        {
                                            e.profile.truncate(
                                                e.profile
                                                    .char_indices()
                                                    .nth(40)
                                                    .map_or(e.profile.len(), |(i, _)| i),
                                            );
                                        }
                                        if ui_button(ui, "Locate folder…", ButtonVariant::Ghost)
                                            .clicked()
                                        {
                                            if let Some(path) = rfd::FileDialog::new()
                                                .pick_folder()
                                                .and_then(|p| p.canonicalize().ok())
                                            {
                                                if startup {
                                                    editor.draft.startup = Some(path.clone())
                                                }
                                                e.path = path;
                                            }
                                        }
                                    },
                                );
                                if ui_toggle(ui, &mut startup, "Startup").changed() {
                                    editor.draft.startup = startup.then(|| e.path.clone());
                                }
                                ui_toggle(ui, &mut e.favorite, "Favorite");
                            });
                        });
                    });
                }
                if let Some((root, name)) = open {
                    match name.parse() {
                        Ok(profile) => {
                            self.platform.pending_profile = Some(profile);
                            self.pending_root = Some(root);
                        }
                        Err(e) => editor.error = Some(e),
                    }
                }
            },
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn spaces(dir: &Path, names: &[&str]) -> (Catalog, Vec<PathBuf>) {
        let mut c = Catalog::default();
        let mut paths = Vec::new();
        for name in names {
            let path = dir.join(name);
            std::fs::create_dir(&path).unwrap();
            c.remember(&path);
            paths.push(path.canonicalize().unwrap());
        }
        (c, paths)
    }
    #[test]
    fn picker_lists_favorites_then_recents_and_filters_without_case() {
        let dir = crate::fixture::Fixture::new();
        // Remembered in order, so the most recent ("Gamma") leads.
        let (mut c, paths) = spaces(&dir.0, &["Alpha", "Beta", "Gamma"]);
        c.entries[2].favorite = true; // Alpha
        c.entries[1].profile = "Research".into(); // Beta
        let names = |rows: Vec<Row>| rows.into_iter().map(|r| r.entry.name).collect::<Vec<_>>();
        let here = snapshot(&c, &paths[1]).rows;
        assert_eq!(
            names(picker_rows(&here, "", false)),
            ["Alpha", "Gamma", "Beta"]
        );
        assert_eq!(names(picker_rows(&here, "gam", false)), ["Gamma"]);
        let (filter, profile) = picker_query("  BETA  @Study ");
        assert_eq!((filter.as_str(), profile), ("beta", Some("Study")));
        assert_eq!(names(picker_rows(&here, &filter, true)), ["Beta"]);
        assert_eq!(names(picker_rows(&here, "research", false)), ["Beta"]);
        let folder = dir.0.file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(picker_rows(&here, &folder, false).len(), 3, "path match");
        // An alternate profile puts the current space first.
        assert_eq!(
            names(picker_rows(&here, "", true)),
            ["Beta", "Alpha", "Gamma"]
        );
        // The current space is listed even when the catalog forgot it.
        let other = dir.0.join("Delta");
        std::fs::create_dir(&other).unwrap();
        let rows = picker_rows(&snapshot(&c, &other).rows, "", false);
        assert_eq!(names(rows.clone()), ["Alpha", "Delta", "Gamma", "Beta"]);
        assert_eq!(rows[1].entry.profile, "default");
        assert!(rows[1].current && rows[1].available);
    }
    #[test]
    fn missing_current_root_keeps_a_profile_only_query_on_itself() {
        let dir = crate::fixture::Fixture::new();
        let (mut c, paths) = spaces(&dir.0, &["Archive"]);
        c.entries[0].favorite = true;
        let gone = dir.0.join("Unplugged");
        let rows = picker_rows(&snapshot(&c, &gone).rows, "", true);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].current && !rows[0].available);
        assert_eq!(rows[0].entry.path, gone);

        // Typing only `@research` and Enter must not open the healthy favorite.
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.writer = None;
        app.root = gone;
        app.platform.catalog = Editor::open_at_for_test(dir.0.join("c.json"), &paths[0]);
        app.platform.catalog.draft.entries[0].favorite = true;
        app.platform.catalog.previous = app.platform.catalog.draft.clone();
        app.execute(Action::Profiles, &ctx);
        frame(&ctx, &mut app, Vec::new());
        frame(
            &ctx,
            &mut app,
            vec![
                Event::Text("@research".into()),
                key(Key::Enter, Modifiers::NONE),
            ],
        );
        assert_eq!(app.commands.spaces.q, "@research");
        assert!(app.commands.is_open());
        assert_eq!(app.commands.spaces.error, Some(MISSING_FOLDER));
        assert!(app.pending_root.is_none());
        assert!(app.platform.pending_profile.is_none());
    }
    fn frame(ctx: &Context, app: &mut App, events: Vec<Event>) {
        let _ = ctx.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| app.palette(ctx),
        );
    }
    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    fn two_spaces(ctx: &Context, dir: &Path, names: &[&str]) -> (App, Vec<PathBuf>) {
        let mut app = App::new(Default::default(), ctx);
        let (_, paths) = spaces(dir, names);
        app.platform.catalog = Editor::open_at_for_test(dir.join("c.json"), &paths[0]);
        app.platform.catalog.draft.remember(&paths[1]);
        app.platform.catalog.previous = app.platform.catalog.draft.clone();
        (app, paths)
    }
    #[test]
    fn keyboard_manage_opens_settings_without_switching() {
        let dir = crate::fixture::Fixture::new();
        let ctx = Context::default();
        let (mut app, _) = two_spaces(&ctx, &dir.0, &["One", "Two"]);
        app.platform.filter = "stale".into();
        app.execute(Action::Profiles, &ctx);
        frame(&ctx, &mut app, Vec::new());
        let manage = app.commands.spaces.manage.expect("manage button drawn");
        let mut reached = false;
        for _ in 0..32 {
            frame(&ctx, &mut app, vec![key(Key::Tab, Modifiers::NONE)]);
            if ctx.memory(|m| m.focused()) == Some(manage) {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab reaches Manage spaces");
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!app.commands.is_open());
        assert_eq!(app.category, settings::VAULT);
        assert!(app.platform.filter.is_empty());
        assert!(app.pending_root.is_none());
        assert!(app.platform.pending_profile.is_none());
    }
    #[test]
    fn enter_intent_reads_the_modifiers_of_the_press_itself() {
        let enter = |m| key(Key::Enter, m);
        assert_eq!(enter_intent(&[enter(Modifiers::COMMAND)]), Some(true));
        assert_eq!(enter_intent(&[enter(Modifiers::NONE)]), Some(false));
        assert_eq!(enter_intent(&[key(Key::A, Modifiers::COMMAND)]), None);
        let ctx = Context::default();
        let intent = |event_mods, held| {
            let mut out = None;
            let _ = ctx.run(
                RawInput {
                    events: vec![enter(event_mods)],
                    modifiers: held,
                    ..Default::default()
                },
                |ctx| out = ctx.input(|i| enter_intent(&i.events)),
            );
            out
        };
        // Ctrl released before the frame: still a new-window request.
        assert_eq!(intent(Modifiers::COMMAND, Modifiers::NONE), Some(true));
        // Ctrl pressed after a plain Enter: still a switch.
        assert_eq!(intent(Modifiers::NONE, Modifiers::COMMAND), Some(false));
    }
    #[test]
    fn picker_probes_folders_once_and_rechecks_on_submit() {
        let dir = crate::fixture::Fixture::new();
        let ctx = Context::default();
        let (mut app, paths) = two_spaces(&ctx, &dir.0, &["Keep", "Vanish"]);
        let cached = |app: &App| {
            app.commands.spaces.snapshot.as_ref().map(|s| {
                s.rows
                    .iter()
                    .find(|r| r.entry.path == paths[1])
                    .map(|r| r.available)
            })
        };
        app.execute(Action::Profiles, &ctx);
        frame(&ctx, &mut app, Vec::new());
        std::fs::remove_dir(&paths[1]).unwrap();
        frame(&ctx, &mut app, Vec::new());
        assert_eq!(cached(&app), Some(Some(true)), "redraws reuse the probe");
        // The default selection is the vanished folder; submit rechecks it.
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(app.commands.is_open());
        assert_eq!(app.commands.spaces.error, Some(MISSING_FOLDER));
        assert!(app.pending_root.is_none());
        assert_eq!(cached(&app), Some(Some(false)));
        // Moving the selection clears the row-specific error.
        frame(&ctx, &mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(app.commands.spaces.error, None);
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!app.commands.is_open());
        assert_eq!(app.pending_root.as_ref(), Some(&paths[0]));
    }
    #[test]
    fn profile_validation_is_reported_once() {
        assert_eq!(stored_error(Some(BAD_PROFILE), true), None);
        assert_eq!(stored_error(Some(BAD_PROFILE), false), Some(BAD_PROFILE));
        assert_eq!(
            stored_error(Some(MISSING_FOLDER), true),
            Some(MISSING_FOLDER)
        );
        assert_eq!(stored_error(None, true), None);
    }
    #[test]
    fn selecting_the_open_writable_session_is_a_no_op() {
        let dir = crate::fixture::Fixture::new();
        let root = dir.0.join("space");
        std::fs::create_dir(&root).unwrap();
        let ctx = Context::default();
        let mut app = App::new(root.clone(), &ctx);
        if app.writer.is_none() {
            app.writer = Some(cache::lease(&app.root, &app.platform.profile).unwrap().0);
        }
        app.platform.catalog = Editor::open_at_for_test(dir.0.join("c.json"), &root);
        assert!(app.platform.catalog.dirty());
        let here = Entry::fresh(root.canonicalize().unwrap(), "default".into());
        assert!(app.space_choose(&here, None, false));
        assert!(app.pending_root.is_none(), "no catalog prompt for a no-op");
        assert!(app.platform.pending_profile.is_none());
        // A different profile still switches.
        assert!(app.space_choose(&here, Some("Study"), false));
        assert!(app.pending_root.is_some());
        app.pending_root = None;
        app.platform.pending_profile = None;
        // A read-only session still retries.
        app.writer = None;
        assert!(app.space_choose(&here, None, false));
        assert!(app.pending_root.is_some());
    }
    #[test]
    fn picker_rejects_missing_folders_and_invalid_profiles() {
        let dir = crate::fixture::Fixture::new();
        let (c, paths) = spaces(&dir.0, &["Notes"]);
        let entry = c.entries[0].clone();
        assert_eq!(
            launch_target(&entry, None).unwrap(),
            (paths[0].clone(), cache::Profile::default())
        );
        assert_eq!(launch_target(&entry, Some("bad name")), Err(BAD_PROFILE));
        assert_eq!(launch_target(&entry, Some("")), Err(BAD_PROFILE));
        let gone = Entry::fresh(dir.0.join("gone"), "default".into());
        assert_eq!(launch_target(&gone, None), Err(MISSING_FOLDER));

        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        assert!(!app.space_choose(&gone, None, false));
        assert!(!app.space_choose(&gone, None, true), "never spawns");
        assert!(!app.space_choose(&entry, Some("no/slash"), false));
        assert_eq!(app.commands.spaces.error, Some(BAD_PROFILE));
        assert!(app.pending_root.is_none());
        assert!(app.platform.pending_profile.is_none());
    }
    #[test]
    fn picker_switch_uses_the_guarded_pending_path() {
        let dir = crate::fixture::Fixture::new();
        let (mut c, paths) = spaces(&dir.0, &["Notes"]);
        c.entries[0].profile = "Study".into();
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.commands.spaces.error = Some(MISSING_FOLDER);
        assert!(app.space_choose(&c.entries[0], None, false));
        assert_eq!(app.pending_root.as_ref(), Some(&paths[0]));
        assert_eq!(
            app.platform.pending_profile.as_ref().map(|p| p.name()),
            Some("study")
        );
        assert_eq!(app.commands.spaces.error, None);
        assert!(app.space_choose(&c.entries[0], Some("Default"), false));
        assert_eq!(
            app.platform.pending_profile,
            Some(cache::Profile::default())
        );
    }
    #[test]
    fn keyboard_picker_opens_and_enter_switches() {
        let dir = crate::fixture::Fixture::new();
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let (_, paths) = spaces(&dir.0, &["One", "Two"]);
        app.platform.catalog = Editor::open_at_for_test(dir.0.join("c.json"), &paths[0]);
        app.platform.catalog.draft.remember(&paths[1]);
        app.platform.catalog.previous = app.platform.catalog.draft.clone();
        app.execute(Action::Profiles, &ctx);
        let frame = |app: &mut App, events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| app.palette(ctx),
            );
        };
        frame(&mut app, Vec::new());
        assert!(app.commands.is_open());
        assert!(app.pending_root.is_none());
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![key(Key::ArrowDown), key(Key::Enter)]);
        assert!(!app.commands.is_open());
        assert_eq!(app.pending_root.as_ref(), Some(&paths[0]));
        assert_eq!(app.platform.pending_profile, Some(Default::default()));
    }
    #[test]
    fn separate_window_arguments_keep_profile_and_safe_mode() {
        let space = Path::new(r"C:\Spaces\Notes");
        assert_eq!(
            window_args(space, &cache::Profile::default(), false),
            ["--space", r"C:\Spaces\Notes", "--profile", "default"]
        );
        let study = "Study".parse().unwrap();
        assert_eq!(
            window_args(space, &study, true),
            [
                "--space",
                r"C:\Spaces\Notes",
                "--profile",
                "study",
                "--safe-mode"
            ]
        );
    }
    /// The child window's profile as `main.rs` resolves it: an explicit
    /// `--profile` wins over the catalog association of an explicit space.
    fn child_session(args: &[std::ffi::OsString], c: &Catalog) -> (PathBuf, cache::Profile, bool) {
        let mut args = args.iter();
        let (mut root, mut profile, mut safe) = (None, None, false);
        while let Some(a) = args.next() {
            if a == "--space" {
                root = args.next().map(PathBuf::from);
            } else if a == "--profile" {
                profile = args.next().and_then(|p| p.to_str()?.parse().ok());
            } else if a == "--safe-mode" {
                safe = true;
            } else {
                panic!("unexpected argument {a:?}");
            }
        }
        let mut root = root.expect("--space");
        let preferred = selected_profile(c.clone(), &mut root, true);
        (root, profile.unwrap_or(preferred), safe)
    }
    #[test]
    fn new_window_profile_overrides_a_conflicting_saved_association() {
        let dir = crate::fixture::Fixture::new();
        let (mut c, paths) = spaces(&dir.0, &["Notas de campo ñ"]);
        c.entries[0].profile = "Research".into();
        let space = &paths[0];
        if cfg!(windows) {
            assert!(
                space.to_string_lossy().starts_with(r"\\?\"),
                "verbatim path"
            );
        }
        // Without an explicit profile the saved association would win.
        assert_eq!(
            selected_profile(c.clone(), &mut space.clone(), true).name(),
            "research"
        );
        for safe in [false, true] {
            let args = window_args(space, &cache::Profile::default(), safe);
            let (root, profile, child_safe) = child_session(&args, &c);
            assert_eq!(root.as_os_str(), space.as_os_str(), "path kept verbatim");
            assert_eq!(profile, cache::Profile::default(), "@default wins");
            assert_eq!(child_safe, safe);
            let study = "Study".parse().unwrap();
            let (_, profile, _) = child_session(&window_args(space, &study, safe), &c);
            assert_eq!(profile.name(), "study");
        }
    }
    #[test]
    fn picker_and_startup_use_the_canonical_association() {
        let dir = crate::fixture::Fixture::new();
        let mut c = Catalog::default();
        c.remember(&dir.0);
        c.startup = Some(c.entries[0].path.clone());
        c.entries[0].profile = "Research".into();
        let mut missing = dir.0.join("absent");
        let mut alias = dir.0.join(".");
        assert_eq!(
            selected_profile(c.clone(), &mut alias, true).name(),
            "research"
        );
        assert_eq!(
            selected_profile(c.clone(), &mut missing, true).name(),
            "default"
        );
        assert!(!missing.exists());
        assert_eq!(
            selected_profile(c.clone(), &mut missing, false).name(),
            "research"
        );
        assert_eq!(missing, c.entries[0].path);
        c.entries.push(c.entries[0].clone());
        assert!(!c.valid());
    }
    #[test]
    fn implicit_launch_without_startup_opens_the_most_recent_vault() {
        let dir = crate::fixture::Fixture::new();
        let mut c = Catalog::default();
        c.remember(&dir.0);
        c.entries.insert(
            0,
            Entry {
                path: dir.0.join("gone"),
                ..c.entries[0].clone()
            },
        );
        let mut root = PathBuf::from("unused");
        selected_profile(c.clone(), &mut root, false);
        assert_eq!(root, c.entries[1].path, "missing folders are skipped");
        let mut root = PathBuf::from("kept");
        selected_profile(c, &mut root, true);
        assert_eq!(root, PathBuf::from("kept"), "--vault always wins");
    }
    #[test]
    fn aliases_share_one_entry_and_stale_writers_cannot_clobber() {
        let dir = crate::fixture::Fixture::new();
        let mut a = Editor {
            file: dir.0.join("catalog.json"),
            ..Default::default()
        };
        a.draft.remember(&dir.0);
        a.draft.remember(&dir.0.join("."));
        assert_eq!(a.draft.entries.len(), 1);
        a.save().unwrap();
        let mut b = Editor {
            file: a.file.clone(),
            previous: a.previous.clone(),
            draft: a.previous.clone(),
            error: None,
        };
        a.draft.entries[0].favorite = true;
        a.save().unwrap();
        assert!(b.save().is_err());
        assert!(load(&a.file).unwrap().entries[0].favorite);
    }
}
