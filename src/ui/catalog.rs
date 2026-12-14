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
            Entry {
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(80)
                    .collect(),
                path,
                profile: self.default_profile.clone(),
                icon: "◆".into(),
                color: [177, 153, 246],
                favorite: false,
            }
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
