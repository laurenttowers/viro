use super::*;
impl Tab {
    fn display_title(&self) -> String {
        let title = self.page.title();
        if self.preview {
            format!("Preview · {title}")
        } else {
            title
        }
    }
}
fn tab_width(ui: &Ui, title: String) -> f32 {
    (ui.painter()
        .layout_no_wrap(title, FontId::proportional(LABEL), tokens().text)
        .size()
        .x
        + 60.)
        .clamp(94., 208.)
}
impl App {
    pub(super) fn desktop(&mut self, ui: &mut Ui) {
        if self.worker.is_none() {
            let top_band = ui.max_rect().with_max_y(ui.max_rect().top() + 40.);
            chrome::drag_zone(ui, top_band, "recovery");
            let top = (ui.available_height() * 0.35 - 60.).max(8.);
            ScrollArea::vertical()
                .id_salt("vault-recovery")
                .show(ui, |ui| {
                    ui.add_space(top);
                    ui.vertical_centered(|ui| {
                        ui.set_max_width(ui.available_width().min(560.));
                        brand(ui, 40.);
                        ui.add_space(8.);
                        if self.error.is_empty() {
                            ui.label("Indexing your vault…");
                            ui.spinner();
                        } else {
                            ui.heading("Couldn’t open this vault");
                            ui.label(self.root.display().to_string());
                            ui.weak(&self.error);
                            ui.add_space(6.);
                            if ui.button("Open local folder…").clicked() {
                                self.pick_vault(ui.ctx());
                            }
                            if ui.button("Retry indexing").clicked() {
                                self.execute(Action::Rebuild, ui.ctx());
                            }
                            if self.platform.catalog.available() {
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    self.vault_catalog(ui)
                                });
                            }
                        }
                    });
                });
            return;
        }
        let rect = ui.available_rect_before_wrap();
        let panes = self.ws.geometry(ui, rect);
        if let Some(p) = ui
            .input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed()))
            .filter(|&p| ui.ctx().layer_id_at(p) == Some(ui.layer_id()))
        {
            if let Some((group, _)) = panes.iter().find(|(_, r)| r.contains(p)) {
                if let Some(j) = self.ws.visible_tab(*group).filter(|&j| j != self.ws.active) {
                    self.focus_tab(j);
                    self.sync();
                }
            }
        }
        for (group, area) in panes {
            if self.ws.visible_tab(group).is_some() {
                self.pane(ui, area, group);
            }
        }
    }
    fn pane(&mut self, parent: &mut Ui, rect: Rect, group: usize) {
        let mut child = parent.new_child(
            UiBuilder::new()
                .id_salt(("pane", group))
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        child.set_clip_rect(parent.clip_rect().intersect(rect));
        let ui = &mut child;
        if !self.zen {
            self.tab_strip(ui, group);
            if self.ws.current().group == group
                && (!self.ws.navigation.toolbar.is_empty()
                    || self.has_contributions(&[extensions::Slot::Toolbar]))
            {
                ui.horizontal_wrapped(|ui| {
                    for k in self.ws.navigation.toolbar.clone() {
                        if ui
                            .add_enabled(self.available(k), Button::new(self.ws.keys.hint(k)))
                            .clicked()
                        {
                            self.execute(k, ui.ctx());
                        }
                    }
                    self.contributions_ui(ui, extensions::Slot::Toolbar);
                });
            }
        }
        let other = self.ws.current().group != group;
        let Some(j) = self.ws.visible_tab(group) else {
            return;
        };
        let page = self.ws.tabs[j].page.clone();
        let id = self.g.path_id(&page.path);
        if !self.zen {
            let bar = ui.available_width();
            let narrow = bar < 470.;
            let ctx = ui.ctx().clone();
            egui_frame(tokens().bg, 0)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (next, icon, action) in [
                            (false, Icon::Back, Action::Back),
                            (true, Icon::Forward, Action::Forward),
                        ] {
                            let enabled = if next {
                                !self.ws.tabs[j].forward.is_empty()
                            } else {
                                !self.ws.tabs[j].back.is_empty()
                            };
                            if ui
                                .add_enabled_ui(enabled, |ui| {
                                    icon_button(ui, icon, &self.ws.keys.hint(action))
                                })
                                .inner
                                .clicked()
                            {
                                self.focus_tab(j);
                                self.travel(next);
                                return;
                            }
                        }
                        let w = (ui.available_width() - if narrow { 62. } else { 148. }).max(1.);
                        let label = if page.path.is_empty() {
                            page.title()
                        } else {
                            page.path.trim_end_matches(".md").replace('/', "  /  ")
                        };
                        let (rect, r) = ui.allocate_exact_size(
                            vec2(w, CONTROL),
                            if page.path.is_empty() {
                                Sense::hover()
                            } else {
                                Sense::click()
                            },
                        );
                        if !page.path.is_empty() {
                            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
                            if r.has_focus() {
                                row_fill(ui, &r, false);
                            }
                        }
                        search::draw(
                            ui,
                            rect,
                            4.,
                            &label,
                            if r.hovered() {
                                tokens().text
                            } else {
                                tokens().muted
                            },
                            13.,
                            1,
                        );
                        if !page.path.is_empty()
                            && r.on_hover_text(format!("Reveal in library\n{}", page.path))
                                .clicked()
                        {
                            self.ws.section = 0;
                            self.sidebar = true;
                            self.nav_popup = true;
                            self.reveal(&page.path)
                        }
                        if !narrow {
                            if icon_button(ui, Icon::Bookmark, "Bookmark").clicked() {
                                self.focus_tab(j);
                                self.bookmark()
                            }
                            if icon_button(ui, Icon::Eye, "Distraction-free view   Esc to exit")
                                .clicked()
                            {
                                self.execute(Action::Zen, &ctx)
                            }
                            icon_menu(ui, Icon::Split, "Split view", |ui| self.split_menu(ui));
                        }
                        if self.selected.is_some() {
                            if icon_button(ui, Icon::Inspector, "Toggle inspector").clicked() {
                                self.execute(Action::Inspector, &ctx)
                            }
                        } else if icon_button(ui, Icon::Search, "Open note").clicked() {
                            self.execute(Action::Open, &ctx)
                        }
                        icon_menu(ui, Icon::More, "Workspace and note actions", |ui| {
                            ui.set_min_width(206.);

                            if narrow {
                                self.split_menu(ui);
                                ui.separator();
                            }
                            for (k, name) in [
                                (Action::NewNote, "New note"),
                                (Action::Open, "Open note"),
                                (Action::Palette, "Command palette"),
                                (Action::Layouts, "Save or restore workspace"),
                                (Action::Reopen, "Reopen closed tab"),
                                (Action::Zen, "Distraction-free view"),
                                (Action::Bookmark, "Bookmark location"),
                            ] {
                                if ui
                                    .add_enabled(self.available(k), Button::new(name))
                                    .on_hover_text(self.ws.keys.hint(k))
                                    .clicked()
                                {
                                    self.execute(k, &ctx);
                                    ui.close()
                                }
                            }
                            if let Some(i) = id {
                                ui.separator();
                                if page.view == View::Note {
                                    if ui.button("Find in note").clicked() {
                                        self.execute(Action::Find, &ctx);
                                        ui.close()
                                    }
                                    let mut source = self.reader.showing_source();
                                    if ui.checkbox(&mut source, "Markdown source").changed() {
                                        self.reader.toggle_source();
                                    }
                                    ui.menu_button("Typography", |ui| self.prefs.ui(ui));
                                }
                                self.note_actions(ui, i)
                            }
                        });
                    });
                });
            let y = ui.next_widget_position().y - 2.;
            ui.painter().hline(
                ui.max_rect().x_range(),
                y,
                Stroke::new(1_f32, tokens().subtle),
            );
        }
        if j >= self.ws.tabs.len()
            || other != (self.ws.active != j)
            || self.ws.tabs[j].page.path != page.path
        {
            return;
        }
        ui.push_id((self.ws.tabs[j].id, page.title()), |ui| {
            if other {
                self.drawing_other = true;
                if let Some((_, cached)) = self.platform.readers[group]
                    .take()
                    .filter(|(key, _)| *key == self.ws.tabs[j].id)
                {
                    self.aux = cached;
                } else {
                    self.aux = Default::default();
                    self.aux.expanded = page.view == View::Note;
                    self.aux.offset = page.offset;
                    self.aux.restore = true;
                    self.aux.source = page.source;
                    self.aux.mark = page.mark;
                }
                std::mem::swap(&mut self.aux, &mut self.reader);
            }
            let old = self.selected;
            if other {
                self.selected = id;
            }
            self.graph_runtime.pane = group;
            match page.view {
                View::Note => {
                    if self.note_desk(ui, &page.path, id.filter(|&i| i < self.g.notes), other) {
                        // The working copy can outlive a rename or deletion.
                    } else if let Some(i) = id.filter(|&i| i < self.g.notes) {
                        self.full_note(ui, i)
                    } else {
                        ui.vertical_centered(|ui| {
                            ui.add_space(32.);
                            brand(ui, 36.);
                            ui.label("This note is missing from the index.");
                            if ui.button("Open another note").clicked() {
                                self.execute(Action::Open, ui.ctx())
                            }
                        });
                    }
                }
                View::Graph => {
                    if other {
                        let local = self.filters.local;
                        self.filters.local = page.local;
                        let shown =
                            std::mem::replace(&mut self.shown, self.filters.visible(&self.g, id));
                        self.canvas(ui);
                        self.shown = shown;
                        self.filters.local = local;
                    } else {
                        self.sync();
                        self.canvas(ui)
                    }
                }
                View::Library | View::Database => self.collection(ui, page.view == View::Database),
                View::Settings => self.settings(ui),
                View::Home => self.dashboard(ui),
                View::Extensions => self.extensions_view(ui),
                View::Plugin => self.plugin_page(ui, &page.path),
                View::Canvas => self.board(ui),
            }
            if other {
                self.selected = old;
                self.drawing_other = false;
                std::mem::swap(&mut self.aux, &mut self.reader);
                if let Some(t) = self.ws.tabs.get_mut(j) {
                    t.page.offset = self.aux.offset;
                    t.page.source = self.aux.source;
                    self.platform.readers[group] = Some((t.id, std::mem::take(&mut self.aux)));
                }
                if let Some((i, m, k)) = self.deferred.take() {
                    self.focus_tab(j);
                    self.open_note(i, m, k)
                }
            }
        });
    }
    fn split_menu(&mut self, ui: &mut Ui) {
        ui.set_width(190.);
        for (k, icon, title) in [
            (Action::SplitVertical, Icon::Split, "Split vertically"),
            (
                Action::SplitHorizontal,
                Icon::Horizontal,
                "Split horizontally",
            ),
            (Action::Merge, Icon::Layers, "Merge panes"),
        ] {
            if nav_row(ui, icon, title, "", false, 27.).clicked() {
                self.execute(k, ui.ctx());
                ui.close()
            }
        }
    }
    fn tab_strip(&mut self, ui: &mut Ui, group: usize) {
        #[derive(Clone, Copy, PartialEq)]
        enum TabAction {
            Focus,
            Close,
            Pin,
            CloseOthers,
            CloseRight,
            Move,
            Duplicate,
            New,
            Reorder(usize),
        }
        use TabAction::*;
        let mut action = None;
        let reserve = chrome::reserve(ui);
        // Empty strip space is the window's title bar: tabs added later take the pointer first.
        let (rect, strip_response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::click_and_drag());
        chrome::drag_window(ui.ctx(), &strip_response);
        let tint = tokens().bg.lerp_to_gamma(tokens().accent, 0.045);
        ui.painter()
            .rect_filled(rect.shrink(1.), tokens().radius, tint);
        let inner = rect.shrink2(vec2(8., 5.));
        let mut strip = ui.new_child(
            UiBuilder::new()
                .max_rect(inner.with_max_x((inner.right() - reserve).max(inner.left())))
                .layout(Layout::right_to_left(Align::Center)),
        );
        let ui = &mut strip;
        if icon_button(ui, Icon::Plus, "New tab").clicked() {
            action = Some((self.ws.active, New))
        }
        let total = self
            .ws
            .tabs
            .iter()
            .filter(|t| t.group == group)
            .map(|t| tab_width(ui, t.display_title()) + 3.)
            .sum::<f32>();
        let overflow = total > ui.available_width();
        if overflow {
            icon_menu(ui, Icon::ChevronDown, "All tabs", |ui| {
                ui.set_width(246.);
                ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                    for (j, t) in self
                        .ws
                        .tabs
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.group == group)
                    {
                        if ui
                            .add(
                                Button::selectable(j == self.ws.active, t.display_title())
                                    .truncate(),
                            )
                            .on_hover_text(&t.page.path)
                            .clicked()
                        {
                            action = Some((j, Focus));
                            ui.close()
                        }
                    }
                });
            })
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let viewport = ui.available_width();
            let slots = (viewport / 122.).floor().max(1.);
            let overflow_width = (viewport + 3.) / slots - 3.;
            ScrollArea::horizontal()
                .id_salt("tabs")
                .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (j, t) in self
                            .ws
                            .tabs
                            .iter()
                            .enumerate()
                            .filter(|(_, t)| t.group == group)
                        {
                            let active = self.ws.visible_tab(group) == Some(j);
                            let mut title = t.display_title();
                            if self.author.dirty(&t.page.path) {
                                title.push_str("  •");
                            }
                            let color = self
                                .g
                                .path_id(&t.page.path)
                                .map(|id| self.g.nodes[id].color());
                            let icon = if t.pin {
                                Icon::Pin
                            } else {
                                match t.page.view {
                                    View::Note => Icon::File,
                                    View::Graph => Icon::Graph,
                                    View::Database => Icon::Database,
                                    View::Library => Icon::Library,
                                    View::Settings => Icon::Settings,
                                    View::Home => Icon::Layers,
                                    View::Extensions | View::Plugin => Icon::Code,
                                    View::Canvas => Icon::Canvas,
                                }
                            };
                            let w = if overflow {
                                overflow_width
                            } else {
                                tab_width(ui, title.clone())
                            };
                            let (rect, r) =
                                ui.allocate_exact_size(vec2(w, 29.), Sense::click_and_drag());
                            r.widget_info(|| {
                                WidgetInfo::selected(
                                    WidgetType::SelectableLabel,
                                    ui.is_enabled(),
                                    active,
                                    &title,
                                )
                            });
                            row_fill(ui, &r, active);
                            if active && !r.has_focus() {
                                ui.painter().rect_stroke(
                                    rect,
                                    tokens().radius.min(8),
                                    Stroke::new(1_f32, tokens().strong),
                                    StrokeKind::Inside,
                                );
                            }
                            let c = rect.left_center() + vec2(16., 0.);
                            draw_icon(
                                ui,
                                c,
                                icon,
                                if active {
                                    tokens().lavender
                                } else {
                                    tokens().muted
                                },
                            );
                            if let Some(color) = color {
                                ui.painter().circle_filled(c + vec2(5., 5.), 3., color);
                            }
                            let ink = if active {
                                tokens().text
                            } else {
                                tokens().secondary
                            };
                            search::draw(
                                ui,
                                rect.with_min_x(rect.left() + 24.)
                                    .with_max_x(rect.right() - CONTROL),
                                5.,
                                &title,
                                ink,
                                13.,
                                1,
                            );
                            let close = rect.right_center() - vec2(13., 0.);
                            let close_r = (!t.pin).then(|| {
                                let hit = ui.interact(
                                    Rect::from_center_size(close, Vec2::splat(CONTROL)),
                                    r.id.with("close"),
                                    Sense::click(),
                                );
                                hit.widget_info(|| {
                                    WidgetInfo::labeled(
                                        WidgetType::Button,
                                        ui.is_enabled(),
                                        format!("Close {title}"),
                                    )
                                });
                                if hit.hovered() || hit.has_focus() || active || r.hovered() {
                                    row_fill(ui, &hit, false);
                                    draw_icon(
                                        ui,
                                        close,
                                        Icon::Close,
                                        if hit.hovered() {
                                            tokens().text
                                        } else {
                                            tokens().muted
                                        },
                                    );
                                }
                                hit.on_hover_text("Close tab")
                            });
                            if r.middle_clicked()
                                || close_r
                                    .as_ref()
                                    .is_some_and(|hit| hit.clicked() || hit.middle_clicked())
                            {
                                action = Some((j, Close));
                            } else if r.clicked() {
                                action = Some((j, Focus));
                            }
                            if active {
                                let visible = (j, viewport.round() as i32);
                                let old = ui.data_mut(|d| {
                                    let key = ui.id().with("current-tab");
                                    let old = d.get_temp::<(usize, i32)>(key);
                                    d.insert_temp(key, visible);
                                    old
                                });
                                if old != Some(visible) {
                                    r.scroll_to_me_animation(None, style::ScrollAnimation::none());
                                }
                            }
                            r.dnd_set_drag_payload(t.id);
                            if let Some(from) = r.dnd_release_payload::<dock::TabId>() {
                                if let Some(src) = self
                                    .ws
                                    .tabs
                                    .iter()
                                    .position(|t| t.id == *from)
                                    .filter(|&src| src != j)
                                {
                                    action = Some((src, Reorder(j)));
                                }
                            }
                            r.context_menu(|ui| {
                                for (k, text) in [
                                    (Pin, if t.pin { "Unpin" } else { "Pin" }),
                                    (CloseOthers, "Close others"),
                                    (CloseRight, "Close to right"),
                                    (Move, "Move to other pane"),
                                    (Duplicate, "Duplicate"),
                                ] {
                                    if ui.button(text).clicked() {
                                        action = Some((j, k));
                                        ui.close()
                                    }
                                }
                            });
                            r.on_hover_text(if t.page.path.is_empty() {
                                &title
                            } else {
                                &t.page.path
                            });
                        }
                    });
                });
        });
        let Some((j, k)) = action else { return };
        self.capture();
        match k {
            Focus => self.ws.focus(j),
            Close => self.ws.close(j),
            Pin => self.ws.tabs[j].pin ^= true,
            CloseOthers | CloseRight => {
                let g = self.ws.tabs[j].group;
                self.ws.focus(j);
                for i in (0..self.ws.tabs.len()).rev() {
                    if self.ws.tabs[i].group == g && i != j && (k == CloseOthers || i > j) {
                        self.ws.close(i)
                    }
                }
            }
            Move => {
                let dest = self.ws.adjacent(self.ws.tabs[j].group);
                self.ws.tabs[j].group = dest;
                self.ws.focus(j)
            }
            Duplicate => {
                self.visit(self.ws.tabs[j].page.clone(), 1);
                return;
            }
            New => {
                self.visit(
                    Place {
                        view: View::Library,
                        ..Default::default()
                    },
                    1,
                );
                return;
            }
            Reorder(to) => {
                self.ws.reorder(j, to);
            }
        }
        self.bind()
    }
}
