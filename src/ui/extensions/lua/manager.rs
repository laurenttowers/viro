use super::*;
use registry::Request;
fn control(ui: &mut Ui, s: &Setting, v: &mut Json) -> bool {
    if !s.description.is_empty() {
        ui.weak(&s.description);
    }
    match s.kind.as_str() {
        "section" => {
            ui.heading(&s.label);
            false
        }
        "toggle" => {
            let mut b = v.as_bool().unwrap_or_default();
            let changed = ui.checkbox(&mut b, &s.label).changed();
            *v = b.into();
            changed
        }
        "slider" => {
            let mut n = v.as_f64().unwrap_or_default();
            let mut slider = Slider::new(
                &mut n,
                s.min.unwrap_or_default()..=s.max.unwrap_or_default(),
            )
            .text(&s.label);
            if let Some(step) = s.step {
                slider = slider.step_by(step)
            }
            let changed = ui.add(slider).changed();
            *v = n.into();
            changed
        }
        "select" => {
            let old = v.clone();
            ComboBox::from_label(&s.label)
                .selected_text(v.as_str().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for opt in &s.options {
                        ui.selectable_value(v, Json::String(opt.clone()), opt);
                    }
                });
            *v != old
        }
        "color" => {
            ui.label(&s.label);
            let mut c = v.as_str().and_then(color).unwrap_or_default();
            let changed = ui.color_edit_button_srgba(&mut c).changed();
            *v = format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()).into();
            changed
        }
        _ => {
            ui.label(&s.label);
            let mut text = v.as_str().unwrap_or_default().to_string();
            let changed = ui
                .add(TextEdit::singleline(&mut text).char_limit(512))
                .changed();
            *v = text.into();
            changed
        }
    }
}
impl App {
    pub(in crate::ui::extensions) fn plugins_ui(&mut self, ui: &mut Ui) {
        ui.heading("Luau plugins");
        let safe = self.lua_safe();
        let rows = self.extension_rows(Slot::Command);
        let mut open = None;
        let mut reload = None;
        let mut remove = None;
        for e in &self.lua.errors {
            ui.colored_label(tokens().error, e);
        }
        if self.lua.plugins.is_empty() {
            ui.weak("Browse Community or add a folder under .viro/plugins.");
        }
        for (id, p) in &mut self.lua.plugins {
            let m = &p.package.manifest;
            let active = p.package.approved(self.ws.extensions.grants.get(&p.scope));
            ui.push_id(id, |ui| {
                surface(tokens().panel, 10).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&m.name);
                        ui.weak(format!(
                            "{} · {} · {}",
                            m.version,
                            m.author,
                            if p.scope.starts_with("0:") {
                                "Space"
                            } else {
                                "Global"
                            }
                        ));
                    });
                    ui.label(&m.description);
                    ui.small(format!("Permissions · {}", m.permissions.join(", ")));
                    let grants = &mut self.ws.extensions.grants;

                    if p.scope.starts_with("0:") {
                        ui.colored_label(tokens().warning, RichText::new("Space").strong());
                    }
                    if p.shadow {
                        ui.colored_label(tokens().warning, "Shadows a global plugin with this ID");
                    }
                    if !active && grants.contains_key(&p.scope) {
                        ui.colored_label(
                            tokens().warning,
                            "Code changed since you enabled it — review and re-enable",
                        );
                    }
                    ui.collapsing("Review package", |ui| {
                        ui.monospace(&p.package.digest);
                        ui.monospace(&p.package.manifest_raw);
                        ui.monospace(&p.package.script);
                        if !p.package.styles.is_empty() {
                            ui.monospace(format!("{:#?}", p.package.styles));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                !safe,
                                Button::new(if active { "Disable" } else { "Enable" }),
                            )
                            .clicked()
                        {
                            if active {
                                grants.remove(&p.scope);
                            } else {
                                grants.insert(
                                    p.scope.clone(),
                                    Grant {
                                        permissions: m.permissions.clone(),
                                        digest: p.package.digest.clone(),
                                    },
                                );
                            }
                            reload = Some(id.clone());
                        }
                        if ui.button("Reload").clicked() {
                            reload = Some(id.clone());
                        }
                        if ui.button("Open folder").clicked() {
                            if let Err(e) = std::process::Command::new("explorer.exe")
                                .arg(&p.package.dir)
                                .spawn()
                            {
                                p.error = e.to_string()
                            }
                        }
                        if ui
                            .button("Uninstall")
                            .on_hover_text("Move the plugin and its data to a hidden backup folder")
                            .clicked()
                        {
                            remove = Some(id.clone());
                        }
                        if let Some(vm) = &p.vm {
                            for (key, (title, _)) in &vm.host.borrow().views {
                                if ui.button(format!("Open {title}")).clicked() {
                                    open = Some(format!("{id}:{key}"))
                                }
                            }
                        }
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
                        ui.collapsing("Settings", |ui| {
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
                                        p.pending.mark()
                                    }
                                    p.package.data.settings.insert(s.id.clone(), value);
                                    p.cache.clear();
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    }
                })
            });
        }
        if let Some(id) = remove {
            if let Some(mut p) = self.lua.plugins.remove(&id) {
                p.stop();
                match p
                    .pending
                    .flush(&p.package, None)
                    .and_then(|_| registry::archive(&p.package.dir))
                {
                    Ok(_) => {
                        self.ws.extensions.grants.remove(&p.scope);
                        self.platform.notify("Plugin moved to backup", false)
                    }
                    Err(e) => self.platform.notify(&e.to_string(), true),
                }
                self.lua.initialized = false;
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
        ui.separator();
    }
    pub(in crate::ui::extensions) fn community_ui(&mut self, ui: &mut Ui) {
        ui.heading("Community plugins");
        ui.weak("Downloads are opt-in. Installed plugins start disabled.");
        if self.ws.extensions.registry.is_empty() {
            ui.label("Paste your published GitHub community-plugins.json URL to browse plugins.");
        }
        ui.label("Registry URL");
        ui.add(
            TextEdit::singleline(&mut self.ws.extensions.registry)
                .desired_width(f32::INFINITY)
                .char_limit(2048),
        );
        let remote = &mut self.lua.remote;
        let mut req = None;
        let sources = self
            .lua
            .plugins
            .values()
            .filter(|p| p.scope.starts_with("1:"))
            .filter_map(|p| p.source.as_ref())
            .collect::<Vec<_>>();
        let Some(root) = self.lua.roots.get(1) else {
            ui.label("Global plugin storage unavailable");
            return;
        };
        ui.add_enabled_ui(!remote.busy(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.ws.extensions.registry.trim().is_empty(),
                        Button::new("Refresh"),
                    )
                    .clicked()
                {
                    req = Some(Request::Refresh(
                        self.ws.extensions.registry.clone(),
                        root.parent().unwrap_or(root).to_owned(),
                    ))
                }
                if ui.button("Check updates").clicked() {
                    // Prefer the loaded registry's entry: its pins and version
                    // are newer than the ones saved at install time.
                    req = Some(Request::Check(
                        sources
                            .iter()
                            .map(|s| {
                                remote
                                    .entries
                                    .iter()
                                    .find(|r| r.id == s.id && r.repo == s.repo)
                                    .unwrap_or(s)
                                    .clone()
                            })
                            .collect(),
                    ))
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut remote.direct)
                        .hint_text("owner/repo")
                        .char_limit(257),
                );
                if ui.button("Install from GitHub").clicked() {
                    req = Some(Request::Install(
                        remote.direct.trim().into(),
                        None,
                        None,
                        root.clone(),
                        None,
                        None,
                        None,
                    ))
                }
            });
            ui.add(
                TextEdit::singleline(&mut remote.query)
                    .hint_text("Search plugins")
                    .char_limit(128),
            );
            remote.filter();
            let q = remote.query.trim().to_lowercase();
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
                if visible >= remote.limit.max(50) {
                    if ui.button("Show 50 more").clicked() {
                        remote.limit = remote.limit.max(50) + 50
                    }
                    break;
                }

                ui.push_id(&e.id, |ui| {
                    surface(tokens().panel, 10).show(ui, |ui| {
                        ui.strong(&e.name);
                        ui.weak(format!("{} · {}", e.author, e.repo));
                        ui.label(&e.description);
                        if let Some(err) = remote.failures.get(&e.id) {
                            ui.colored_label(tokens().warning, err);
                        }
                        let installed = self.lua.plugins.get(&e.id);
                        let current = installed.map(|p| &p.package.manifest.version);
                        let update = current
                            .zip(remote.versions.get(&e.id))
                            .is_some_and(|(a, b)| b.cmp_precedence(a).is_gt())
                            && installed
                                .is_some_and(|p| p.scope.starts_with("1:") && p.source.is_some());
                        if ui
                            .add_enabled(
                                update || installed.is_none(),
                                Button::new(if update {
                                    "Update"
                                } else if installed.is_some() {
                                    "Installed"
                                } else {
                                    "Install"
                                }),
                            )
                            .clicked()
                        {
                            // Pins and their version always travel together. Saved
                            // pins only describe the installed release, so they
                            // block an update until the registry is refreshed.
                            let (sha256, pinned) = match remote
                                .entries
                                .iter()
                                .find(|entry| entry.id == e.id && entry.repo == e.repo)
                            {
                                Some(entry) => (entry.sha256.clone(), entry.version.clone()),
                                None => (
                                    e.sha256.clone(),
                                    e.version.clone().or_else(|| current.cloned()),
                                ),
                            };
                            req = Some(Request::Install(
                                e.repo.clone(),
                                e.branch.clone(),
                                Some(e.id.clone()),
                                root.clone(),
                                current.cloned(),
                                sha256,
                                pinned,
                            ))
                        }
                    })
                });
            }
        });
        if let Some(r) = req {
            if let Request::Install(_, _, Some(id), _, Some(_), _, _) = &r {
                self.lua.plugins.remove(id);
                self.lua.theme.set(None);
                self.lua.initialized = false;
            }
            remote.start(r);
            ui.ctx().request_repaint()
        }
        if remote.busy() {
            ui.spinner();
            if ui.button("Cancel").clicked() {
                remote.cancel()
            }
        }
        ui.label(&remote.message);
    }
}
