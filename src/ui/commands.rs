use super::*;
#[derive(Default)]
pub(super) struct Palette {
    mode: u8,
    previous_focus: Option<Id>,
    /// Set when this frame dismissed the palette.
    dismissed: bool,
    /// Focus restored on dismissal, applied again on the following frame.
    refocus: Option<Id>,
    replace: bool,
    q: String,
    row: usize,
    focus: bool,
    workspace: String,
    rows: Vec<(i32, usize)>,
    jumps: Option<std::collections::BTreeMap<usize, usize>>,
    snapshot: std::sync::Weak<Graph>,
    ranked_query: String,
    ranked_mode: u8,
    recent: Vec<String>,
    pub(super) spaces: catalog::Picker,
}
impl Palette {
    pub(super) fn is_open(&self) -> bool {
        self.mode != 0
    }
}

enum QuickMiss {
    Search(String),
    Create(String),
}

fn quick_literal(text: &str) -> String {
    if !text.contains('\\') {
        return format!("content:\"{}\"", text.replace('"', "\\\""));
    }
    let pattern = text
        .split('/')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\/");
    format!("content:/{pattern}/")
}

fn quick_name(text: &str) -> Option<String> {
    if text.trim().is_empty() || text.ends_with(['.', ' ']) || text.contains('#') {
        return None;
    }
    let mut path = text.replace('\\', "/");
    if !path.to_ascii_lowercase().ends_with(".md") {
        path.push_str(".md");
    }
    storage::validate(&path).ok()?;
    Some(path)
}

fn exact_note(path: &str, key: &str) -> bool {
    let leaf = path.rsplit('/').next().unwrap_or(path);
    [path, leaf]
        .into_iter()
        .any(|s| s == key || s.strip_suffix(".md") == Some(key))
}

// None uses ordinary fuzzy search. Some(empty) means a real note was addressed,
// but that location does not exist; never fall back to opening a wrong note.
fn quick_jumps(
    graph: &Graph,
    current: &Place,
    raw: &str,
) -> Option<std::collections::BTreeMap<usize, usize>> {
    enum Address<'a> {
        Section(&'a str),
        Line(Option<usize>),
    }
    let (name, address) = if let Some((name, part)) = raw.split_once('#') {
        (name, Address::Section(part.trim()))
    } else {
        let (name, number) = raw.rsplit_once(':')?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (
            name,
            Address::Line(number.parse::<usize>().ok().and_then(|n| n.checked_sub(1))),
        )
    };
    let whole = raw.replace('\\', "/").to_lowercase();
    let key = name.trim().replace('\\', "/").to_lowercase();
    let here = if key.is_empty() && current.view == View::Note {
        graph.path_id(&current.path)
    } else {
        None
    };
    let mut matched = key.is_empty() && here.is_some();
    let mut jumps = std::collections::BTreeMap::new();
    for (i, n) in graph.nodes[..graph.notes].iter().enumerate() {
        if exact_note(&n.search, &whole) {
            return None;
        }
        if key.is_empty() {
            if here != Some(i) {
                continue;
            }
        } else if !exact_note(&n.search, &key) {
            continue;
        }
        matched = true;
        let at = match address {
            Address::Line(Some(line)) => n.info.lines.get(line).copied(),
            Address::Section(part) if !part.is_empty() && part != "^" => {
                reader::section(graph, i, part).map(|range| range.start)
            }
            _ => None,
        };
        if let Some(pos) = at.filter(|&p| n.info.source.is_char_boundary(p)) {
            jumps.insert(i, pos);
        }
    }
    matched.then_some(jumps)
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Action {
    NewNote,
    EditNote,
    SplitNote,
    SaveNote,
    Connections,
    Open,
    Search,
    ReplaceVault,
    NewTab,
    CloseTab,
    Reopen,
    Next,
    Previous,
    Bookmark,
    Global,
    Local,
    Settings,
    SplitVertical,
    SplitHorizontal,
    Merge,
    Sidebar,
    Inspector,
    Library,
    Database,
    Canvas,
    Random,
    Rebuild,
    Fit,
    Freeze,
    Zen,
    Find,
    Layouts,
    Recent,
    Fullscreen,
    Duplicate,
    Back,
    Forward,
    GraphSettings,
    Bookmarks,
    Tags,
    Palette,
    Timer,
    Home,
    Extensions,
    DisablePlugins,
    Themes,
    PinTab,
    MovePane,
    NextPane,
    Source,
    Larger,
    Smaller,
    DefaultSize,
    Arrows,
    BookmarkScope,
    ClearScope,
    Shortcuts,
    Profiles,
    ResetCollection,
    Presentation,
    Today,
}
impl Action {
    fn icon(self) -> Icon {
        use Action::*;
        match self {
            NewNote | NewTab | Larger => Icon::Plus,
            EditNote | Source | Extensions => Icon::Code,
            SplitNote | SplitVertical | MovePane => Icon::Split,
            SaveNote => Icon::Check,
            Connections => Icon::Link,
            Open => Icon::FolderOpen,
            Search | Find | ReplaceVault | Palette => Icon::Search,
            CloseTab | ClearScope => Icon::Close,
            Reopen | Recent => Icon::History,
            Next | Forward | NextPane | Arrows => Icon::Forward,
            Back | Previous => Icon::Back,
            Bookmark | Bookmarks | BookmarkScope => Icon::Bookmark,
            Global | Local | GraphSettings => Icon::Graph,
            Settings | Shortcuts => Icon::Settings,
            SplitHorizontal => Icon::Horizontal,
            Merge => Icon::Collapse,
            Sidebar | Inspector => Icon::Inspector,
            Library => Icon::Library,
            Database => Icon::Database,
            Canvas => Icon::Canvas,
            Random | Rebuild | DefaultSize | ResetCollection => Icon::Refresh,
            Fit => Icon::Fit,
            Freeze | DisablePlugins => Icon::Pause,
            Zen | Themes => Icon::Eye,
            Layouts | Home | Profiles => Icon::Layers,
            Fullscreen => Icon::Expand,
            Duplicate => Icon::Copy,
            Tags => Icon::Tag,
            Timer | Today => Icon::Clock,
            PinTab => Icon::Pin,
            Smaller => Icon::Minus,
            Presentation => Icon::Play,
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::NewNote => "Create a local Markdown file",
            Self::Today => "Open today's note or prepare a dated Markdown file",
            Self::EditNote => "Switch between reading and writing",
            Self::SplitNote => "Write beside the rendered note",
            Self::SaveNote => "Save this Markdown file to disk",
            Self::Connections => "Explore incoming and outgoing links by name",
            Self::Open => "Browse indexed titles, paths and aliases",
            Self::Search => "Search the visible space with structured queries",
            Self::ReplaceVault => "Preview literal text changes across Markdown notes",
            Self::NewTab => "Add a Library tab in this group",
            Self::CloseTab => "Close the current unpinned tab",
            Self::Reopen => "Restore the most recently closed tab",
            Self::Next => "Move forward through open tabs",
            Self::Previous => "Move backward through open tabs",
            Self::Bookmark => "Save the current location and view",
            Self::Global => "Explore the entire link network",
            Self::Local => "Explore the local map around the selected note",
            Self::Settings => "Manage Viro preferences",
            Self::SplitVertical => "Open another pane to the right",
            Self::SplitHorizontal => "Open another pane below",
            Self::Merge => "Bring all open tabs into one group",
            Self::Sidebar => "Show or collapse navigation",
            Self::Inspector => "Show or hide details for this note",
            Self::Library => "Browse folders and notes",
            Self::Database => "Explore records and their metadata",
            Self::Canvas => "Arrange notes on a private board",
            Self::Random => "Pick one indexed Markdown note",
            Self::Rebuild => "Read the space again from disk",
            Self::Fit => "Frame the visible network",
            Self::Freeze => "Pause or resume the force simulation",
            Self::Zen => "Hide navigation and toolbars",
            Self::Find => "Locate text in the current note",
            Self::Layouts => "Manage saved layouts and templates",
            Self::Recent => "Choose a recently visited note",
            Self::Fullscreen => "Toggle the native fullscreen window",
            Self::Duplicate => "Open another copy of this view",
            Self::Back => "Return to the previous location",
            Self::Forward => "Follow the next history entry",
            Self::GraphSettings => "Adjust filtering, styling and simulation",
            Self::Bookmarks => "Browse saved locations",
            Self::Tags => "Filter the library by tag",
            Self::Palette => "Find and run a Viro command",
            Self::Timer => "Start a private countdown or cancel it",
            Self::Home => "Open the space dashboard",
            Self::DisablePlugins => "Enter safe mode and stop local plugins",
            Self::Extensions => "Manage installed and built-in providers",
            Self::Themes => "Choose and customize appearance",
            Self::PinTab => "Protect the active tab from closing",
            Self::MovePane => "Dock the current tab in the next group",
            Self::NextPane => "Cycle through visible groups",
            Self::Source => "Switch between formatted text and inert source",
            Self::Larger => "Increase body text by one point",
            Self::Smaller => "Decrease body text by one point",
            Self::DefaultSize => "Restore the default body size",
            Self::Arrows => "Show or hide edge direction",
            Self::BookmarkScope => "Restrict results to bookmarked notes",
            Self::ClearScope => "Remove the bookmark filter",
            Self::Shortcuts => "Record and manage command shortcuts",
            Self::Profiles => "Switch space or profile from the keyboard",
            Self::ResetCollection => "Clear record filters without changing saved views",
            Self::Presentation => "Convert this temporary tab to an ordinary tab",
        }
    }
}
pub(super) const ITEMS: &[(&str, &str, Action)] = &[
    ("Home", "Ctrl+H", Action::Home),
    ("Disable all plugins", "", Action::DisablePlugins),
    ("Extensions", "Ctrl+Shift+X", Action::Extensions),
    ("Themes", "", Action::Themes),
    ("Start / stop focus timer", "", Action::Timer),
    ("New note", "Ctrl+N", Action::NewNote),
    ("Edit note", "Ctrl+E", Action::EditNote),
    ("Live preview", "Ctrl+Shift+E", Action::SplitNote),
    ("Save note", "Ctrl+S", Action::SaveNote),
    ("Note connections", "Ctrl+Alt+G", Action::Connections),
    ("Open note", "Ctrl+O", Action::Open),
    ("Search", "Ctrl+K", Action::Search),
    ("New tab", "Ctrl+T", Action::NewTab),
    ("Close tab", "Ctrl+W", Action::CloseTab),
    ("Reopen closed tab", "Ctrl+Shift+T", Action::Reopen),
    ("Next tab", "Ctrl+Tab", Action::Next),
    ("Previous tab", "Ctrl+Shift+Tab", Action::Previous),
    ("Bookmark current location", "Ctrl+D", Action::Bookmark),
    ("Network", "Ctrl+G", Action::Global),
    ("Map", "Ctrl+Shift+G", Action::Local),
    ("Settings", "Ctrl+,", Action::Settings),
    ("Split vertically", "", Action::SplitVertical),
    ("Split horizontally", "", Action::SplitHorizontal),
    ("Merge panes", "", Action::Merge),
    ("Toggle sidebar", "", Action::Sidebar),
    ("Toggle inspector", "", Action::Inspector),
    ("Library", "", Action::Library),
    ("Collections", "", Action::Database),
    ("Board", "", Action::Canvas),
    ("Open random note", "", Action::Random),
    ("Rebuild index", "", Action::Rebuild),
    ("Fit network", "F", Action::Fit),
    ("Freeze / resume network", "Space", Action::Freeze),
    ("Distraction-free reading", "", Action::Zen),
    ("Find in note", "Ctrl+F", Action::Find),
    ("Replace in vault", "Ctrl+Shift+H", Action::ReplaceVault),
    ("Save or restore layout", "", Action::Layouts),
    ("Recent notes", "", Action::Recent),
    ("Fullscreen", "F11", Action::Fullscreen),
    ("Duplicate tab", "Ctrl+Enter", Action::Duplicate),
    ("Back", "Alt+Left", Action::Back),
    ("Forward", "Alt+Right", Action::Forward),
    ("Network settings", "", Action::GraphSettings),
    ("Bookmarks", "", Action::Bookmarks),
    ("Tags", "", Action::Tags),
    ("Command palette", "Ctrl+P", Action::Palette),
    ("Pin or unpin tab", "", Action::PinTab),
    ("Move tab to next pane", "", Action::MovePane),
    ("Focus next pane", "", Action::NextPane),
    ("Toggle Markdown source", "", Action::Source),
    ("Increase reading size", "Ctrl+Plus", Action::Larger),
    ("Decrease reading size", "Ctrl+Minus", Action::Smaller),
    ("Reset reading size", "Ctrl+0", Action::DefaultSize),
    ("Toggle network arrows", "", Action::Arrows),
    ("Search bookmarks", "", Action::BookmarkScope),
    ("Search all visible notes", "", Action::ClearScope),
    ("Edit keyboard shortcuts", "", Action::Shortcuts),
    ("Spaces and profiles", "", Action::Profiles),
    ("Reset collection filters", "", Action::ResetCollection),
    ("Keep preview tab", "", Action::Presentation),
    ("Today's note", "", Action::Today),
];
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Keys {
    #[serde(skip)]
    reserved: std::sync::OnceLock<std::collections::HashSet<(Modifiers, Key)>>,
    #[serde(deserialize_with = "workspace::known_keys")]
    overrides: std::collections::BTreeMap<Action, String>,
    #[serde(deserialize_with = "workspace::known")]
    favorites: std::collections::BTreeSet<Action>,
    #[serde(deserialize_with = "workspace::known")]
    recent: Vec<Action>,
}
pub(super) fn chord(text: &str) -> Option<(Modifiers, Key)> {
    let mut key = text;
    let mut mods = Modifiers::NONE;
    for (prefix, flag) in [
        ("Ctrl+", Modifiers::COMMAND),
        ("Alt+", Modifiers::ALT),
        ("Shift+", Modifiers::SHIFT),
    ] {
        if let Some(rest) = key.strip_prefix(prefix) {
            mods |= flag;
            key = rest;
        }
    }
    let k = match key {
        "Left" => Key::ArrowLeft,
        "Right" => Key::ArrowRight,
        "," => Key::Comma,
        _ => Key::from_name(key)?,
    };
    if k == Key::Escape {
        return None;
    }
    Some((mods, k))
}
pub(super) fn special(pair: (Modifiers, Key)) -> bool {
    pair == (Modifiers::COMMAND | Modifiers::SHIFT, Key::F)
        || (pair.0.command && matches!(pair.1, Key::Plus | Key::Equals | Key::Minus | Key::Num0))
}
pub(super) fn editor_takes_precedence(binding: &str) -> bool {
    chord(binding).is_some_and(|(m, key)| editor::owns_shortcut(key, m))
}
fn category(k: Action) -> &'static str {
    match k {
        Action::Fit | Action::Freeze | Action::Global | Action::Local | Action::GraphSettings => {
            "Network"
        }
        Action::Timer | Action::Random => "Extensions",
        Action::Duplicate
        | Action::CloseTab
        | Action::NewTab
        | Action::Next
        | Action::Previous
        | Action::Reopen
        | Action::SplitVertical
        | Action::SplitHorizontal
        | Action::Merge
        | Action::Layouts => "Layout",
        Action::Find | Action::Zen => "Reader",
        Action::PinTab => "Layout",
        Action::MovePane => "Layout",
        Action::NextPane => "Layout",
        Action::Source => "Reader",
        Action::Larger => "Reader",
        Action::Smaller => "Reader",
        Action::DefaultSize => "Reader",
        Action::Arrows => "Network",
        Action::BookmarkScope | Action::ReplaceVault => "Search",
        Action::ClearScope => "Search",
        Action::Shortcuts => "Settings",
        Action::Profiles => "Settings",
        Action::ResetCollection => "Collections",
        Action::Presentation => "Layout",
        _ => "Navigation",
    }
}
impl Keys {
    pub(super) fn hint(&self, k: Action) -> String {
        let Some(&(name, _, _)) = ITEMS.iter().find(|v| v.2 == k) else {
            return String::new();
        };
        let key = self.binding(k);
        if key.is_empty() {
            name.to_owned()
        } else {
            format!("{name}   {key}")
        }
    }
    pub(super) fn binding(&self, k: Action) -> &str {
        if let Some(key) = self.overrides.get(&k) {
            return key;
        }
        let default = ITEMS.iter().find(|v| v.2 == k).map_or("", |v| v.1);
        // A saved custom binding predating the editor wins over a new default.
        if matches!(
            k,
            Action::NewNote
                | Action::EditNote
                | Action::SplitNote
                | Action::SaveNote
                | Action::Connections
        ) && self.overrides.values().any(|s| chord(s) == chord(default))
        {
            ""
        } else {
            default
        }
    }
    pub(super) fn reserved(&self, pair: (Modifiers, Key)) -> bool {
        self.reserved
            .get_or_init(|| {
                ITEMS
                    .iter()
                    .filter_map(|item| chord(self.binding(item.2)))
                    .collect()
            })
            .contains(&pair)
            || special(pair)
    }
    pub(super) fn valid(&self) -> bool {
        let mut taken = vec![
            (Modifiers::COMMAND | Modifiers::SHIFT, Key::F),
            (Modifiers::NONE, Key::L),
        ];
        taken.push((Modifiers::COMMAND, Key::Equals));
        for &(_, _, action) in ITEMS {
            let binding = self.binding(action);
            if binding.is_empty() {
                continue;
            }
            let Some(pair) = chord(binding) else {
                return false;
            };
            if taken.contains(&pair)
                || (self.overrides.contains_key(&action) && !pair.0.command && !pair.0.alt)
            {
                return false;
            }
            taken.push(pair);
        }
        self.recent.len() <= 10
    }
    /// Drops the overrides that make the bindings invalid, such as one that a
    /// newer build's default shortcut now collides with. Returns whether
    /// anything changed.
    pub(super) fn repair(&mut self) -> bool {
        if self.valid() {
            return false;
        }
        self.recent.truncate(10);
        while !self.valid() {
            let Some(bad) = self.conflicting_override() else {
                self.overrides.clear();
                break;
            };
            self.overrides.remove(&bad);
        }
        self.reserved.take();
        true
    }
    /// The first override that is unparsable or collides with another binding.
    fn conflicting_override(&self) -> Option<Action> {
        let mut taken: Vec<((Modifiers, Key), Option<Action>)> = vec![
            ((Modifiers::COMMAND | Modifiers::SHIFT, Key::F), None),
            ((Modifiers::NONE, Key::L), None),
            ((Modifiers::COMMAND, Key::Equals), None),
        ];
        for &(_, _, action) in ITEMS {
            let binding = self.binding(action);
            if binding.is_empty() {
                continue;
            }
            let overridden = self.overrides.contains_key(&action).then_some(action);
            let Some(pair) = chord(binding) else {
                return overridden;
            };
            if overridden.is_some() && !pair.0.command && !pair.0.alt {
                return overridden;
            }
            if let Some((_, owner)) = taken.iter().find(|(p, _)| *p == pair) {
                return overridden.or(*owner);
            }
            taken.push((pair, overridden));
        }
        None
    }
    fn set(&mut self, action: Action, key: Option<String>) -> bool {
        let mut next = self.clone();
        next.reserved.take();
        if let Some(k) = key {
            next.overrides.insert(action, k);
        } else {
            next.overrides.remove(&action);
        }
        if !next.valid() {
            return false;
        }
        *self = next;
        true
    }
}
impl App {
    pub(super) fn available(&self, k: Action) -> bool {
        match k {
            Action::SaveNote | Action::EditNote | Action::SplitNote | Action::Connections => {
                self.ws.view() == View::Note
            }
            Action::Random => self.enabled(Contribution::Random) && self.g.notes > 0,
            Action::Timer => self.enabled(Contribution::Timer),
            Action::Fit | Action::Freeze => self.ws.view() == View::Graph && self.ws.section != 1,
            Action::Find => self.selected.is_some_and(|i| i < self.g.notes),
            Action::Reopen => !self.ws.closed.is_empty(),
            Action::Merge | Action::NextPane => self.ws.other.is_some(),
            Action::Source => self.ws.view() == View::Note,
            Action::Presentation => self.ws.current().preview,
            Action::MovePane => self.ws.other.is_some() || self.ws.tabs.len() > 1,
            Action::CloseTab => !self.ws.current().pin,
            Action::Back => !self.ws.current().back.is_empty(),
            Action::Forward => !self.ws.current().forward.is_empty(),
            _ => true,
        }
    }
    pub(super) fn key_conflict(&self, keys: &Keys) -> Option<String> {
        self.extension_rows(extensions::Slot::Command)
            .into_iter()
            .find_map(|r| {
                let chord = chord(&r.shortcut)?;
                keys.reserved(chord)
                    .then(|| format!("{} belongs to {}", r.shortcut, r.id))
            })
    }
    pub(super) fn bindings(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width().min(280.), CONTROL_MD),
                Layout::top_down(Align::Min),
                |ui| {
                    filter_field(
                        ui,
                        &mut self.platform.keys_filter,
                        "Find command or category…",
                    );
                },
            );
            if ui_button(ui, "Reset all", ButtonVariant::Secondary).clicked() {
                self.ws.keys = Default::default();
                self.platform.key_error.clear();
            }
            if ui_button(ui, "Export", ButtonVariant::Secondary).clicked() {
                self.platform.export(&self.root, "keys", &self.ws.keys)
            }
            if ui_button(ui, "Import…", ButtonVariant::Secondary).clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .pick_file()
                {
                    match platform::read_json::<Keys>(&file, 32768) {
                        Ok(keys) if keys.valid() => {
                            if let Some(error) = self.key_conflict(&keys) {
                                self.platform.key_error = error;
                            } else {
                                self.ws.keys = keys;
                                self.platform.key_error.clear();
                            }
                        }
                        _ => self.platform.key_error = "Invalid or conflicting keybindings".into(),
                    }
                }
            }
        });
        ui.small("Select a binding and press Ctrl or Alt with a key. Esc cancels. Pinned commands appear first.");
        if !self.platform.key_error.is_empty() {
            ui.colored_label(tokens().warning, &self.platform.key_error);
        }
        let q = self.platform.keys_filter.to_lowercase();
        for row in self.extension_rows(extensions::Slot::Command) {
            if !row.id.contains(&q) && !row.title.to_lowercase().contains(&q) {
                continue;
            }
            if row.conflict.is_some() || !row.shortcut.is_empty() {
                command_divider(ui);
                ui.horizontal_wrapped(|ui| {
                    glyph(ui, Icon::Code, tokens().secondary);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&row.title).font(medium(13.5)));
                        ui.weak(&row.id);
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(key) = row.conflict {
                            ui.colored_label(
                                tokens().warning,
                                format!("{key} already assigned · palette only"),
                            );
                        } else {
                            if editor_takes_precedence(&row.shortcut) {
                                ui.weak("Editor while writing");
                            }
                            ui_keycap(ui, &row.shortcut);
                        }
                    });
                });
            }
        }
        for &(title, _, k) in ITEMS {
            if !title.to_lowercase().contains(&q) && !category(k).to_lowercase().contains(&q) {
                continue;
            }
            ui.push_id(k, |ui| {
                command_divider(ui);
                ui.horizontal_wrapped(|ui| {
                    let keys = &mut self.ws.keys;
                    let pinned = keys.favorites.contains(&k);
                    let pin = icon_button(
                        ui,
                        Icon::Pin,
                        if pinned {
                            "Unpin command"
                        } else {
                            "Pin command"
                        },
                    );
                    active_rule(ui, &pin, pinned);
                    if pin.clicked() {
                        if pinned {
                            keys.favorites.remove(&k);
                        } else {
                            keys.favorites.insert(k);
                        }
                    }
                    let width = (ui.available_width() - 320.)
                        .max(140.)
                        .min(ui.available_width());
                    ui.allocate_ui_with_layout(
                        vec2(width, CONTROL_MD),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            ui.label(RichText::new(title).font(medium(13.5)));
                            ui.label(
                                RichText::new(k.description())
                                    .size(12.5)
                                    .color(tokens().muted),
                            );
                        },
                    );
                    let tools = &mut self.ws.layout.navigation.toolbar;
                    let active = tools.contains(&k);
                    if ui
                        .add_enabled_ui(active || tools.len() < 8, |ui| {
                            ui_chip_button(ui, "Toolbar", active)
                        })
                        .inner
                        .clicked()
                    {
                        if active {
                            tools.retain(|&a| a != k)
                        } else {
                            tools.push(k)
                        }
                    }
                    let binding = keys.binding(k);
                    let editor_owned = editor_takes_precedence(binding);
                    let name = if self.platform.recording == Some(k) {
                        "Press keys…"
                    } else if binding.is_empty() {
                        "Record"
                    } else {
                        binding
                    };
                    let record = ui_chip_button(ui, name, self.platform.recording == Some(k));
                    let record = if editor_owned {
                        record.on_hover_text(
                            "The focused Markdown editor handles this shortcut while writing.",
                        )
                    } else {
                        record
                    };
                    if record.clicked() {
                        self.platform.recording = Some(k);
                        self.platform.key_error.clear();
                    }
                    if editor_owned {
                        ui.weak("Editor while writing");
                    }
                    if keys.overrides.contains_key(&k)
                        && ui_button_sized(ui, "Reset", ButtonVariant::Ghost, CONTROL_SM).clicked()
                        && !keys.set(k, None)
                    {
                        self.platform.key_error = "Default shortcut is already assigned".into();
                    }
                    if !keys.binding(k).is_empty()
                        && ui_button_sized(ui, "Clear", ButtonVariant::Ghost, CONTROL_SM).clicked()
                    {
                        keys.set(k, Some(String::new()));
                    }
                });
            });
        }
    }
    fn record(&mut self, ctx: &Context, action: Action) {
        let event = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = event else { return };
        self.platform.recording = None;
        ctx.input_mut(|i| {
            i.consume_key(m, key);
        });
        if key == Key::Escape {
            return;
        }
        let mut binding = String::new();
        if m.command || m.ctrl {
            binding.push_str("Ctrl+")
        }
        if m.alt {
            binding.push_str("Alt+")
        }
        if m.shift {
            binding.push_str("Shift+")
        }
        binding.push_str(key.name());
        let mut candidate = self.ws.keys.clone();
        if candidate.set(action, Some(binding)) {
            if let Some(error) = self.key_conflict(&candidate) {
                self.platform.key_error = error;
            } else {
                self.ws.keys = candidate;
                self.platform.key_error.clear();
            }
        } else {
            self.platform.key_error =
                "Reserved or conflicting shortcut. Use Ctrl or Alt with another key.".into();
        }
    }
}
impl App {
    fn open_settings(&mut self, category: usize) {
        self.platform.filter.clear();
        self.category = category;
        self.show_view(View::Settings)
    }
    pub(super) fn execute(&mut self, k: Action, ctx: &Context) {
        self.mark_session_dirty();
        if matches!(
            k,
            Action::Open | Action::Recent | Action::Palette | Action::Layouts | Action::Profiles
        ) {
            self.commands.previous_focus = ctx.memory(|m| m.focused());
            self.commands.replace = false;
        }
        if !matches!(k, Action::Palette | Action::Open) {
            self.ws.keys.recent.retain(|&a| a != k);
            self.ws.keys.recent.insert(0, k);
            self.ws.keys.recent.truncate(10);
        }
        match k {
            Action::NewNote => self.new_note(""),
            Action::Today => {
                self.author.today_requested = true;
                ctx.request_repaint();
            }
            Action::EditNote => self.edit_current(false),
            Action::SplitNote => self.start_split(),
            Action::SaveNote => {
                self.save_current();
                ctx.request_repaint();
            }
            Action::Connections => self.connections(),
            Action::PinTab => {
                let j = self.ws.active;
                self.ws.tabs[j].pin ^= true;
                self.ws.tabs[j].preview = false;
            }
            Action::MovePane => {
                self.capture();
                let j = self.ws.active;
                let dest = self.ws.adjacent(self.ws.current().group);
                self.ws.tabs[j].group = dest;
                self.ws.focus(j);
                self.bind()
            }
            Action::NextPane => {
                if let Some(j) = self
                    .ws
                    .visible_tab(self.ws.adjacent(self.ws.current().group))
                {
                    self.focus_tab(j)
                }
            }
            Action::Source => self.reader.toggle_source(),
            Action::Larger => self.prefs.size = (self.prefs.size + 1.).min(36.),
            Action::Smaller => self.prefs.size = (self.prefs.size - 1.).max(10.),
            Action::DefaultSize => self.prefs.size = reader::Preferences::default().size,
            Action::Arrows => self.ws.graph.style.arrows ^= true,
            Action::BookmarkScope => {
                self.platform.bookmarks_only = true;
                self.execute(Action::Search, ctx);
                self.search()
            }
            Action::ClearScope => {
                self.platform.bookmarks_only = false;
                self.execute(Action::Search, ctx);
                self.search()
            }
            Action::Shortcuts => self.open_settings(settings::SHORTCUTS),
            Action::Profiles => {
                self.commands.mode = 4;
                self.commands.spaces.reset();
            }
            Action::ResetCollection => {
                self.reset_filters();
                self.show_view(View::Library)
            }
            Action::Presentation => {
                let j = self.ws.active;
                self.ws.tabs[j].preview = false;
            }
            Action::Timer => self.timer(),
            Action::Home => self.show_view(View::Home),
            Action::DisablePlugins => {
                self.ws.extensions.safe = true;
                self.lua.invalidate();
                self.platform.host.reload(&self.ws.extensions);
                self.show_view(View::Extensions);
            }
            Action::Extensions => self.show_view(View::Extensions),
            Action::Themes => self.open_settings(settings::APPEARANCE),
            Action::Open | Action::Recent | Action::Palette => {
                self.commands.mode = if k == Action::Palette { 1 } else { 2 };
                self.commands.focus = true;
                self.commands.q.clear();
                self.commands.row = 0;
            }
            Action::Search => {
                self.zen = false;
                self.ws.section = 1;
                self.sidebar = true;
                ctx.memory_mut(|m| m.request_focus(Id::new("note search")));
            }
            Action::NewTab => self.visit(
                Place {
                    view: View::Library,
                    ..Default::default()
                },
                1,
            ),
            Action::CloseTab => {
                self.capture();
                let a = self.ws.active;
                self.ws.close(a);
                self.bind()
            }
            Action::Reopen => {
                if let Some(t) = self.ws.closed.pop() {
                    self.capture();
                    self.ws.tabs.push(t);
                    self.ws.focus(self.ws.tabs.len() - 1);
                    self.bind()
                }
            }
            Action::Next | Action::Previous => {
                let n = self.ws.tabs.len();
                self.focus_tab((self.ws.active + if k == Action::Next { 1 } else { n - 1 }) % n)
            }
            Action::Bookmark => self.bookmark(),
            Action::Global | Action::Local => {
                self.folio.active = false;
                self.show_graph(k == Action::Local)
            }
            Action::Settings => self.show_view(View::Settings),
            Action::SplitVertical | Action::SplitHorizontal => {
                self.ws.horizontal = k == Action::SplitHorizontal;
                self.split_active(self.ws.horizontal);
            }
            Action::Merge => {
                for t in &mut self.ws.tabs {
                    t.group = 0
                }
                self.ws.other = None;
                self.ws.fix();
            }
            Action::Sidebar => self.sidebar ^= true,
            Action::Inspector => {
                let popup = !self.inspector_docks;
                self.inspector_popup = popup && !self.inspector_popup;
                self.ws.right = if popup {
                    self.inspector_popup
                } else {
                    !self.ws.right
                };
            }
            Action::Library => self.show_view(View::Library),
            Action::Database => self.show_view(View::Database),
            Action::Canvas => self.show_view(View::Canvas),
            Action::Random if self.enabled(Contribution::Random) && self.g.notes > 0 => self
                .open_note(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .subsec_nanos() as usize
                        % self.g.notes,
                    None,
                    0,
                ),
            Action::Rebuild => {
                self.invalidate_media(ctx);
                if self.worker.is_none() && self.writer.is_none() {
                    self.pending_root = Some(self.root.clone());
                } else {
                    self.platform.rebuilding = true;
                    self.feed = watch::start(self.root.clone(), ctx.clone());
                }
                self.error.clear();
            }
            Action::Fit => self.fit = true,
            Action::Freeze => {
                self.frozen ^= true;
                self.send(Cmd::Freeze(self.frozen))
            }
            Action::Zen => self.zen ^= true,
            Action::ReplaceVault => self.open_replace(ctx),
            Action::Find => {
                if let Some(i) = self.selected.filter(|&i| i < self.g.notes) {
                    if self.ws.view() != View::Note {
                        self.open_note(i, None, 0)
                    }
                    self.reader.find_open = true
                }
            }
            Action::Layouts => self.commands.mode = 3,
            Action::Fullscreen => {
                self.full ^= true;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.full))
            }
            Action::Duplicate => {
                self.capture();
                self.visit(self.ws.current().page.clone(), 1)
            }
            Action::Back | Action::Forward => self.travel(k == Action::Forward),
            Action::GraphSettings | Action::Bookmarks | Action::Tags => {
                self.sidebar = true;
                self.ws.section = match k {
                    Action::GraphSettings => 4,
                    Action::Bookmarks => 2,
                    _ => 3,
                };
            }
            Action::Random => {}
        }
    }
    pub(super) fn shortcuts(&mut self, ctx: &Context) {
        if let Some(action) = self.platform.recording {
            if self.ws.view() == View::Settings
                && self.category == settings::SHORTCUTS
                && self.ws.section != 1
            {
                self.record(ctx, action);
                return;
            }
            self.platform.recording = None;
        }
        let pop = self.commands.mode != 0;
        let writing = self.author.focused(ctx);
        if writing && self.author.composing() {
            return;
        }
        if writing && self.author.completing() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            return;
        }
        // A property being edited is cancelled before Escape can dismiss
        // anything else, so cancelling never turns into a commit on blur.
        if self.cancel_property_edit(ctx) {
            return;
        }
        // Leave Escape to the focused editor when the shell has nothing to dismiss.
        let can_dismiss = pop
            || self.ws.section == 1
            || self.inspector_popup
            || self.reader.find_open
            || self.zen
            || (self.ws.view() == View::Graph && !ctx.wants_keyboard_input());
        if can_dismiss
            && !Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if pop {
                self.dismiss_palette(ctx);
                return;
            }
            if self.ws.section == 1 {
                if !self.leave_passages(ctx) {
                    self.close_search();
                }
                return;
            }
            if self.inspector_popup {
                self.inspector_popup = false;
                return;
            }
            if self.reader.find_open {
                self.reader.close_find();
                return;
            }
            if self.zen {
                self.zen = false;
                return;
            }
            if !ctx.wants_keyboard_input() && self.ws.view() == View::Graph {
                if self.route.start.is_some() {
                    self.route = Default::default();
                    self.fit = true;
                    self.dirty = true
                } else {
                    self.select(None, false);
                    self.query.clear();
                }
            }
        }
        if pop {
            return;
        }
        let c = Modifiers::COMMAND;
        if Popup::is_any_open(ctx)
            || ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Ime(_))))
        {
            return;
        }
        // egui schedules Tab traversal before commands consume the event.
        // Do not let a reverse tab switch also focus the caption close button.
        if let Some(modifiers) = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                Event::Key {
                    key: Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.command && !modifiers.alt => Some(*modifiers),
                _ => None,
            })
        }) {
            ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
            let chord_mods = if modifiers.shift {
                c | Modifiers::SHIFT
            } else {
                c
            };
            for action in [Action::Next, Action::Previous] {
                if chord(self.ws.keys.binding(action)) == Some((chord_mods, Key::Tab))
                    && ctx.input_mut(|i| i.consume_key(chord_mods, Key::Tab))
                {
                    ctx.memory_mut(|m| m.stop_text_input());
                    self.execute(action, ctx);
                    return;
                }
            }
        }
        if ctx.wants_keyboard_input() && !writing {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(c | Modifiers::SHIFT, Key::F)) {
            self.execute(Action::Search, ctx);
            return;
        }
        if ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, Event::Key { pressed: true, .. }))
        }) {
            for &(_, _, k) in ITEMS {
                let Some((m, key)) = chord(self.ws.keys.binding(k)) else {
                    continue;
                };
                if writing
                    && (!m.command && !m.alt
                        || k == Action::Duplicate
                        || editor::owns_shortcut(key, m))
                {
                    continue;
                }
                if self.available(k)
                    && ctx.input_mut(|input| {
                        let exact = input.events.iter().any(|event| {
                            let Event::Key {
                                key: pressed,
                                pressed: true,
                                modifiers,
                                ..
                            } = event
                            else {
                                return false;
                            };
                            *pressed == key
                                && modifiers.shift == m.shift
                                && modifiers.alt == m.alt
                                && (modifiers.command || modifiers.ctrl) == m.command
                        });
                        exact && input.consume_key(m, key)
                    })
                {
                    self.execute(k, ctx);
                    return;
                }
            }
        }
        if ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, Event::Key { pressed: true, .. }))
        }) {
            for row in self.extension_rows(extensions::Slot::Command) {
                if let Some((mods, key)) = chord(&row.shortcut) {
                    if writing && (!mods.command && !mods.alt || editor::owns_shortcut(key, mods)) {
                        continue;
                    }
                    if ctx
                        .input_mut(|i| i.modifiers.matches_exact(mods) && i.consume_key(mods, key))
                    {
                        self.invoke_extension(&row.id, ctx);
                        return;
                    }
                }
            }
        }
        if self.ws.keys.binding(Action::Larger) == "Ctrl+Plus"
            && ctx.input_mut(|i| i.consume_key(c, Key::Equals))
        {
            self.execute(Action::Larger, ctx);
        }
        for (button, next) in [
            (PointerButton::Extra1, false),
            (PointerButton::Extra2, true),
        ] {
            if ctx.input(|i| i.pointer.button_clicked(button)) {
                self.travel(next)
            }
        }
        if self.ws.view() == View::Graph && self.ws.section != 1 {
            ctx.input(|i| {
                if !i.modifiers.any() && i.key_pressed(Key::L) && self.selected.is_some() {
                    self.route = Default::default();
                    self.filters.local ^= true;
                    self.dirty = true;
                    self.fit = true
                }
            })
        }
    }
    fn dismiss_palette(&mut self, ctx: &Context) {
        self.commands.mode = 0;
        self.commands.dismissed = true;
        if let Some(id) = self.commands.previous_focus.take() {
            ctx.memory_mut(|m| m.request_focus(id))
        }
    }
    fn workspace_dialog(&mut self, ui: &mut Ui, ctx: &Context, max: f32) {
        ui.horizontal(|ui| {
            ui.heading("Saved layouts");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Close layouts   Esc").clicked() {
                    self.dismiss_palette(ctx);
                }
            });
        });
        if self.ws.layouts.is_empty() {
            ui.weak("Save the current tabs, panels and appearance to reuse them later.");
        }
        if self.layout_tools(ui) {
            self.commands.mode = 0;
            return;
        }
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let valid = !self.commands.workspace.trim().is_empty();
                let clicked = ui_button_enabled(
                    ui,
                    valid,
                    if self.commands.replace {
                        "Overwrite?"
                    } else {
                        "Save layout"
                    },
                    ButtonVariant::Primary,
                )
                .clicked();
                let name = ui_text_input(ui, &mut self.commands.workspace, "Layout name", None);
                if name.changed() {
                    self.commands.replace = false;
                }
                let submit = name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if submit {
                    name.request_focus();
                }
                if !self.commands.workspace.trim().is_empty() && (clicked || submit) {
                    if self.ws.layouts.contains_key(self.commands.workspace.trim())
                        && !self.commands.replace
                    {
                        self.commands.replace = true;
                        return;
                    }
                    self.commands.replace = false;
                    self.capture();
                    self.ws.left = self.sidebar;
                    self.ws.layouts.insert(
                        self.commands.workspace.trim().to_owned(),
                        self.ws.layout.clone(),
                    );
                    self.commands.workspace.clear();
                }
            })
        });
        ScrollArea::vertical().max_height(max).show(ui, |ui| {
            for (name, layout) in self.ws.layouts.clone() {
                command_divider(ui);
                ui.push_id(&name, |ui| {
                    ui.label(RichText::new(&name).font(semibold(14.5)));
                    ui.horizontal_wrapped(|ui| {
                        if ui_button(ui, "Restore", ButtonVariant::Secondary).clicked() {
                            self.restore_layout(layout.clone());
                            self.commands.mode = 0
                        }
                        if ui_button(ui, "Duplicate", ButtonVariant::Ghost).clicked() {
                            let mut suffix = 1;
                            while self
                                .ws
                                .layouts
                                .contains_key(&format!("{name} copy {suffix}"))
                            {
                                suffix += 1;
                            }
                            self.ws
                                .layouts
                                .insert(format!("{name} copy {suffix}"), layout);
                        }
                        let mut startup = self.ws.startup_layout.as_ref() == Some(&name);
                        if ui_toggle(ui, &mut startup, "Use at startup").changed() {
                            self.ws.startup_layout = startup.then(|| name.clone());
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui_button_sized(ui, "Remove", ButtonVariant::Ghost, CONTROL_SM)
                                .clicked()
                            {
                                self.ws.layouts.remove(&name);
                                if self.ws.startup_layout.as_ref() == Some(&name) {
                                    self.ws.startup_layout = None;
                                }
                                if self.commands.workspace.trim() == name {
                                    self.commands.replace = false;
                                }
                            }
                        });
                    });
                });
            }
        });
    }
    pub(super) fn palette(&mut self, ctx: &Context) {
        // egui keeps the palette's modal layer for one more pass, so a widget
        // behind it surrenders the focus restored on dismissal. Restore it
        // once more, unless something else took focus meanwhile.
        if let Some(id) = self.commands.refocus.take() {
            if self.commands.mode == 0 && ctx.memory(|m| m.focused()).is_none() {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        self.palette_frame(ctx);
        if std::mem::take(&mut self.commands.dismissed) && self.commands.mode == 0 {
            self.commands.refocus = ctx.memory(|m| m.focused());
        }
    }
    fn palette_frame(&mut self, ctx: &Context) {
        let mode = self.commands.mode;
        if mode == 0 {
            return;
        }
        let extra = if mode == 1 {
            self.extension_rows(extensions::Slot::Command)
        } else {
            Vec::new()
        };
        let mut chosen = None;
        let mut miss = None;
        let mut spaces = catalog::PickerExit::Stay;
        let id = Id::new(("palette", mode));
        let window = ctx.content_rect();
        let target = if ctx.input(|i| i.modifiers.alt) {
            3
        } else {
            open_mode(ctx)
        };
        let reserve = if mode == 3 { 142. } else { 172. };
        let max = (window.height() - reserve).clamp(68., 360.);
        let response = Modal::new(id)
            .area(Modal::default_area(id).anchor(
                Align2::CENTER_TOP,
                [0., ((window.height() - max - 124.) * 0.3).max(4.)],
            ))
            .frame(eframe::egui::Frame::NONE)
            .show(ctx, |ui| {
                squircle_floating_panel(
                    ui,
                    tokens().elevated,
                    Stroke::new(1_f32, tokens().strong),
                    radius_lg(),
                    Margin::same(12),
                    |ui| {
                        ui.set_width((window.width() - 64.).clamp(220., 590.));
                        if mode == 3 {
                            self.workspace_dialog(ui, ctx, max);
                            return;
                        }
                        if mode == 4 {
                            spaces = self.space_picker(ui, ctx, max);
                            return;
                        }
                        let opening = self.commands.focus;
                        let populated = !self.commands.q.is_empty();
                        let mut clear = false;
                        let prompt = match (mode, ui.available_width() >= 330.) {
                            (1, true) => "Find a command",
                            (1, false) => "Commands",
                            (_, true) => "Note, alias, #heading or :line",
                            _ => "Find a note",
                        };
                        let mut r = ui_search_hero(
                            ui,
                            &mut self.commands.q,
                            prompt,
                            id.with("input"),
                            |ui| {
                                if populated {
                                    clear = icon_button(ui, Icon::Close, "Clear search").clicked();
                                }
                            },
                        );
                        if clear {
                            self.commands.q.clear();
                            r.mark_changed();
                        }
                        if opening || clear {
                            r.request_focus();
                            self.commands.focus = false;
                        }
                        if r.changed() {
                            self.commands.row = 0;
                        }
                        let q = if mode == 2 {
                            self.commands.q.replace('\\', "/").to_lowercase()
                        } else {
                            self.commands.q.to_lowercase()
                        };
                        let snapshot = Arc::downgrade(&self.g);
                        if mode == 1
                            || (opening && self.commands.jumps.is_some())
                            || self.commands.ranked_query != self.commands.q
                            || self.commands.ranked_mode != mode
                            || !self.commands.snapshot.ptr_eq(&snapshot)
                            || (q.is_empty() && self.commands.recent != self.ws.recent)
                        {
                            let jumps = if mode == 2 {
                                quick_jumps(&self.g, &self.ws.current().page, &self.commands.q)
                            } else {
                                None
                            };
                            let mut rows: Vec<(i32, usize)> = if mode == 1 {
                                ITEMS
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, &(s, _, k))| {
                                        if !self.available(k) {
                                            return None;
                                        }
                                        let rank = score(&s.to_lowercase(), &q).or_else(|| {
                                            score(&k.description().to_lowercase(), &q)
                                                .map(|cost| cost.saturating_add(100))
                                        })?;
                                        let bonus = if self.ws.keys.favorites.contains(&k) {
                                            100
                                        } else {
                                            self.ws
                                                .keys
                                                .recent
                                                .iter()
                                                .position(|&a| a == k)
                                                .map_or(0, |x| 10 - x as i32)
                                        };
                                        Some((rank.saturating_sub(bonus), i))
                                    })
                                    .collect()
                            } else if let Some(marks) = &jumps {
                                marks.keys().map(|&i| (0, i)).collect()
                            } else {
                                self.g.nodes[..self.g.notes]
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, n)| {
                                        if q.is_empty() {
                                            return Some((
                                                self.ws
                                                    .recent
                                                    .iter()
                                                    .position(|p| p == &n.path)
                                                    .unwrap_or(1000)
                                                    as i32,
                                                i,
                                            ));
                                        }
                                        let title = n.title.to_lowercase();
                                        if n.search == q
                                            || n.search.strip_suffix(".md") == Some(q.as_str())
                                        {
                                            return Some((-2, i));
                                        }
                                        if title == q {
                                            return Some((-1, i));
                                        }
                                        let cost = score(&title, &q)
                                            .into_iter()
                                            .chain(score(&n.search, &q))
                                            .chain(
                                                self.nav
                                                    .aliases
                                                    .get(i)
                                                    .into_iter()
                                                    .flatten()
                                                    .filter_map(|a| score(a, &q)),
                                            )
                                            .min()?;
                                        Some((cost, i))
                                    })
                                    .collect()
                            };
                            rows.extend(extra.iter().enumerate().filter_map(|(i, row)| {
                                score(&row.title.to_lowercase(), &q).map(|v| (v, ITEMS.len() + i))
                            }));
                            rows.sort_unstable();
                            self.commands.rows = rows;
                            self.commands.snapshot = snapshot;
                            self.commands.jumps = jumps;
                            self.commands.ranked_query.clone_from(&self.commands.q);
                            self.commands.ranked_mode = mode;
                            self.commands.recent.clone_from(&self.ws.recent);
                        }
                        let p = &mut self.commands;
                        let rows = &p.rows;
                        let last = rows.len().saturating_sub(1);
                        let step = ctx.input(|i| {
                            i.key_pressed(Key::ArrowDown) as isize
                                - i.key_pressed(Key::ArrowUp) as isize
                        });
                        p.row = p.row.saturating_add_signed(step).min(last);
                        let current = p.row;
                        if !clear && ctx.input(|i| i.key_pressed(Key::Enter)) {
                            chosen = rows.get(current).map(|r| r.1);
                            if chosen.is_none() && (mode == 1 || r.has_focus() || r.lost_focus()) {
                                r.request_focus();
                            }
                        }
                        let t = tokens();
                        let scope = if mode == 1 {
                            "Commands"
                        } else if p.q.is_empty() && !p.recent.is_empty() {
                            "Notes · recent first"
                        } else {
                            "Notes"
                        };
                        ui.horizontal(|ui| {
                            ui.add_space(SPACE_SM);
                            caption(ui, scope);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(SPACE_SM);
                                if !rows.is_empty() {
                                    caption(ui, &format!("{} of {}", current + 1, rows.len()));
                                }
                            });
                        });
                        if rows.is_empty() {
                            let (title, hint) = if mode == 1 {
                                ("No matching commands", "Try a verb like Open or Toggle.")
                            } else if p.jumps.is_some() {
                                (
                                    "Location not found",
                                    "Check the note, heading, block ID or line number.",
                                )
                            } else if self.g.notes == 0 {
                                (
                                    "No indexed notes",
                                    "There are no notes to open in this space.",
                                )
                            } else {
                                (
                                    "No matching notes",
                                    "Try a shorter title, alias or folder name.",
                                )
                            };
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(title).font(semibold(BODY)).color(t.text));
                                ui.label(RichText::new(hint).font(medium(META)).color(t.secondary));
                            });
                            if mode == 2 && !p.q.trim().is_empty() && !self.route.waiting() {
                                ui.horizontal_wrapped(|ui| {
                                    if self.g.notes > 0
                                        && ui_button(ui, "Search text", ButtonVariant::Secondary)
                                            .clicked()
                                    {
                                        miss = Some(QuickMiss::Search(quick_literal(&p.q)));
                                    }
                                    if p.jumps.is_none() {
                                        if let Some(path) = quick_name(&p.q)
                                            .filter(|path| self.author.can_edit(path))
                                        {
                                            if ui_button(
                                                ui,
                                                "Create note…",
                                                ButtonVariant::Secondary,
                                            )
                                            .clicked()
                                            {
                                                miss = Some(QuickMiss::Create(path));
                                            }
                                        }
                                    }
                                });
                            }
                        } else {
                            let height = 48. + 2. * f32::from(t.font_delta.max(0));
                            let mut scroll = ScrollArea::vertical()
                                .id_salt(id.with("results"))
                                .max_height(max);
                            if opening || step != 0 || r.changed() {
                                let stride = height + ui.spacing().item_spacing.y;
                                let half = (max / stride).floor() as usize / 2;
                                scroll = scroll.vertical_scroll_offset(
                                    current.saturating_sub(half) as f32 * stride,
                                );
                            }
                            scroll.show_rows(ui, height, rows.len(), |ui, range| {
                                for j in range {
                                    let i = rows[j].1;
                                    let description;
                                    let (title, detail, key, icon, color) = if mode == 2 {
                                        let n = &self.g.nodes[i];
                                        (
                                            n.title.as_str(),
                                            if let Some(&mark) =
                                                p.jumps.as_ref().and_then(|m| m.get(&i))
                                            {
                                                let line = n
                                                    .info
                                                    .lines
                                                    .partition_point(|&pos| pos <= mark);
                                                description = format!("Line {line} · {}", n.path);
                                                description.as_str()
                                            } else {
                                                n.path.as_str()
                                            },
                                            "",
                                            Icon::File,
                                            n.color(),
                                        )
                                    } else if let Some(&(name, _, action)) = ITEMS.get(i) {
                                        description = format!(
                                            "{} · {}",
                                            category(action),
                                            action.description()
                                        );
                                        (
                                            name,
                                            description.as_str(),
                                            self.ws.keys.binding(action),
                                            action.icon(),
                                            t.lavender,
                                        )
                                    } else if let Some(ext) = extra.get(i - ITEMS.len()) {
                                        (
                                            ext.title.as_str(),
                                            ext.id.as_str(),
                                            ext.shortcut.as_str(),
                                            Icon::Code,
                                            t.lavender,
                                        )
                                    } else {
                                        continue;
                                    };
                                    let (rect, res) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), height),
                                        Sense::click(),
                                    );
                                    let active = current == j;
                                    res.widget_info(|| {
                                        WidgetInfo::selected(
                                            WidgetType::SelectableLabel,
                                            res.enabled(),
                                            active,
                                            format!("{title}, {detail}"),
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
                                    draw_icon(ui, rect.left_center() + vec2(20., 0.), icon, color);
                                    let text =
                                        palette_hint(ui, rect.with_min_x(rect.left() + 38.), key);
                                    let text = text.with_max_x(text.right() - SPACE_SM);
                                    let split = rect.center().y + 1.;
                                    ellipsis(
                                        ui,
                                        text.with_min_y(rect.top() + 3.).with_max_y(split),
                                        title,
                                        semibold(BODY),
                                        t.text,
                                        Align::Min,
                                    );
                                    ellipsis(
                                        ui,
                                        text.with_min_y(split).with_max_y(rect.bottom() - 3.),
                                        detail,
                                        medium(META),
                                        t.secondary,
                                        Align::Min,
                                    );
                                    if res.clicked() {
                                        chosen = Some(i);
                                    }
                                    res.on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text(detail);
                                }
                            });
                        }
                        ui_menu_separator(ui);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_XS;
                            if !rows.is_empty() {
                                let (key, verb) = match (mode, target) {
                                    (1, _) => ("Enter", "Run"),
                                    (_, 3) => ("Alt+Enter", "Preview"),
                                    (_, 2) => ("Shift+Enter", "Split"),
                                    (_, 1) => ("Ctrl+Enter", "New tab"),
                                    _ => ("Enter", "Open"),
                                };
                                ui_keycap(ui, key);
                                ui.label(RichText::new(verb).font(semibold(META)).color(t.text));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui_keycap(ui, "Esc");
                                if ui.available_width() >= 60. {
                                    ui.small("Close");
                                }
                                if !rows.is_empty() {
                                    let tip = if mode == 2 && ui.available_width() >= 310. {
                                        "Ctrl: New tab    Shift: Split    Alt: Preview"
                                    } else {
                                        "Up / Down to move"
                                    };
                                    let width = ui
                                        .painter()
                                        .layout_no_wrap(tip.into(), medium(META), t.secondary)
                                        .size()
                                        .x;
                                    if ui.available_width() >= width + SPACE_SM {
                                        ui.add_space(SPACE_SM);
                                        ui.label(
                                            RichText::new(tip)
                                                .font(medium(META))
                                                .color(t.secondary),
                                        );
                                    }
                                }
                            });
                        });
                    },
                );
            });
        if response.should_close() {
            self.dismiss_palette(ctx);
            return;
        }
        match spaces {
            catalog::PickerExit::Stay => {}
            catalog::PickerExit::Close => {
                self.dismiss_palette(ctx);
                ctx.request_repaint();
                return;
            }
            catalog::PickerExit::Settings => {
                self.dismiss_palette(ctx);
                self.open_settings(settings::VAULT);
                return;
            }
        }
        if let Some(action) = miss {
            self.dismiss_palette(ctx);
            match action {
                QuickMiss::Search(query) => {
                    self.close_search();
                    self.query = query;
                    self.execute(Action::Search, ctx);
                    self.search();
                }
                QuickMiss::Create(path) => self.new_note(&path),
            }
            ctx.request_repaint();
            return;
        }
        if let Some(i) = chosen {
            self.commands.mode = 0;
            if mode == 1 {
                if let Some(item) = ITEMS.get(i) {
                    // A command that opens another palette mode would save the
                    // transient palette input as its focus; keep the focus
                    // saved before the command palette so Esc restores it.
                    let outer = self.commands.previous_focus;
                    self.execute(item.2, ctx);
                    if self.commands.mode != 0 {
                        self.commands.previous_focus = outer;
                    }
                } else if let Some(row) = extra.get(i - ITEMS.len()) {
                    self.invoke_extension(&row.id, ctx);
                }
            } else {
                let mark = self
                    .commands
                    .jumps
                    .as_ref()
                    .and_then(|m| m.get(&i))
                    .copied();
                self.open_note(i, mark, target)
            }
        }
    }
}
fn command_divider(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().hline(
        line.x_range(),
        line.center().y,
        Stroke::new(1_f32, tokens().subtle),
    );
}
fn palette_hint(ui: &mut Ui, rect: Rect, hint: &str) -> Rect {
    if hint.is_empty() {
        return rect;
    }
    let width = ui
        .painter()
        .layout_no_wrap(hint.to_owned(), medium(11.5), tokens().secondary)
        .size()
        .x
        + 14.;
    if rect.width() < width + 124. {
        return rect;
    }
    let bounds = rect.shrink2(vec2(8., 0.));
    let mut keys = ui.new_child(
        UiBuilder::new()
            .max_rect(bounds.with_min_x(bounds.right() - width))
            .layout(Layout::left_to_right(Align::Center)),
    );
    ui_keycap(&mut keys, hint);
    rect.with_max_x(bounds.right() - width - SPACE_SM)
}
pub(super) fn open_mode(ctx: &Context) -> u8 {
    ctx.input(|i| {
        if i.modifiers.shift {
            2
        } else if i.modifiers.command {
            1
        } else {
            0
        }
    })
}
#[cfg(test)]
mod registry_tests {
    use super::*;

    fn quick_fixture(entries: &[(&str, &str)]) -> Graph {
        let files = entries
            .iter()
            .map(|&(path, text)| {
                (
                    path.to_owned(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(text)),
                    },
                )
            })
            .collect();
        Graph::build(&files)
    }

    #[test]
    fn quick_locations_preserve_literal_names_and_index_offsets() {
        let md = "# Draft\r\n\r\nCafé\r\n\r\n## Data\r\n\r\nA ray ^R1";
        let g = quick_fixture(&[
            ("A/Atlas.md", md),
            ("B/Atlas.md", md),
            ("Atlas#Tag.md", "body"),
        ]);
        let here = Place {
            view: View::Note,
            path: "A/Atlas.md".into(),
            ..Default::default()
        };
        let i = g.path_id(&here.path).unwrap();
        let source = &g.nodes[i].info.source;
        let marks = |s: &str| quick_jumps(&g, &here, s).unwrap();
        assert_eq!(marks("Atlas#Draft#Data").len(), 2);
        assert_eq!(
            marks(r"A\Atlas.md#data")[&i],
            source.find("## Data").unwrap()
        );
        assert_eq!(marks(":5")[&i], source.find("## Data").unwrap());
        assert_eq!(marks("#^R1")[&i], source.find("A ray").unwrap());
        for bad in ["Atlas:0", "Atlas:90", "Atlas#Missing", "#^r1", "Atlas#"] {
            assert!(marks(bad).is_empty());
        }
        assert!(quick_jumps(&g, &here, "Atlas#Tag").is_none());
        assert!(quick_jumps(&g, &here, "Atl").is_none());
        let home = Place {
            view: View::Home,
            ..here
        };
        assert!(quick_jumps(&g, &home, "#Draft").is_none());
        assert!(quick_jumps(&g, &home, ":5").is_none());
    }

    #[test]
    fn quick_miss_never_treats_the_phrase_as_query_syntax() {
        for needle in [r#"@p OR "red" -x"#, r"a\b/.*", "path:\\", "tag:#test"] {
            let g = quick_fixture(&[("A.md", needle), ("B.md", "red other")]);
            let q = quick_literal(needle);
            assert!(q.starts_with("content:"));
            assert_eq!(search::color_matches(&g, &q).unwrap(), [true, false]);
        }
        assert_eq!(quick_name(r"Field\Blue").as_deref(), Some("Field/Blue.md"));
        for bad in ["", "../Blue", "C:/Blue", "NUL", "X#Y", "a:5", "trailing."] {
            assert!(quick_name(bad).is_none());
        }
    }

    #[test]
    fn removed_commands_are_dropped_from_saved_keys() {
        let keys: Keys = serde_json::from_str(
            r#"{"overrides":{"health":"Ctrl+J","home":"Ctrl+J"},
                "favorites":["activity","home"],"recent":["learning","grid","fit"]}"#,
        )
        .unwrap();
        assert!(keys.valid());
        assert_eq!(keys.binding(Action::Home), "Ctrl+J");
        assert_eq!(keys.overrides.len(), 1);
        assert_eq!(
            keys.favorites.iter().copied().collect::<Vec<_>>(),
            [Action::Home]
        );
        assert_eq!(keys.recent, [Action::Fit]);
    }
    #[test]
    fn repair_drops_only_the_conflicting_override() {
        let mut keys = Keys::default();
        assert!(keys.set(Action::Home, Some("Ctrl+J".into())));
        // A newer build gives another command Ctrl+J by default: simulate it by
        // binding a second override to the same chord behind the check's back.
        let other = ITEMS
            .iter()
            .map(|i| i.2)
            .find(|a| *a != Action::Home)
            .unwrap();
        keys.overrides.insert(other, "Ctrl+J".into());
        assert!(!keys.valid());
        assert!(keys.repair());
        assert!(keys.valid());
        assert_eq!(keys.overrides.len(), 1);
        assert!(!keys.repair());
    }
    #[test]
    fn bindings_reject_conflicts_and_keep_last_good_value() {
        let mut keys = Keys::default();
        assert!(keys.valid());
        assert!(keys.set(Action::Home, Some("Ctrl+J".into())));
        for bad in [
            "Ctrl+K",
            "Ctrl+Shift+F",
            "Alt+ArrowLeft",
            "Escape",
            "J",
            "Ctrl+Unknown",
        ] {
            assert!(!keys.set(Action::Home, Some(bad.into())));
        }
        assert_eq!(keys.binding(Action::Home), "Ctrl+J");
        assert_eq!(keys.hint(Action::Home), "Home   Ctrl+J");
        assert!(keys.set(Action::Home, Some(String::new())));
        assert_eq!(keys.hint(Action::Home), "Home");
        assert!(keys.set(Action::Home, None));
        assert_eq!(keys.binding(Action::Home), "Ctrl+H");
    }
    #[test]
    fn ime_composition_does_not_trigger_a_palette_binding() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let _ = ctx.run(
            RawInput {
                events: vec![
                    Event::Ime(ImeEvent::Preedit("入力".into())),
                    Event::Key {
                        key: Key::P,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.shortcuts(ctx),
        );
        assert_eq!(app.commands.mode, 0);
    }
    #[test]
    fn esc_from_spaces_opened_via_command_palette_restores_editor_focus() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let editor = Id::new("test editor");
        let mut text = String::new();
        let mut frame = |app: &mut App, events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    eframe::egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(eframe::egui::TextEdit::multiline(&mut text).id(editor));
                    });
                    app.palette(ctx);
                },
            );
        };
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        ctx.memory_mut(|m| m.request_focus(editor));
        frame(&mut app, Vec::new());
        assert_eq!(ctx.memory(|m| m.focused()), Some(editor));
        app.execute(Action::Palette, &ctx);
        frame(&mut app, Vec::new());
        assert_ne!(ctx.memory(|m| m.focused()), Some(editor));
        frame(
            &mut app,
            vec![Event::Text("Spaces and profiles".into()), key(Key::Enter)],
        );
        assert_eq!(app.commands.mode, 4, "mode 1 opened the space picker");
        frame(&mut app, Vec::new());
        frame(&mut app, vec![key(Key::Escape)]);
        assert_eq!(app.commands.mode, 0);
        frame(&mut app, Vec::new());
        assert_eq!(ctx.memory(|m| m.focused()), Some(editor));
    }
    #[test]
    fn switching_tabs_does_not_focus_the_caption_or_swallow_quick_open() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.execute(Action::NewTab, &ctx);
        let original = app.ws.active;
        let mut frame = |key, modifiers| {
            let _ = ctx.run(
                RawInput {
                    events: vec![Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    app.shortcuts(ctx);
                    chrome::caption(ctx);
                },
            );
            assert!(ctx.memory(|m| m.focused()).is_none());
            (app.ws.active, app.commands.mode)
        };
        let (other, _) = frame(Key::Tab, Modifiers::COMMAND);
        assert_ne!(other, original);
        assert_eq!(
            frame(Key::Tab, Modifiers::COMMAND | Modifiers::SHIFT).0,
            original
        );
        assert_eq!(frame(Key::O, Modifiers::COMMAND).1, 2);
    }

    #[test]
    fn custom_chord_respects_text_entry_and_runs_in_shell() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        assert!(app.ws.keys.set(Action::Extensions, Some("Ctrl+J".into())));
        for typing in [true, false] {
            let _ = ctx.run(
                RawInput {
                    events: vec![Event::Key {
                        key: Key::J,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    let field = Id::new("entry");
                    ctx.memory_mut(|m| {
                        if typing {
                            m.request_focus(field)
                        } else {
                            m.surrender_focus(field)
                        }
                    });
                    app.shortcuts(ctx);
                },
            );
            assert_eq!(
                app.ws.view(),
                if typing {
                    View::Graph
                } else {
                    View::Extensions
                }
            );
        }
    }

    #[test]
    fn focused_editor_shortcuts_take_precedence_over_remaps_and_respect_ime() {
        let fixture = crate::fixture::Fixture::new();
        let root = fixture.0.join("space");
        std::fs::create_dir(&root).unwrap();
        let store = storage::Store::at(&root, &fixture.0).unwrap();
        let base = store.create("Note.md", "hello").unwrap();

        let ctx = Context::default();
        let mut app = App::new(root.clone(), &ctx);
        // Remap a global command to Ctrl+B, which the focused Markdown editor owns for Bold.
        assert!(app.ws.keys.set(Action::Home, Some("Ctrl+B".into())));
        assert!(editor_takes_precedence(app.ws.keys.binding(Action::Home)));
        assert!(!editor_takes_precedence(
            app.ws.keys.binding(Action::SaveNote)
        ));

        let files: crate::parse::Files = [(
            "Note.md".into(),
            crate::parse::File {
                stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan(&base.text)),
            },
        )]
        .into_iter()
        .collect();
        app.g = Arc::new(Graph::build(&files));
        app.author.reopen_from(Ok(store));
        app.open_note(0, None, 0);
        app.edit_current(false);

        // Render once so the Markdown editor mounts and gains focus.
        for _ in 0..2 {
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    app.note_desk(ui, "Note.md", Some(0), false);
                });
            });
        }
        assert!(app.author.focused(&ctx));
        assert_eq!(app.ws.view(), View::Note);

        // With the Markdown editor focused, Ctrl+B must NOT switch to Home; it formats in the editor.
        let _ = ctx.run(
            RawInput {
                events: vec![
                    Event::Key {
                        key: Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    },
                    Event::Key {
                        key: Key::B,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                CentralPanel::default().show(ctx, |ui| {
                    app.note_desk(ui, "Note.md", Some(0), false);
                });
            },
        );
        assert_eq!(app.ws.view(), View::Note);

        // During active IME composition, Escape / shortcuts must not be consumed by app shell.
        app.zen = true;
        let _ = ctx.run(
            RawInput {
                events: vec![
                    Event::Ime(ImeEvent::Enabled),
                    Event::Ime(ImeEvent::Preedit("に".into())),
                ],
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    app.note_desk(ui, "Note.md", Some(0), false);
                });
            },
        );
        assert!(app.author.composing());
        let _ = ctx.run(
            RawInput {
                events: vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
            },
        );
        assert!(app.zen, "IME composition must prevent global Esc dismissal");

        // Outside editor focus, Ctrl+B runs the remapped Home command.
        ctx.memory_mut(|m| m.stop_text_input());
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let _ = ctx.run(
            RawInput {
                events: vec![Event::Key {
                    key: Key::B,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |ctx| app.shortcuts(ctx),
        );
        assert_eq!(app.ws.view(), View::Home);
    }
}
