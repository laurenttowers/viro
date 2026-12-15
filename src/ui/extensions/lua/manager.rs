use super::*;
use registry::Request;

#[cfg(test)]
#[test]
fn community_renders_registry_and_direct_install_without_network() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    app.lua.community = true;
    app.lua.roots = vec![Default::default(), Default::default()];
    for width in [390., 1200.] {
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1200.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.extensions_view(ui));
            },
        );
        for title in [
            "Plugin Registry",
            "Install from GitHub",
            "Browse Plugins",
            "No registry loaded",
            "Load registry",
        ] {
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()==title)),
                "{title} at {width}"
            );
        }
        assert!(!app.lua.remote.busy());
    }
}

fn control(ui: &mut Ui, s: &Setting, v: &mut Json) -> bool {
    if s.kind == "section" {
        caption(ui, &s.label);
        if !s.description.is_empty() {
            ui.weak(&s.description);
        }
        return false;
    }
    let mut changed = false;
    ui_setting_row(ui, &s.label, &s.description, false, &mut false, |ui| {
        changed = match s.kind.as_str() {
            "toggle" => {
                let mut b = v.as_bool().unwrap_or_default();
                let changed = ui_toggle(ui, &mut b, "").changed();
                *v = b.into();
                changed
            }
            "slider" => {
                let mut n = v.as_f64().unwrap_or_default();
                let changed = ui_slider_f64(
                    ui,
                    &mut n,
                    s.min.unwrap_or_default()..=s.max.unwrap_or_default(),
                    s.step,
                    "",
                )
                .changed();
                *v = n.into();
                changed
            }
            "select" => {
                let old = v.clone();
                ui_select_menu(
                    ui,
                    "plugin-choice",
                    old.as_str().unwrap_or_default(),
                    ui.available_width().min(240.),
                    |ui| {
                        for opt in &s.options {
                            if ui_menu_item(ui, None, opt, "", old.as_str() == Some(opt), true)
                                .clicked()
                            {
                                *v = Json::String(opt.clone());
                                ui.close();
                            }
                        }
                    },
                );
                *v != old
            }
            "color" => {
                let mut c = v.as_str().and_then(color).unwrap_or_default();
                let changed = ui_color_swatch_rgba(ui, &mut c);
                *v = format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()).into();
                changed
            }
            _ => {
                let mut text = v.as_str().unwrap_or_default().to_string();
                let changed =
                    ui_text_input(ui, &mut text, "", Some(ui.available_width().min(340.)))
                        .changed();
                *v = text.chars().take(512).collect::<String>().into();
                changed
            }
        };
    });
    changed
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RegistryUrl {
    Empty,
    Persistable(String),
    SessionOnly(String),
    Invalid(String),
}

pub(super) fn classify_registry_url(raw: &str) -> RegistryUrl {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return RegistryUrl::Empty;
    }
    let parsed = match url::Url::parse(trimmed) {
        Ok(url) => url,
        Err(_) => return RegistryUrl::Invalid("Enter a valid public HTTPS URL".into()),
    };
    if let Err(e) = network::validate(&parsed, false) {
        return RegistryUrl::Invalid(e.to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return RegistryUrl::SessionOnly(parsed.into());
    }
    RegistryUrl::Persistable(parsed.into())
}

impl App {
    pub(super) fn can_persist_grants(&self) -> bool {
        self.writer.is_some() && !self.restore_error
    }
    pub(super) fn registry_draft_mut(&mut self) -> &mut String {
        if self.lua.registry_draft.is_none()
            || self.lua.registry_draft_source != self.ws.extensions.registry
        {
            self.lua.registry_draft_source = self.ws.extensions.registry.clone();
            self.lua.registry_draft = Some(self.ws.extensions.registry.clone());
        }
        self.lua.registry_draft.as_mut().unwrap()
    }
    pub(super) fn confirm_registry_draft(&mut self, fetch: bool) -> Option<String> {
        let draft = self.registry_draft_mut().clone();
        let writable = self.can_persist_grants();
        match classify_registry_url(&draft) {
            RegistryUrl::Empty => {
                if !fetch && writable {
                    self.ws.extensions.registry.clear();
                    self.lua.registry_draft_source.clear();
                    self.lua.registry_notice = "Cleared saved registry URL.".into();
                } else if !fetch {
                    self.lua.registry_notice =
                        "Read-only window: saved registry URL cannot be cleared here.".into();
                }
                None
            }
            RegistryUrl::Persistable(clean) => {
                if writable {
                    self.ws.extensions.registry = clean.clone();
                    self.lua.registry_draft_source = clean.clone();
                    self.lua.registry_draft = Some(clean.clone());
                    self.lua.registry_notice = if fetch {
                        String::new()
                    } else {
                        "Saved registry URL.".into()
                    };
                } else {
                    self.lua.registry_notice =
                        "Read-only window: using registry URL for this session only.".into();
                }
                fetch.then_some(clean)
            }
            RegistryUrl::SessionOnly(clean) => {
                self.lua.registry_notice =
                    "URL contains query or fragment parameters; used for this session only (not saved)."
                        .into();
                fetch.then_some(clean)
            }
            RegistryUrl::Invalid(reason) => {
                self.lua.registry_notice = format!("Registry URL not saved: {reason}");
                None
            }
        }
    }
    pub(in crate::ui::extensions) fn plugins_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Luau Plugins").font(semibold(16.)));
            badge(ui, &self.lua.plugins.len().to_string(), tokens().muted);
        });
        let safe = self.lua_safe();
        let writable = self.can_persist_grants();
        if !writable {
            ui.colored_label(
                tokens().warning,
                "Read-only window: durable permission grants cannot be saved here. You can stop running plugins for this session only.",
            );
        }
        let rows = self.extension_rows(Slot::Command);
        let mut open = None;
        let mut reload = None;
        let mut revoke = None;
        let mut session_stop = None;
        let mut grant_saved = None;
        let mut remove = None;
        for e in &self.lua.errors {
            ui.colored_label(tokens().error, e);
        }
        if self.lua.plugins.is_empty() {
            ui_card(ui, 14., |ui| {
                ui.set_width(ui.available_width());
                let description = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = SPACE_XS;
                    ui.label(RichText::new("No Luau plugins installed").font(semibold(14.5)));
                    ui.label(
                        RichText::new(
                            "Browse Community or place a plugin folder in .viro/plugins.",
                        )
                        .size(12.5)
                        .color(tokens().secondary),
                    );
                };
                let browse = |ui: &mut Ui| {
                    ui_button(ui, "Browse Community", ButtonVariant::Primary).clicked()
                };
                let clicked = if ui.available_width() >= 520. {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let clicked = browse(ui);
                            ui.vertical(description);
                            clicked
                        })
                        .inner
                    })
                    .inner
                } else {
                    ui.spacing_mut().item_spacing.y = SPACE_SM;
                    ui.vertical(description);
                    browse(ui)
                };
                if clicked {
                    self.lua.community = true;
                }
            });
        }
        for (id, p) in &mut self.lua.plugins {
            let m = &p.package.manifest;
            let approved = p.package.approved(self.ws.extensions.grants.get(&p.scope));
            let stopped_for_session = self.lua.session_stopped.contains(&p.scope);
            let active = approved && !stopped_for_session;
            ui.push_id(id, |ui| {
                ui_card(ui, SPACE_LG, |ui| {
                    ui.set_width(ui.available_width());
                    let grants = &mut self.ws.extensions.grants;
                    ui.horizontal_wrapped(|ui| {
                        let title_id = ui.label(RichText::new(&m.name).font(semibold(15.))).id;
                        badge(
                            ui,
                            if p.scope.starts_with("0:") {
                                "Space"
                            } else {
                                "Global"
                            },
                            tokens().lavender,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut enabled = active;
                            let can_toggle = !safe && writable;
                            if ui
                                .add_enabled_ui(can_toggle, |ui| ui_toggle(ui, &mut enabled, ""))
                                .inner
                                .labelled_by(title_id)
                                .on_disabled_hover_text(if safe {
                                    "Disabled in safe mode"
                                } else {
                                    "Read-only window: durable permission grants can only be changed in the writable window"
                                })
                                .on_hover_text(if active {
                                    "Disable and revoke saved permissions"
                                } else {
                                    "Enable and save the listed permissions"
                                })
                                .changed()
                                && writable
                            {
                                if active {
                                    revoke = Some(id.clone());
                                } else {
                                    grants.insert(
                                        p.scope.clone(),
                                        Grant {
                                            permissions: m.permissions.clone(),
                                            digest: p.package.digest.clone(),
                                        },
                                    );
                                    grant_saved = Some(m.name.clone());
                                    reload = Some(id.clone());
                                }
                            }

                            if !writable {
                                if stopped_for_session {
                                    badge(ui, "Stopped (session)", tokens().warning);
                                } else if !safe
                                    && (approved || p.vm.is_some() || p.start)
                                    && ui_button(ui, "Stop for session", ButtonVariant::Secondary)
                                        .on_hover_text("Stop this plugin for the current read-only session without changing saved grants")
                                        .clicked()
                                {
                                    session_stop = Some(id.clone());
                                }
                            }

                            if safe {
                                badge(ui, "Safe mode", tokens().warning);
                            }
                        });
                    });
                    ui.label(
                        RichText::new(format!("v{} · {}", m.version, m.author))
                            .size(11.5)
                            .color(tokens().muted),
                    );
                    ui.label(
                        RichText::new(&m.description)
                            .size(13.)
                            .color(tokens().secondary),
                    );
                    if !m.permissions.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Permissions");
                            for permission in &m.permissions {
                                badge(ui, permission, tokens().muted);
                            }
                        });
                    }
                    if p.shadow {
                        ui.colored_label(tokens().warning, "Shadows a global plugin with this ID");
                    }
                    if !approved && grants.contains_key(&p.scope) {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                tokens().warning,
                                "Code changed since you enabled it — review and re-enable",
                            );
                            if ui_button_enabled(ui, writable, "Forget approval", ButtonVariant::Ghost)
                                .on_disabled_hover_text("Read-only window: saved grants can only be changed in the writable window")
                                .clicked()
                                && writable
                            {
                                revoke = Some(id.clone());
                            }
                        });
                    } else if safe && grants.contains_key(&p.scope) {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak("Stored permission approval is paused in Safe Mode.");
                            if ui_button_enabled(ui, writable, "Forget approval", ButtonVariant::Ghost)
                                .on_disabled_hover_text("Read-only window: saved grants can only be changed in the writable window")
                                .clicked()
                                && writable
                            {
                                revoke = Some(id.clone());
                            }
                        });
                    }
                    ui_collapsible(ui, "Review package", "Review package", false, |ui| {
                        squircle_panel(
                            ui,
                            tokens().input,
                            Stroke::NONE,
                            radius_sm(),
                            Margin::same(8),
                            |ui| {
                                ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                                    ui.monospace(&p.package.digest);
                                    ui.monospace(&p.package.manifest_raw);
                                    ui.monospace(&p.package.script);
                                    if !p.package.styles.is_empty() {
                                        ui.monospace(format!("{:#?}", p.package.styles));
                                    }
                                });
                            },
                        );
                    });
                    let prefix = format!("lua:{id}:");
                    for r in &rows {
                        if r.id.starts_with(&prefix) {
                            if let Some(k) = &r.conflict {
                                ui.colored_label(
                                    tokens().warning,
                                    format!("{} · {k} already bound", r.title),
                                );
                            }
                        }
                    }
                    if p.style_rejected.get() {
                        ui.colored_label(
                            tokens().warning,
                            "Style overrides skipped because contrast would fall below 3:1.",
                        );
                    }
                    if !p.error.is_empty() {
                        ui.colored_label(tokens().error, &p.error);
                    }
                    if !m.settings.is_empty() {
                        ui_collapsible(ui, "Settings", "Settings", false, |ui| {
                            for s in &m.settings {
                                let mut value = p
                                    .package
                                    .data
                                    .settings
                                    .get(&s.id)
                                    .filter(|v| s.accepts(v))
                                    .unwrap_or(&s.default)
                                    .clone();
                                if ui.push_id(&s.id, |ui| control(ui, s, &mut value)).inner
                                    && s.accepts(&value)
                                {
                                    if let Some(vm) = &p.vm {
                                        if let Err(e) =
                                            vm.host.borrow_mut().set_setting(&s.id, value.clone())
                                        {
                                            p.error = e.to_string();
                                            continue;
                                        }
                                    } else {
                                        p.pending.mark_setting(s.id.clone(), value.clone())
                                    }
                                    p.package.data.settings.insert(s.id.clone(), value);
                                    p.cache.clear();
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui_button(ui, "Reload", ButtonVariant::Ghost).clicked() {
                            reload = Some(id.clone());
                        }
                        if ui_button(ui, "Open folder", ButtonVariant::Ghost).clicked() {
                            if let Err(e) = std::process::Command::new("explorer.exe")
                                .arg(&p.package.dir)
                                .spawn()
                            {
                                p.error = e.to_string()
                            }
                        }
                        if let Some(vm) = &p.vm {
                            for (key, (title, _)) in &vm.host.borrow().views {
                                if ui_button(ui, &format!("Open {title}"), ButtonVariant::Secondary)
                                    .clicked()
                                {
                                    open = Some(format!("{id}:{key}"))
                                }
                            }
                        }
                        if ui_button(ui, "Uninstall", ButtonVariant::Danger)
                            .on_hover_text("Move the plugin and its data to a hidden backup folder")
                            .clicked()
                        {
                            remove = Some(id.clone());
                        }
                    });
                })
            });
        }
        if let Some(id) = remove {
            if let Some(mut p) = self.lua.plugins.remove(&id) {
                if let Err(e) = p.flush_sync() {
                    p.error = e.to_string();
                    self.lua.plugins.insert(id, p);
                    self.platform.notify(
                        &format!("Could not save plugin state before uninstall: {e}"),
                        true,
                    );
                } else {
                    p.revoke();
                    match registry::archive(&p.package.dir) {
                        Ok(_) => {
                            if writable {
                                self.ws.extensions.grants.remove(&p.scope);
                                self.platform.notify("Plugin moved to backup", false);
                            } else {
                                self.platform.notify(
                                    "Plugin moved to backup (read-only window: saved grants unchanged)",
                                    false,
                                );
                            }
                        }
                        Err(e) => self.platform.notify(&e.to_string(), true),
                    }
                    self.lua.initialized = false;
                }
            }
        }
        if let Some(id) = session_stop {
            if self.lua.stop_for_session(&id) {
                self.platform.notify(
                    "Stopped plugin for this session only (saved grant unchanged)",
                    false,
                );
                ui.ctx().request_repaint();
            }
        }
        if let Some(name) = grant_saved {
            self.platform
                .notify(&format!("Saved permission grant for {name}"), false);
        }
        if let Some(id) = revoke {
            if writable {
                let removed = self.lua.revoke_plugin(&id, &mut self.ws.extensions);
                self.lua.plugins.remove(&id);
                if removed {
                    self.platform
                        .notify("Revoked saved permission grant", false);
                }
                ui.ctx().request_repaint();
            }
        }
        if let Some(id) = reload {
            self.lua.plugins.remove(&id);
            self.lua.initialized = false;
            ui.ctx().request_repaint();
        }
        if let Some(path) = open {
            self.visit(
                Place {
                    view: View::Plugin,
                    path,
                    ..Default::default()
                },
                1,
            )
        }
        ui.add_space(SPACE_SM);
    }
    pub(in crate::ui::extensions) fn community_ui(&mut self, ui: &mut Ui) {
        let _ = self.registry_draft_mut();
        let writable = self.can_persist_grants();
        let mut draft = self.lua.registry_draft.clone().unwrap_or_default();
        let mut confirm_refresh = false;
        let mut confirm_save = false;
        let remote = &mut self.lua.remote;
        let mut req = None;
        let sources = self
            .lua
            .plugins
            .values()
            .filter(|p| p.scope.starts_with("1:"))
            .filter_map(|p| p.source.as_ref())
            .collect::<Vec<_>>();
        let Some(root) = self.lua.roots.get(1).cloned() else {
            ui.label("Global plugin storage unavailable");
            return;
        };
        let busy = remote.busy();
        ui.add_enabled_ui(!busy, |ui| {
            ui_section_card(
                ui,
                "Plugin Registry",
                Some("Downloads are opt-in. Installed plugins always start disabled."),
                |_| {},
                |ui| {
                    let width = ui.available_width();
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Registry URL");
                        let field_width = if width > 540. {
                            (width - 370.).clamp(160., 420.)
                        } else {
                            (width - 108.).max(120.)
                        };
                        if ui_text_input(
                            ui,
                            &mut draft,
                            "https://…/community-plugins.json",
                            Some(field_width),
                        )
                        .changed()
                        {
                            draft = draft.chars().take(2048).collect();
                        }
                        if ui
                            .add_enabled_ui(!draft.trim().is_empty(), |ui| {
                                ui_icon_text_button(
                                    ui,
                                    Icon::Refresh,
                                    "Refresh",
                                    ButtonVariant::Secondary,
                                )
                            })
                            .inner
                            .clicked()
                        {
                            confirm_refresh = true;
                        }
                        if draft.trim() != self.ws.extensions.registry {
                            let label = if draft.trim().is_empty() {
                                "Clear saved"
                            } else {
                                "Save URL"
                            };
                            if ui_button_enabled(ui, writable, label, ButtonVariant::Ghost)
                                .on_disabled_hover_text(
                                    "Read-only window: registry URL cannot be saved here",
                                )
                                .clicked()
                                && writable
                            {
                                confirm_save = true;
                            }
                        }
                        if ui_button(ui, "Check updates", ButtonVariant::Secondary).clicked() {
                            req = remote.prepare_check(&sources);
                        }
                    });

                    if draft.trim().is_empty() {
                        ui.weak("Paste a published GitHub community-plugins.json URL to browse plugins.");
                    } else if matches!(classify_registry_url(&draft), RegistryUrl::SessionOnly(_)) {
                        ui.weak("Query-string or fragment URLs are used for this session only and are never saved.");
                    }
                    if !self.lua.registry_notice.is_empty() {
                        ui.weak(&self.lua.registry_notice);
                    }
                },
            );
            ui_section_card(
                ui,
                "Install from GitHub",
                Some("Fetch a Luau plugin directly by repository slug"),
                |_| {},
                |ui| {
                    let width = ui.available_width().min(280.);
                    ui.horizontal_wrapped(|ui| {
                        if ui_text_input(ui, &mut remote.direct, "owner/repo", Some(width)).changed() {
                            remote.direct = remote.direct.chars().take(257).collect();
                        }
                        if ui
                            .add_enabled_ui(!remote.direct.trim().is_empty(), |ui| {
ui_icon_text_button(ui,Icon::Plus,"Install",ButtonVariant::Secondary)
                            })
                            .inner
                            .clicked()
                        {
                            req = Some(Request::Install(registry::InstallPlan {
                                repo: remote.direct.trim().into(),
                                branch: None,
                                expected_id: None,
                                root: root.clone(),
                                previous: None,
                                expected_base_digest: None,
                                require_pins: false,
                                sha256: None,
                                pinned_version: None,
                            }))
                        }
                    });
                },
            );
        });
        ui.label(RichText::new("Browse Plugins").font(semibold(16.)));
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width().min(360.), CONTROL_MD),
                Layout::top_down(Align::Min),
                |ui| {
                    if filter_field(ui, &mut remote.query, "Search plugins…").changed() {
                        remote.query = remote.query.chars().take(128).collect();
                    }
                },
            );
            if busy {
                ui.spinner();
                if ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked() {
                    remote.cancel();
                }
            }
        });
        if !remote.message.is_empty() {
            ui.weak(&remote.message);
        }
        ui.add_enabled_ui(!busy, |ui| {
            remote.filter();
            let q = remote.query.trim().to_lowercase();
            let mut found = false;
            for (visible, e) in
                sources
                    .iter()
                    .copied()
                    .filter(|e| e.haystack.contains(&q))
                    .chain(
                        remote
                            .filtered
                            .iter()
                            .filter_map(|&i| remote.entries.get(i))
                            .filter(|e| {
                                !self.lua.plugins.get(&e.id).is_some_and(|p| {
                                    p.source.is_some() && p.scope.starts_with("1:")
                                })
                            }),
                    )
                    .enumerate()
            {
                found = true;
                if visible >= remote.limit.max(50) {
                    if ui_button(ui, "Show 50 more", ButtonVariant::Secondary).clicked() {
                        remote.limit = remote.limit.max(50) + 50
                    }
                    break;
                }

                ui.push_id(&e.id, |ui| {
                    ui_card(ui, SPACE_LG, |ui| {
                        ui.set_width(ui.available_width());
                        let installed = self.lua.plugins.get(&e.id);
                        let current = installed.map(|p| &p.package.manifest.version);
                        let update = current
                            .zip(remote.versions.get(&e.id))
                            .is_some_and(|(a, b)| b.cmp_precedence(a).is_gt())
                            && installed
                                .is_some_and(|p| p.scope.starts_with("1:") && p.source.is_some());
                        let available = update || installed.is_none();
                        let action = ui
                            .horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let clicked = if available {
                                        ui_button(
                                            ui,
                                            if update { "Update" } else { "Install" },
                                            ButtonVariant::Primary,
                                        )
                                        .clicked()
                                    } else {
                                        badge(ui, "Installed", tokens().success);
                                        false
                                    };
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&e.name).font(semibold(15.)));
                                        ui.label(
                                            RichText::new(format!("{} · {}", e.author, e.repo))
                                                .size(11.5)
                                                .color(tokens().muted),
                                        );
                                    });
                                    clicked
                                })
                                .inner
                            })
                            .inner;
                        ui.label(
                            RichText::new(&e.description)
                                .size(13.)
                                .color(tokens().secondary),
                        );
                        if let Some(err) = remote.failures.get(&e.id) {
                            ui.colored_label(tokens().warning, err);
                        }
                        if action {
                            // Bind exact origin, release, pins and current base digest
                            // into one plan; never silently downgrade a pinned plugin.
                            let candidate = remote
                                .entries
                                .iter()
                                .find(|entry| entry.id == e.id && entry.repo == e.repo);
                            let installed_ctx = installed.and_then(|p| {
                                p.source.as_ref().map(|source| {
                                    (
                                        source,
                                        &p.package.manifest.version,
                                        p.package.digest.as_str(),
                                    )
                                })
                            });
                            match registry::plan_install(e, installed_ctx, candidate, root.clone())
                            {
                                Ok(plan) => req = Some(Request::Install(plan)),
                                Err(err) => {
                                    remote.failures.insert(e.id.clone(), err.to_string());
                                }
                            }
                        }
                    })
                });
            }
            if !found && !q.is_empty() {
                ui_empty_state(
                    ui,
                    Icon::Search,
                    "No matching plugins",
                    "Try another search.",
                    |ui| {
                        if ui_button(ui, "Clear search", ButtonVariant::Secondary).clicked() {
                            remote.query.clear();
                        }
                    },
                );
            } else if remote.entries.is_empty() {
                ui_empty_state(
                    ui,
                    Icon::Code,
                    "No registry loaded",
                    "Fetch the configured registry to browse community plugins.",
                    |ui| {
                        if ui_button_enabled(
                            ui,
                            !draft.trim().is_empty(),
                            "Load registry",
                            ButtonVariant::Primary,
                        )
                        .clicked()
                        {
                            confirm_refresh = true;
                        }
                    },
                );
            }
        });
        self.lua.registry_draft = Some(draft);
        if confirm_save {
            self.confirm_registry_draft(false);
        }
        if confirm_refresh {
            if let Some(fetch_url) = self.confirm_registry_draft(true) {
                req = Some(Request::Refresh(
                    fetch_url,
                    root.parent().unwrap_or(&root).to_owned(),
                ));
            }
        }
        if let Some(r) = req {
            if let Request::Install(plan) = &r {
                if plan.previous.is_some() {
                    if let Some(id) = &plan.expected_id {
                        if let Some(p) = self.lua.plugins.get_mut(id) {
                            if let Err(e) = p.flush_sync() {
                                p.error = e.to_string();
                                self.platform.notify(
                                    &format!("Could not save plugin state before update: {e}"),
                                    true,
                                );
                                return;
                            }
                        }
                        self.lua.plugins.remove(id);
                        self.lua.theme.set(None);
                        self.lua.initialized = false;
                    }
                }
            }
            self.lua.remote.start(r);
            ui.ctx().request_repaint()
        }
    }
}
