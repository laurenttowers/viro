use super::*;
mod controls;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Personalization {
    schema_version: u8,
    appearance: theme::Appearance,
    navigation: panels::Navigation,
    dashboard: dashboard::Dashboard,
    reader: reader::Preferences,
    shortcuts: commands::Keys,
    scale: f32,
    reduced_motion: bool,
    start_home: bool,
    dense: bool,
    hide_counts: bool,
    do_not_disturb: bool,
}
impl Personalization {
    fn valid(&self) -> bool {
        self.schema_version == 1
            && self.appearance.valid()
            && self.navigation.valid()
            && self.dashboard.valid()
            && self.reader.valid()
            && self.shortcuts.valid()
            && (0.75..=2.).contains(&self.scale)
    }
}
pub(super) const APPEARANCE: usize = 0;
pub(super) const READER: usize = 1;
pub(super) const NAVIGATION: usize = 2;
pub(super) const GRAPH: usize = 3;
pub(super) const SEARCH: usize = 4;
pub(super) const SHORTCUTS: usize = 5;
pub(super) const VAULT: usize = 6;
const CATEGORIES: [(&str, Icon, &str); 7] = [
    (
        "Appearance & Themes",
        Icon::Eye,
        "scale motion speed spacing font theme accent colors windows contrast notifications disturb startup",
    ),
    (
        "Reader & Typography",
        Icon::Book,
        "size height paragraph text font weight width wrap code reading",
    ),
    ("Navigation", Icon::Layers, "sidebar inspector layout icons order toolbar"),
    ("Network", Icon::Graph, "graph groups physics node filters arrows lens map"),
    ("Search", Icon::Search, "history delay"),
    ("Shortcuts", Icon::Code, "bindings keys commands keyboard"),
    (
        "Space",
        Icon::Folder,
        "vault folder profile index rebuild storage backup export import reset path update version release",
    ),
];
fn row(ui: &mut Ui, label: &str, control: impl FnOnce(&mut Ui)) {
    if ui.available_width() < 344. {
        ui.label(RichText::new(label).color(tokens().text));
        control(ui);
    } else {
        ui.horizontal(|ui| {
            ui.set_min_height(36.);
            ui.label(RichText::new(label).color(tokens().text));
            ui.with_layout(Layout::right_to_left(Align::Center), control);
        });
    }
    ui.separator();
}
impl App {
    pub(super) fn recover_workspace(&mut self) {
        let backup = || -> std::io::Result<()> {
            use std::io::Write;
            let file = cache::workspace(&self.root, &self.platform.profile)
                .ok_or_else(|| std::io::Error::other("Storage unavailable"))?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let mut out =
                std::fs::File::create_new(file.with_extension(format!("invalid-{stamp}.bak")))?;
            out.write_all(&self.last_saved)?;
            out.sync_all()
        };
        match backup() {
            Ok(()) => {
                self.restore_error = false;
                self.platform.backup_error.clear();
            }
            Err(e) => self.platform.backup_error = format!("Backup failed · {e}"),
        }
    }
    pub(super) fn pick_vault(&mut self, _ctx: &Context) {
        if let Some(p) = rfd::FileDialog::new().pick_folder() {
            if p != self.root || self.worker.is_none() {
                let mut p = p;
                self.platform.pending_profile = Some(catalog::startup(&mut p, true));
                self.pending_root = Some(p)
            }
        }
    }
    fn personalization(&self) -> Personalization {
        Personalization {
            schema_version: 1,
            appearance: self.ws.appearance.clone(),
            navigation: self.ws.navigation.clone(),
            dashboard: self.ws.dashboard.clone(),
            reader: self.prefs.clone(),
            shortcuts: self.ws.keys.clone(),
            scale: self.ws.scale.unwrap_or(1.),
            reduced_motion: self.ws.reduced_motion,
            start_home: self.ws.start_home,
            dense: self.ws.dense,
            hide_counts: self.ws.hide_counts,
            do_not_disturb: self.ws.dnd,
        }
    }
    fn import_settings(&mut self, ui: &mut Ui) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        match platform::read_json::<Personalization>(&path, 256 * 1024) {
            Ok(data) if data.valid() => {
                if let Some(conflict) = self.key_conflict(&data.shortcuts) {
                    self.platform.notify(&conflict, true);
                    return;
                }
                self.ws.appearance = data.appearance;
                self.ws.navigation = data.navigation;
                self.ws.dashboard = data.dashboard;
                self.prefs = data.reader;
                self.ws.keys = data.shortcuts;
                self.ws.scale = Some(data.scale);
                self.ws.reduced_motion = data.reduced_motion;
                self.ws.start_home = data.start_home;
                self.ws.dense = data.dense;
                self.ws.hide_counts = data.hide_counts;
                self.ws.dnd = data.do_not_disturb;
                self.platform.theme = Default::default();
                theme::install(ui.ctx());
                ui.ctx().set_zoom_factor(data.scale);
                self.platform.notify("Personalization imported", false);
            }
            _ => self
                .platform
                .notify("Invalid settings. Previous preferences retained.", true),
        }
    }
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        let pad = if ui.available_width() > 740. { 24 } else { 12 };
        egui_frame(tokens().bg, pad).show(ui, |ui| {
            let width = ui.available_width();
            ui.label(
                RichText::new("Settings")
                    .font(semibold(26.))
                    .color(tokens().text),
            );
            let search = ui
                .allocate_ui_with_layout(
                    vec2(width.min(360.), 34.),
                    Layout::top_down(Align::Min),
                    |ui| filter_field(ui, &mut self.platform.filter, "Find settings…"),
                )
                .inner;
            let q = self.platform.filter.to_lowercase();
            let matches = |k: usize| {
                let (title, _, keywords) = CATEGORIES[k];
                title.to_lowercase().contains(&q) || keywords.contains(&q)
            };
            if !q.trim().is_empty() {
                ScrollArea::vertical()
                    .id_salt("setting-results")
                    .show(ui, |ui| {
                        let mut found = self.individual_settings(ui, None, &q);
                        for (k, (title, _, _)) in
                            CATEGORIES.iter().enumerate().filter(|(k, _)| matches(*k))
                        {
                            found = true;
                            if ui.button(*title).clicked() {
                                self.platform.filter.clear();
                                self.category = k;
                            }
                        }
                        if !found {
                            ui.label("No matching control. Try a shorter phrase.");
                        }
                    });
                return;
            }
            if search.changed() && !matches(self.category) {
                if let Some(k) = (0..CATEGORIES.len()).find(|&k| matches(k)) {
                    self.category = k
                }
            }
            if !(0..CATEGORIES.len()).any(matches) {
                ui.label("No settings match this search.");
                return;
            }
            ui.add_space(10.);
            if width > 620. {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(196., ui.available_height()),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(196.);
                            ScrollArea::vertical().id_salt("categories").show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.;
                                for (k, (title, icon, _)) in CATEGORIES.iter().enumerate() {
                                    if !matches(k) {
                                        continue;
                                    }
                                    if nav_row(ui, *icon, title, "", self.category == k, 32.)
                                        .clicked()
                                    {
                                        self.category = k
                                    }
                                }
                            });
                            ui.add_space(8.);
                            version(ui);
                        },
                    );
                    ui.add_space(16.);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().min(740.));
                        self.settings_content(ui)
                    });
                });
            } else {
                ComboBox::from_id_salt("categories")
                    .selected_text(CATEGORIES[self.category].0)
                    .width(width)
                    .show_ui(ui, |ui| {
                        for (k, (title, _, _)) in CATEGORIES.iter().enumerate() {
                            if !matches(k) {
                                continue;
                            }
                            ui.selectable_value(&mut self.category, k, *title);
                        }
                    });
                version(ui);
                self.settings_content(ui);
            }
        });
    }
    fn settings_content(&mut self, ui: &mut Ui) {
        let category = self.category;
        ScrollArea::vertical()
            .id_salt(("preferences", category))
            .show(ui, |ui| self.settings_page(ui, category));
    }
    fn settings_page(&mut self, ui: &mut Ui, category: usize) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.y = 7.;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(CATEGORIES[category].0)
                    .font(semibold(18.))
                    .color(tokens().text),
            );
            if category <= SEARCH {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Refresh, "Reset category to defaults").clicked() {
                        self.reset_category(category);
                    }
                });
            }
        });
        ui.add_space(6.);
        ui.small(match category {
            APPEARANCE | NAVIGATION => "Layout · Live preview",
            _ => "Current space profile · Changes apply immediately",
        });
        if category != GRAPH {
            self.individual_settings(ui, Some(category), "");
        }
        match category {
            APPEARANCE => {
                self.themes(ui);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset active theme").clicked() {
                        self.ws.appearance.reset_theme();
                    }
                    if ui.button("Manage layouts and templates").clicked() {
                        self.execute(Action::Layouts, &ctx)
                    }
                });
                ui.small("Windows display scaling is applied automatically.");
            }
            READER => {
                self.font_settings(ui);
                let p = &mut self.prefs;
                p.typography(ui);
                ui.add_space(10.);
                caption(ui, "PREVIEW");
                egui_frame(tokens().panel, 16).corner_radius(tokens().radius).show(ui, |ui| {
                    ui.label(RichText::new("Connected knowledge")
                        .font(semibold(p.size * 1.4 * p.heading_scale))
                        .color(tokens().text));
                    ui.add_space(p.gap);
                    let sample = "Every link connects two ideas. Follow a reference to read its source, \
                                  or explore the local map to see how the surrounding notes fit together.";
                    ui.label(RichText::new(sample).font(p.face.font(ui, p.size))
                        .extra_letter_spacing(p.tracking)
                        .line_height(Some(p.size * p.line))
                        .color(tokens().text));
                });
            }
            NAVIGATION => {
                ui.horizontal_wrapped(|ui| {
                    for m in self
                        .platform
                        .host
                        .packages(&self.ws.extensions)
                        .filter(|m| m.icons.is_some())
                    {
                        ui.selectable_value(
                            &mut self.ws.layout.navigation.icons,
                            Some(m.id.clone()),
                            format!("Icons · {}", m.name),
                        );
                    }
                    if self.ws.navigation.icons.is_some() {
                        ui.selectable_value(&mut self.ws.navigation.icons, None, "Default icons");
                    }
                });
                self.ws.navigation.edit(ui);
            }
            GRAPH => self.graph_controls(ui),
            SEARCH => {
                row(ui, "Recent searches", |ui| {
                    if ui.button("Clear history").clicked() {
                        self.ws.recent_options.clear();
                        self.ws.searches.clear()
                    }
                });
                ui.label("Search runs locally and respects the active network filters.");
            }
            SHORTCUTS => self.bindings(ui),
            _ => self.vault_settings(ui),
        }
    }
    fn reset_category(&mut self, category: usize) {
        match category {
            APPEARANCE => {
                self.ws.scale = None;
                self.ws.reduced_motion = false;
                self.ws.start_home = false;
                self.ws.dnd = false;
                self.ws.appearance.spacing = 0;
                self.ws.appearance.font_size = 0;
                self.ws.appearance.speed = 0;
            }
            READER => {
                self.prefs = Default::default();
                self.ws.appearance.clear_faces();
            }
            NAVIGATION => {
                self.ws.navigation = Default::default();
                self.ws.hide_counts = false;
                self.ws.dense = false;
                self.ws.nav_width = 252.;
                self.ws.inspector_width = 316.;
            }
            GRAPH => self.reset_graph(),
            SEARCH => {
                self.ws.delay = None;
                self.ws.search_order = Default::default();
                self.platform.bookmarks_only = false;
                self.platform.refine = Default::default();
                self.search();
            }
            _ => {}
        }
    }
    fn vault_settings(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.heading(format!("Profile · {}", self.platform.profile.name()));
        ui.label("Each profile has separate layouts, history, extensions and settings for this space. Enter a name to create or reopen one.");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.platform.profile_name)
                    .char_limit(40)
                    .hint_text("Profile name"),
            );
            match self.platform.profile_name.parse::<cache::Profile>() {
                Ok(p) if p != self.platform.profile => {
                    if ui.button("Switch profile").clicked() {
                        self.platform.pending_profile = Some(p);
                        self.pending_root = Some(self.root.clone());
                    }
                }
                Err(msg) if !self.platform.profile_name.is_empty() => {
                    ui.colored_label(tokens().warning, msg);
                }
                _ => {}
            }
            if self.platform.profile != cache::Profile::default()
                && ui.button("Return to default").clicked()
            {
                self.platform.pending_profile = Some(Default::default());
                self.pending_root = Some(self.root.clone());
            }
        });
        ui.separator();
        ui.label(RichText::new(self.root.display().to_string()).color(tokens().text));
        ui.label(format!(
            "{} notes   ·   {} links   ·   {} unresolved",
            self.g.notes, self.g.links, self.g.missing
        ));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open local folder…").clicked() {
                self.pick_vault(&ctx)
            }
            if ui
                .button("Rebuild index")
                .on_hover_text(
                    "Viro refreshes the index after a half-second pause in file changes.",
                )
                .clicked()
            {
                self.execute(Action::Rebuild, &ctx)
            }
        });
        self.vault_catalog(ui);
        ui.add_space(10.);
        caption(ui, "STORAGE");
        match cache::workspace(&self.root, &self.platform.profile) {
            Some(p) => {
                let path = p.display().to_string();
                ui.horizontal_wrapped(|ui| {
                    ui.small(&path)
                        .on_hover_text("Layout, settings and history");
                    if ui.small_button("Copy path").clicked() {
                        ctx.copy_text(path.clone())
                    }
                });
            }
            None => {
                ui.colored_label(tokens().error, "No safe local storage directory.");
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Export personalization")
                .on_hover_text("Appearance, sidebar, Home, reading and shortcuts")
                .clicked()
            {
                let data = self.personalization();
                self.platform.export(&self.root, "settings", &data)
            }
            if ui.button("Import personalization…").clicked() {
                self.import_settings(ui)
            }
            ui.menu_button("Reset preferences…", |ui| {
                ui.label("Restore appearance, reader, navigation, keyboard, search, network and notification defaults. Keep saved layouts, Home, themes, annotations and extension data.");
                if ui.button("Reset preferences").clicked() {
                    self.reset_preferences(&ctx);
                    ui.close();
                }
            });
        });
        ui.add_space(10.);
        caption(ui, "UPDATES");
        self.update.settings_ui(ui);
    }
}
fn version(ui: &mut Ui) {
    ui.add(Label::new(
        RichText::new(concat!("Viro ", env!("CARGO_PKG_VERSION")))
            .size(11.)
            .color(tokens().muted),
    ));
}
