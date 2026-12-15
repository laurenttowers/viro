use super::*;
use std::process::Command;
use viro::obsidian_uri as uri;
/// Sidebar destinations: section, icon, label and the slot of the matching icon in a
/// 12-icon extension pack. The slot is also the link's ID in workspaces saved before
/// Knowledge health, Learning paths and Recently opened were removed from the sidebar.
const LINKS: [(usize, Icon, &str, usize); 9] = [
    (11, Icon::Layers, "Home", 0),
    (1, Icon::Search, "Search", 1),
    (0, Icon::Library, "Library", 2),
    (2, Icon::Bookmark, "Bookmarks", 3),
    (3, Icon::Tag, "Tags", 5),
    (4, Icon::Graph, "Network", 6),
    (5, Icon::Database, "Collections", 7),
    (6, Icon::Canvas, "Board", 8),
    (12, Icon::Code, "Extensions", 11),
];
/// Every sidebar section a workspace can restore.
pub(super) const SECTIONS: [usize; 9] = [0, 1, 2, 3, 4, 5, 6, 11, 12];
const COUNT: usize = LINKS.len();
/// The navigation column's place in a frame, as `App::side_layout` sizes it.
struct SideLayout {
    width: f32,
    split: bool,
    compact: bool,
    expanded: bool,
    /// How far the column has opened, 0 to 1.
    t: f32,
    nav_w: f32,
}
/// Width left for a docked inspector beside the navigation and the page.
fn inspector_room(width: f32, nav_w: f32, split: bool) -> f32 {
    width - nav_w - if split { 804. } else { 490. }
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Navigation {
    #[serde(deserialize_with = "order")]
    order: [usize; COUNT],
    #[serde(deserialize_with = "hidden")]
    hidden: [bool; COUNT],
    #[serde(default, skip_serializing)]
    #[allow(
        dead_code,
        reason = "Read legacy workspaces without persisting the removed status bar"
    )]
    pub hide_status: bool,
    #[serde(deserialize_with = "workspace::known")]
    pub toolbar: Vec<Action>,
    pub icons: Option<String>,
    placement: Placement,
}
/// Decodes the sidebar order. Lists saved before links were removed hold one former
/// link ID per entry; the remaining links keep their relative order.
fn order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[usize; COUNT], D::Error> {
    let saved = <Vec<usize> as serde::Deserialize>::deserialize(d)?;
    let ids: Vec<usize> = if saved.len() == COUNT {
        saved
    } else {
        saved
            .iter()
            .filter_map(|&old| LINKS.iter().position(|link| link.3 == old))
            .collect()
    };
    let identity = std::array::from_fn(|i| i);
    Ok(<[usize; COUNT]>::try_from(ids)
        .ok()
        .filter(|o| {
            let mut sorted = *o;
            sorted.sort_unstable();
            sorted == identity
        })
        .unwrap_or(identity))
}
/// Decodes hidden sidebar links. Older lists hold one flag per former link ID.
fn hidden<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[bool; COUNT], D::Error> {
    let saved = <Vec<bool> as serde::Deserialize>::deserialize(d)?;
    let flags = if saved.len() == COUNT {
        Some(saved)
    } else {
        LINKS
            .iter()
            .map(|link| saved.get(link.3).copied())
            .collect()
    };
    Ok(flags
        .and_then(|f| f.try_into().ok())
        .unwrap_or([false; COUNT]))
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Placement {
    #[default]
    Right,
    Left,
    Bottom,
    Floating,
    Detached,
}
impl Default for Navigation {
    fn default() -> Self {
        Self {
            order: std::array::from_fn(|i| i),
            hidden: [false; COUNT],
            hide_status: false,
            toolbar: Vec::new(),
            icons: None,
            placement: Placement::Right,
        }
    }
}
impl Navigation {
    pub(super) fn valid(&self) -> bool {
        let mut order = self.order;
        order.sort_unstable();
        order == Self::default().order
            && self.toolbar.len() <= 8
            && self
                .toolbar
                .iter()
                .enumerate()
                .all(|(i, k)| !self.toolbar[..i].contains(k))
    }
    pub(super) fn edit(&mut self, ui: &mut Ui) {
        ui_section_card(
            ui,
            "Inspector",
            None,
            |_| {},
            |ui| {
                ui.label("Position");
                ui_select(
                    ui,
                    "placement",
                    &format!("{:?}", self.placement),
                    ui.available_width().min(280.),
                    &mut self.placement,
                    &[
                        (Placement::Right, "Right"),
                        (Placement::Left, "Left"),
                        (Placement::Bottom, "Bottom"),
                        (Placement::Floating, "Floating"),
                        (Placement::Detached, "Detached"),
                    ],
                );
            },
        );
        ui.add_space(SPACE_SM);
        ui_section_card(
            ui,
            "Toolbar",
            Some("Add toolbar actions in Shortcuts."),
            |_| {},
            |ui| {
                for (i, k) in self.toolbar.clone().into_iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            commands::ITEMS
                                .iter()
                                .find(|v| v.2 == k)
                                .map_or("", |v| v.0),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, Icon::Close, "Remove").clicked() {
                                self.toolbar.retain(|&x| x != k);
                            } else if let Some(j) = move_target(ui, i, self.toolbar.len()) {
                                self.toolbar.swap(i, j)
                            }
                        });
                    });
                }
            },
        );
        ui.add_space(SPACE_SM);
        ui_section_card(
            ui,
            "Sidebar",
            None,
            |_| {},
            |ui| {
                for (pos, id) in self.order.into_iter().enumerate() {
                    ui.push_id(id, |ui| {
                        ui.horizontal(|ui| {
                            let mut on = !self.hidden[id];
                            if ui_toggle(ui, &mut on, LINKS[id].2).changed() {
                                self.hidden[id] = !on;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(j) = move_target(ui, pos, COUNT) {
                                    self.order.swap(pos, j)
                                }
                            });
                        })
                    });
                }
            },
        );
    }
}
fn saved_view_active(ws: &Workspace, name: &str) -> bool {
    matches!(ws.view(), View::Library | View::Database)
        && ws.views[name].is_active_saved(&ws.db, ws.view() == View::Database)
}

impl App {
    pub(super) fn open_external(&mut self, i: usize, reveal: bool) {
        let n = &self.g.nodes[i];
        if n.kind == Kind::Ghost {
            return;
        }
        let r = if reveal {
            Command::new("explorer.exe")
                .arg("/select,")
                .arg(self.root.join(n.path.replace('/', "\\")))
                .spawn()
        } else if n.kind == Kind::Note {
            Command::new("rundll32.exe")
                .args(["url.dll,FileProtocolHandler", &uri(&self.root, &n.path)])
                .spawn()
        } else {
            return;
        };
        if let Err(e) = r {
            self.platform
                .notify(&format!("Could not open the file · {e}"), true)
        }
    }
    fn reload_prompt(&mut self, ui: &mut Ui) {
        ui.label("This discards layout and session changes made in this read-only window.");
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), CONTROL_MD),
            Layout::right_to_left(Align::Center).with_main_wrap(true),
            |ui| {
                if ui_button(ui, "Discard & reload", ButtonVariant::Danger).clicked() {
                    self.platform.confirm_reload = false;
                    self.pending_root = Some(self.root.clone());
                }
                if ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked() {
                    self.platform.confirm_reload = false;
                }
            },
        );
    }
    /// The navigation column's layout this frame. `panels` and the checks
    /// that must know where the inspector goes before it is drawn share it;
    /// `probe` names the throwaway Ui that reads the shared width animation.
    fn side_layout(&self, ctx: &Context, probe: &'static str) -> SideLayout {
        let width = ctx.content_rect().width();
        let split = self.ws.dock.has_columns();
        let compact = width < if split { 1060. } else { 820. };
        let expanded = self.sidebar && (!compact || self.ws.section != 1 && self.nav_popup);
        let seconds = if self.ws.reduced_motion || compact || !tokens().motion_transitions {
            0.
        } else {
            PANEL_TIME
        };
        // The side panel needs its animated width before it creates its own Ui.
        let animation = Ui::new(
            ctx.clone(),
            Id::new(probe),
            UiBuilder::new().max_rect(Rect::ZERO),
        );
        let t = ink_value(
            &animation,
            Id::new("sidebar-open"),
            f32::from(expanded),
            seconds,
        );
        let nav_w = lerp(RAIL..=self.ws.nav_width.min((width - 360.).max(226.)), t);
        SideLayout {
            width,
            split,
            compact,
            expanded,
            t,
            nav_w,
        }
    }
    /// Whether `panels` draws the inspector this frame, decided by its own
    /// layout rules before it runs: zen, search, selection, placement and
    /// whether the current width still docks it.
    pub(super) fn inspector_visible(&self, ctx: &Context) -> bool {
        let indexing = self.worker.is_none()
            && (!self.error.is_empty()
                || self.platform.rebuilding
                || !self.storage_error.is_empty());
        let searching = self.ws.section == 1 && (self.worker.is_some() || !self.g.nodes.is_empty());
        if indexing
            || self.zen
            || searching
            || self.selected.is_none()
            || !self.ws.right
            || self.details_at > ctx.input(|i| i.time)
        {
            return false;
        }
        match self.ws.navigation.placement {
            Placement::Bottom | Placement::Detached | Placement::Floating => true,
            _ => {
                self.inspector_popup || {
                    let l = self.side_layout(ctx, "sidebar-motion-probe");
                    inspector_room(l.width, l.nav_w, l.split) >= 268.
                }
            }
        }
    }
    pub(super) fn panels(&mut self, ctx: &Context) -> bool {
        if self.worker.is_none()
            && (!self.error.is_empty()
                || self.platform.rebuilding
                || !self.storage_error.is_empty())
        {
            return false;
        }
        if self.platform.confirm_reload {
            let confirm = ui_modal(
                ctx,
                Id::new("reload-workspace"),
                "Reload saved layout?",
                380.,
                |ui| self.reload_prompt(ui),
            );
            if confirm.should_close() {
                self.platform.confirm_reload = false;
            }
        }
        if !self.storage_error.is_empty()
            || !self.save_error.is_empty()
            || self.restore_error
            || self.platform.rebuilding
            || (!self.error.is_empty() && self.worker.is_some())
        {
            TopBottomPanel::bottom("message")
                // The window ground shows through, shaped to the window's corners.
                .frame(eframe::egui::Frame::NONE.inner_margin(6))
                .show_separator_line(false)
                .show(ctx, |ui| {
                    ui_card(ui, SPACE_MD, |ui| {
                        ui.set_width(ui.available_width());
                        if !self.storage_error.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                glyph(ui, Icon::Warning, tokens().warning);
                                ui.label(format!("Read-only session · {}", self.storage_error));
                                if ui_button(ui, "Reload saved layout…", ButtonVariant::Secondary)
                                    .clicked()
                                {
                                    self.platform.confirm_reload = true;
                                }
                            });
                        }
                        if !self.save_error.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("Save failed · {}", self.save_error));
                                if ui_button(ui, "Retry save", ButtonVariant::Secondary).clicked() {
                                    self.save_error = self.checkpoint().err().unwrap_or_default();
                                }
                            });
                        }
                        if self.restore_error {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                "Could not read saved settings. Session changes won’t be saved.",
                            );
                                if ui_button_enabled(
                                    ui,
                                    self.writer.is_some(),
                                    "Back up and reset",
                                    ButtonVariant::Secondary,
                                )
                                .clicked()
                                {
                                    self.repair_workspace();
                                }
                                if !self.platform.backup_error.is_empty() {
                                    ui.colored_label(tokens().warning, &self.platform.backup_error);
                                }
                            });
                        }
                        if self.platform.rebuilding {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Rebuilding index…");
                            });
                        } else if !self.error.is_empty() && self.worker.is_some() {
                            ui.horizontal_wrapped(|ui| {
                                glyph(ui, Icon::Warning, tokens().warning);
                                ui.label(&self.error);
                                if ui_button(ui, "Retry indexing", ButtonVariant::Secondary)
                                    .clicked()
                                {
                                    self.execute(Action::Rebuild, ctx);
                                }
                                if icon_button(ui, Icon::Close, "Dismiss").clicked() {
                                    self.error.clear();
                                }
                            });
                        }
                    });
                });
        }

        if self.zen {
            return false;
        }
        let SideLayout {
            width,
            split,
            compact,
            expanded,
            t,
            nav_w,
        } = self.side_layout(ctx, "sidebar-motion");
        let margin = Margin {
            left: GAP,
            right: 0,
            top: GAP,
            bottom: GAP,
        };
        SidePanel::left("navigation")
            .exact_width(nav_w + 8.)
            .show_separator_line(false)
            .resizable(false)
            .frame(eframe::egui::Frame::NONE)
            .show(ctx, |ui| {
                floating(ui, margin, tokens().sidebar, 8, |ui| {
                    self.navigation(ui, expanded && nav_w > 215., compact)
                });
                if expanded && t >= 1. {
                    resize(ui, true, &mut self.ws.nav_width, 226., 440.)
                }
            });
        if self.ws.section == 1 && (self.worker.is_some() || !self.g.nodes.is_empty()) {
            chrome::main_pane(ctx, |ui| {
                ui.set_min_size(ui.available_size());
                chrome::clear_caption(ui);
                let pad = if ui.available_width() < 680. { 14 } else { 24 };
                eframe::egui::Frame::NONE
                    .inner_margin(Margin {
                        left: pad,
                        right: pad,
                        top: 8,
                        bottom: 20,
                    })
                    .show(ui, |ui| {
                        workspace_column(ui, 900., Id::new("search-view"), |ui| {
                            self.search_workspace(ui);
                        });
                    });
            });
            return true;
        }
        let max = inspector_room(width, nav_w, split);
        self.inspector_docks = max >= 268.;
        if let Some(i) = self.selected.filter(|_| self.ws.right) {
            let delay = self.details_at - ctx.input(|i| i.time);
            if delay > 0. {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay));
                return false;
            }
            let placement = self.ws.navigation.placement;
            if placement == Placement::Bottom {
                self.inspector_docks = true;
                TopBottomPanel::bottom("bottom-inspector")
                    .resizable(true)
                    .frame(eframe::egui::Frame::NONE.outer_margin(Margin {
                        top: 0,
                        ..chrome::pane_margin(ctx, ctx.available_rect())
                    }))
                    .show_separator_line(false)
                    .default_height(220.)
                    .max_height(ctx.content_rect().height() * 0.5)
                    .show(ctx, |ui| {
                        floating(ui, Margin::ZERO, tokens().sidebar, 12, |ui| {
                            self.inspector(ui, i)
                        })
                    });
                return false;
            }
            if placement == Placement::Detached {
                self.inspector_docks = true;
                ctx.show_viewport_immediate(
                    ViewportId::from_hash_of("detached-inspector"),
                    ViewportBuilder::default()
                        .with_title("Viro · Inspector")
                        .with_inner_size([380., 620.])
                        .with_min_inner_size([260., 220.]),
                    |ctx, class| {
                        if class == ViewportClass::Embedded {
                            Window::new("Inspector")
                                .frame(
                                    popup_frame()
                                        .inner_margin(12)
                                        .corner_radius(radius_lg() as u8),
                                )
                                .show(ctx, |ui| self.inspector(ui, i));
                        } else {
                            if ctx.input(|i| i.viewport().close_requested()) {
                                self.ws.right = false;
                            }
                            CentralPanel::default()
                                .frame(egui_frame(tokens().window, GAP))
                                .show(ctx, |ui| {
                                    floating(ui, Margin::ZERO, tokens().sidebar, 12, |ui| {
                                        self.inspector(ui, i)
                                    })
                                });
                        }
                    },
                );
                return false;
            }
            if placement == Placement::Floating {
                self.inspector_docks = true;
                Window::new("Inspector")
                    .frame(
                        popup_frame()
                            .inner_margin(12)
                            .corner_radius(radius_lg() as u8),
                    )
                    .default_width(self.ws.inspector_width)
                    .default_height(400.)
                    .constrain_to(ctx.content_rect())
                    .show(ctx, |ui| self.inspector(ui, i));
                return false;
            }
            if self.inspector_docks {
                let w = self.ws.inspector_width.min(max);
                (if placement == Placement::Left {
                    SidePanel::left("inspector-left")
                } else {
                    SidePanel::right("inspector")
                })
                .exact_width(w + 8.)
                .show_separator_line(false)
                .resizable(false)
                .frame(eframe::egui::Frame::NONE)
                .show(ctx, |ui| {
                    floating(
                        ui,
                        Margin {
                            right: GAP,
                            left: 0,
                            ..margin
                        },
                        tokens().sidebar,
                        12,
                        |ui| self.inspector(ui, i),
                    );
                    resize(
                        ui,
                        placement == Placement::Left,
                        &mut self.ws.inspector_width,
                        268.,
                        520.,
                    )
                });
            } else if self.inspector_popup {
                Window::new("Inspector")
                    .title_bar(false)
                    .resizable(false)
                    .anchor(Align2::RIGHT_TOP, [-12., 12.])
                    .frame(eframe::egui::Frame::NONE)
                    .show(ctx, |ui| {
                        squircle_floating_panel(
                            ui,
                            tokens().elevated,
                            Stroke::new(1_f32, tokens().strong),
                            radius_lg(),
                            Margin::same(12),
                            |ui| {
                                ui.set_width(self.ws.inspector_width.min((width - 54.).max(1.)));
                                ui.set_height((ctx.content_rect().height() - 64.).max(120.));
                                self.inspector(ui, i)
                            },
                        );
                    });
            }
        }
        false
    }
    fn search_workspace(&mut self, ui: &mut Ui) {
        let mut close = false;
        ui_page_header(
            ui,
            Icon::Search,
            "Search",
            Some("Search notes by title, path, metadata, tags, or body"),
            |ui| {
                if ui.available_width() > 450. {
                    ui_keycap(ui, "Esc");
                }
                close = ui_icon_text_button(ui, Icon::Close, "Close", ButtonVariant::Ghost)
                    .on_hover_text("Close search   Esc")
                    .clicked();
            },
        );
        if close {
            self.close_search();
            return;
        }
        self.search_bar(ui);
        ui.add_space(SPACE_SM);
        self.search_panel(ui);
    }
    fn navigation(&mut self, ui: &mut Ui, wide: bool, compact: bool) {
        let ctx = ui.ctx().clone();
        let height = ui.available_height();
        let dense = self.ws.dense || self.ws.appearance.compact() || height < 645.;
        let h = if !wide {
            // One row per link plus Settings.
            ((height - 104.) / (COUNT + 1) as f32).clamp(20., NAV_HEIGHT)
        } else if dense {
            27.
        } else {
            NAV_HEIGHT
        };
        let header = |this: &mut Self, ui: &mut Ui| {
            // The brand row doubles as a title bar; its menu and buttons sit on top.
            let row = ui.available_rect_before_wrap();
            chrome::drag_zone(ui, row.with_max_y(row.top() + 30.), "sidebar");
            if wide {
                ui.horizontal(|ui| {
                    ui.add_space(3.);
                    brand(ui, 29.);
                    ui.label(
                        RichText::new("Viro")
                            .font(semibold(19.))
                            .color(tokens().text),
                    );
                    icon_menu(ui, Icon::ChevronDown, "Space and layout", |ui| {
                        ui.set_max_width(280.);
                        let path = this.root.display().to_string();
                        eframe::egui::Frame::NONE
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(&path)
                                            .font(medium(12.))
                                            .color(tokens().secondary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&path);
                            });
                        ui_menu_separator(ui);
                        for (action, label, icon) in [
                            (Action::NewNote, "New note", Icon::Plus),
                            (Action::Open, "Open note", Icon::File),
                            (Action::Palette, "Commands", Icon::Code),
                            (Action::Layouts, "Save or restore layout", Icon::Layers),
                            (Action::Rebuild, "Rebuild index", Icon::Refresh),
                        ] {
                            if ui_menu_item(
                                ui,
                                Some(icon),
                                label,
                                this.ws.keys.binding(action),
                                false,
                                true,
                            )
                            .clicked()
                            {
                                this.execute(action, &ctx);
                                ui.close()
                            }
                        }
                        ui_menu_separator(ui);
                        if ui_menu_item(
                            ui,
                            Some(Icon::FolderOpen),
                            "Open local folder…",
                            "",
                            false,
                            true,
                        )
                        .clicked()
                        {
                            ui.close();
                            this.pick_vault(ui.ctx())
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Collapse, "Collapse sidebar").clicked() {
                            this.sidebar = false;
                            this.nav_popup = false;
                        }
                    });
                });
            } else {
                ui.vertical_centered(|ui| {
                    brand(ui, 24.);
                    if icon_button(ui, Icon::Expand, "Expand sidebar").clicked() {
                        this.sidebar = true;
                        this.nav_popup = true;
                    }
                });
            }
        };
        let links = |this: &mut Self, ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            for id in this.ws.navigation.order {
                if this.ws.navigation.hidden[id] {
                    continue;
                }
                let (k, icon, label, slot) = LINKS[id];
                if k == 4 && this.ws.navigation.order == Navigation::default().order {
                    ui.add_space(if dense { 4. } else { 10. });
                    if wide {
                        ui.horizontal(|ui| {
                            ui.add_space(6.);
                            caption(ui, "SPACE")
                        });
                        ui.add_space(2.)
                    }
                }
                let hint = match k {
                    1 => this.ws.keys.binding(Action::Search),
                    4 => this.ws.keys.binding(Action::Global),
                    11 => this.ws.keys.binding(Action::Home),
                    12 => this.ws.keys.binding(Action::Extensions),
                    _ => "",
                };
                let active = this.ws.section == k && (this.ws.view() != View::Settings || k != 0);
                let icon = this
                    .platform
                    .host
                    .packages(&this.ws.extensions)
                    .find(|m| Some(&m.id) == this.ws.navigation.icons.as_ref())
                    .and_then(|m| m.icons)
                    .map_or(icon, |icons| icons[slot]);
                if nav_row(ui, icon, label, hint, active, h).clicked() {
                    this.ws.section = k;
                    this.nav_popup = false;
                    match k {
                        0 => {
                            if !wide {
                                if this.ws.view() != View::Note {
                                    this.show_view(View::Library);
                                }
                                this.sidebar = true;
                                this.nav_popup = true
                            } else if this.ws.view() != View::Note || active {
                                this.show_view(View::Library)
                            } else {
                                this.sidebar = true;
                                this.nav_popup = compact
                            }
                        }
                        1 => this.execute(Action::Search, &ctx),
                        4 => this.show_view(View::Graph),
                        5 => this.show_view(View::Database),
                        6 => this.show_view(View::Canvas),
                        11 => this.show_view(View::Home),
                        12 => this.show_view(View::Extensions),
                        _ => {
                            this.sidebar = true;
                            this.nav_popup = compact
                        }
                    }
                    if k == 4 && !wide {
                        this.sidebar = true;
                        this.nav_popup = compact
                    }
                }
            }
        };
        let footer = h + 6.;
        let body = (height - footer).max(36.);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), body),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_height(body);
                let rows = COUNT as f32;
                let short = body
                    < if wide {
                        h * (rows + 1.) + 208.
                    } else {
                        h * rows + 88.
                    };
                let show = |this: &mut Self, ui: &mut Ui| {
                    header(this, ui);
                    ui.add_space(if dense { 4. } else { 10. });
                    if wide
                        && nav_row(
                            ui,
                            Icon::Plus,
                            "New note",
                            this.ws.keys.binding(Action::NewNote),
                            false,
                            h,
                        )
                        .clicked()
                    {
                        this.new_note("");
                    }
                    ui.scope(|ui| links(this, ui));
                    if !wide {
                        return;
                    }
                    ui.add_space(if dense { 4. } else { 10. });

                    let edge = ui.available_rect_before_wrap();
                    ui.painter().hline(
                        edge.x_range().shrink(6.),
                        edge.top() - 3.,
                        Stroke::new(1_f32, tokens().border),
                    );
                    ui.add_space(4.);
                    this.contributions_ui(ui, extensions::Slot::Sidebar);
                    ui.push_id(this.ws.section, |ui| {
                        if short {
                            ui.set_height(270.)
                        }
                        ui.spacing_mut().slider_width = 104.;
                        match this.ws.section {
                            1 => this.search_history(ui),
                            2 => this.bookmarks(ui),
                            3 => this.tags(ui),
                            4 => {
                                context_heading(ui, "NETWORK CONTROLS", |_| {});
                                ScrollArea::vertical().show(ui, |ui| this.graph_controls(ui));
                            }
                            5 if !this.ws.views.is_empty() => {
                                context_heading(ui, "SAVED VIEWS", |_| {});
                                ScrollArea::vertical().show(ui, |ui| {
                                    for name in this.ws.views.keys().cloned().collect::<Vec<_>>() {
                                        if context_row(
                                            ui,
                                            Icon::Database,
                                            &name,
                                            "",
                                            None,
                                            saved_view_active(&this.ws, &name),
                                        )
                                        .on_hover_text(&name)
                                        .clicked()
                                        {
                                            let saved = this.ws.views[&name].clone();
                                            this.restore_saved_view(saved, true);
                                        }
                                    }
                                });
                            }
                            _ => this.explorer(ui),
                        }
                    });
                };
                if short {
                    ScrollArea::vertical()
                        .id_salt("navigation scroll")
                        .max_height(body)
                        .show(ui, |ui| show(self, ui));
                } else {
                    show(self, ui)
                }
            },
        );
        if nav_row(
            ui,
            Icon::Settings,
            "Settings",
            self.ws.keys.binding(Action::Settings),
            self.ws.view() == View::Settings && self.ws.section != 1,
            h,
        )
        .clicked()
        {
            self.nav_popup = false;
            self.show_view(View::Settings)
        }
    }
    fn inspector(&mut self, ui: &mut Ui, i: usize) {
        chrome::clear_caption(ui);
        let g = self.g.clone();
        let n = &g.nodes[i];
        self.contributions_ui(ui, extensions::Slot::Metadata);
        let labels = [
            "Preview",
            "Outline",
            "Backlinks",
            "Outgoing links",
            "Properties",
            "Related notes",
            "Unlinked mentions",
            "Map",
            "Conflict",
        ];
        let eligible = |index| match index {
            0 => self.ws.view() != View::Note && n.kind == Kind::Note,
            8 => n.info.conflict.is_some(),
            2 => true,
            _ => n.kind == Kind::Note,
        };
        let choices: Vec<_> = (0..labels.len()).filter(|&k| eligible(k)).collect();
        if !choices.contains(&self.ws.inspector) {
            self.ws.inspector = choices[0]
        }
        let floating = self.ws.navigation.placement == Placement::Floating;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Hide inspector").clicked() {
                    self.ws.right = false;
                    self.inspector_popup = false
                }
                icon_menu(ui, Icon::More, "Note actions", |ui| {
                    self.note_actions(ui, i)
                });
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if floating {
                        ui.add(
                            Label::new(
                                RichText::new(&n.title)
                                    .font(semibold(14.))
                                    .color(tokens().text),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&n.path);
                    } else {
                        ui.label(
                            RichText::new("Inspector")
                                .font(semibold(14.))
                                .color(tokens().text),
                        );
                    }
                });
            });
        });
        if self.ws.view() != View::Note {
            if !floating {
                ui.add(
                    Label::new(
                        RichText::new(&n.title)
                            .font(semibold(16.))
                            .color(tokens().text),
                    )
                    .truncate(),
                )
                .on_hover_text(&n.path);
            }
            if n.kind == Kind::Note
                && ui_button(ui, "Open note", ButtonVariant::Secondary).clicked()
            {
                self.open_note(i, None, 0)
            }
        }
        ui.add_space(4.);
        let options: Vec<_> = choices.into_iter().map(|k| (k, labels[k])).collect();
        ui_select(
            ui,
            "inspector-section",
            labels[self.ws.inspector],
            ui.available_width(),
            &mut self.ws.inspector,
            &options,
        );
        ui.add_space(6.);
        let section = self.ws.inspector;
        if section == 5 {
            self.related(ui, i);
            return;
        }
        if section == 6 {
            self.mentions(ui, i);
            return;
        }
        ScrollArea::vertical()
            .id_salt((&n.path, section))
            .show(ui, |ui| {
                if self.frame.pinned.get(i) == Some(&true)
                    && ui_button(ui, "Unpin", ButtonVariant::Secondary).clicked()
                {
                    self.pin(i, None)
                }
                match section {
                    0 => {
                        ui_segmented(
                            ui,
                            "reader-source",
                            &mut self.reader.source,
                            &[(false, "Formatted"), (true, "Source")],
                        );
                        self.read_note(ui, i);
                    }
                    1 => self.note_outline(ui, i),
                    2 | 3 => self.note_links(ui, i, section == 2),
                    4 => {
                        ui_card(ui, SPACE_MD, |ui| {
                            ui.set_width(ui.available_width());
                            self.note_properties(ui, i);
                        });
                    }
                    7 => {
                        if ui_button(ui, "Open map beside", ButtonVariant::Secondary).clicked() {
                            self.visit(
                                Place {
                                    view: View::Graph,
                                    path: n.path.clone(),
                                    local: true,
                                    ..Default::default()
                                },
                                2,
                            );
                            self.fit = true;
                        }
                        self.mini_graph(ui, i);
                    }
                    8 => self.conflict(ui, i),
                    _ => {}
                }
            });
    }
    pub(super) fn note_actions(&mut self, ui: &mut Ui, i: usize) {
        self.contributions_for(ui, extensions::Slot::Context, Some(i));
        let kind = self.g.nodes[i].kind;
        if kind == Kind::Note {
            if ui_menu_item(ui, Some(Icon::Link), "Find connection", "", false, true).clicked() {
                self.show_graph(false);
                self.begin_route(i);
                ui.close()
            }
            if ui_menu_item(
                ui,
                Some(Icon::External),
                "Open in Obsidian",
                "",
                false,
                true,
            )
            .clicked()
            {
                self.open_external(i, false);
                ui.close()
            }
        }
        if kind != Kind::Ghost
            && ui_menu_item(
                ui,
                Some(Icon::Folder),
                "Reveal in Explorer",
                "",
                false,
                true,
            )
            .clicked()
        {
            self.open_external(i, true);
            ui.close()
        }
        if ui_menu_item(ui, Some(Icon::Bookmark), "Bookmark", "", false, true).clicked() {
            self.bookmark();
            ui.close()
        }
    }
}
pub(super) fn limit_chars(value: &mut String, max: usize) {
    if let Some((end, _)) = value.char_indices().nth(max) {
        value.truncate(end);
    }
}

pub(super) fn workspace_column(ui: &mut Ui, width: f32, id: Id, body: impl FnOnce(&mut Ui)) {
    let mut rect = ui.available_rect_before_wrap();
    rect = rect.shrink2(vec2(((rect.width() - width) * 0.5).max(0.), 0.));
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_width(rect.width());
        ui.multiply_opacity(0.88 + 0.12 * page_entrance(ui, id));
        body(ui);
    });
}

fn move_target(ui: &mut Ui, i: usize, len: usize) -> Option<usize> {
    let down = ui
        .add_enabled_ui(i + 1 < len, |ui| {
            icon_button(ui, Icon::ChevronDown, "Move down")
        })
        .inner
        .clicked();
    let up = ui
        .add_enabled_ui(i > 0, |ui| icon_button(ui, Icon::ChevronUp, "Move up"))
        .inner
        .clicked();
    if down {
        Some(i + 1)
    } else if up {
        i.checked_sub(1)
    } else {
        None
    }
}

/// A side pane: `margin` apart from its neighbours, flush with the window edges it meets.
fn floating(ui: &mut Ui, margin: Margin, color: Color32, pad: i8, content: impl FnOnce(&mut Ui)) {
    let area = ui.max_rect();
    let edge = chrome::pane_margin(ui.ctx(), area);
    let margin = Margin {
        left: margin.left.min(edge.left),
        right: margin.right.min(edge.right),
        top: margin.top.min(edge.top),
        bottom: margin.bottom.min(edge.bottom),
    };
    let rect = area - margin;
    let p = ui.painter();
    p.add(chrome::pane_fill(ui.ctx(), rect, radius_lg(), color));
    p.add(chrome::pane_stroke(
        ui.ctx(),
        rect,
        radius_lg(),
        Stroke::new(1_f32, tokens().border),
    ));
    // The top-edge highlight belongs to panes that float clear of the window's top edge.
    if rect.top() > ui.ctx().content_rect().top() + 0.5 {
        sheen(p, rect, radius_lg());
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(pad as f32)));
    child.set_clip_rect(rect.shrink(2.));
    content(&mut child);
}
fn resize(ui: &mut Ui, left: bool, width: &mut f32, min: f32, max: f32) {
    let rect = ui.max_rect();
    let center = if left { rect.right() } else { rect.left() };
    let handle = Rect::from_x_y_ranges(center - 4. ..=center + 4., rect.y_range());
    let r = ui
        .interact(handle, ui.id().with("resize"), Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if r.hovered() || r.dragged() {
        ui.painter().vline(
            center,
            rect.shrink(18.).y_range(),
            Stroke::new(1_f32, tokens().accent),
        );
    }
    if r.dragged() {
        *width = (*width + r.drag_delta().x * if left { 1. } else { -1. }).clamp(min, max)
    }
}
#[test]
fn obsidian_uri_encodes_vault_and_path() {
    assert_eq!(
        uri(std::path::Path::new("Orin"), "A/B & C.md"),
        "obsidian://open?vault=Orin&file=A%2FB%20%26%20C"
    );
}
#[test]
fn saved_view_sidebar_highlight_follows_the_current_surface() {
    let mut ws = Workspace::default();
    let saved = serde_json::from_str(r#"{"saved_in_collections":false}"#).unwrap();
    ws.views.insert("Reading".into(), saved);
    ws.tabs[0].page.view = View::Library;
    assert!(saved_view_active(&ws, "Reading"));
    ws.tabs[0].page.view = View::Database;
    assert!(!saved_view_active(&ws, "Reading"));
    ws.views.insert("Legacy".into(), Default::default());
    assert!(saved_view_active(&ws, "Legacy"));
    ws.tabs[0].page.view = View::Note;
    assert!(!saved_view_active(&ws, "Legacy"));
}

#[test]
fn legacy_sidebar_lists_map_onto_the_remaining_links() {
    // Saved with 12 links: Home, Search, Library, Bookmarks, Recently opened, Tags, Graph,
    // Database, Canvas, Knowledge health, Learning paths, Extensions.
    let nav: Navigation = serde_json::from_str(
        r#"{"order":[11,10,9,8,7,6,5,4,3,2,1,0],
            "hidden":[true,false,false,false,true,false,false,false,false,true,true,false],
            "size":20,"toolbar":["grid","home","learning","fit"]}"#,
    )
    .unwrap();
    assert!(nav.valid());
    let labels: Vec<_> = nav.order.iter().map(|&id| LINKS[id].2).collect();
    assert_eq!(
        labels,
        [
            "Extensions",
            "Board",
            "Collections",
            "Network",
            "Tags",
            "Bookmarks",
            "Library",
            "Search",
            "Home"
        ]
    );
    assert_eq!(
        nav.hidden,
        [true, false, false, false, false, false, false, false, false]
    );
    assert_eq!(nav.toolbar, [Action::Home, Action::Fit]);
    let current: Navigation = serde_json::from_slice(&serde_json::to_vec(&nav).unwrap()).unwrap();
    assert_eq!((current.order, current.hidden), (nav.order, nav.hidden));
    for raw in [r#"{"order":[0,0,1]}"#, r#"{"order":[3,3,3,3,3,3,3,3,3]}"#] {
        let fallback: Navigation = serde_json::from_str(raw).unwrap();
        assert_eq!(fallback.order, Navigation::default().order, "{raw}");
    }
    assert!(SECTIONS.iter().all(|s| LINKS.iter().any(|l| l.0 == *s)));
}

#[test]
fn legacy_status_preference_is_read_but_not_saved() {
    let nav: Navigation = serde_json::from_str(r#"{"hide_status":true}"#).unwrap();
    assert!(nav.hide_status);
    assert!(serde_json::to_value(nav)
        .unwrap()
        .get("hide_status")
        .is_none());
}
