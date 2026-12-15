//! Data-only API 1 providers and API 2 host compositions.
mod compose;
pub(super) mod lua;
use super::*;
pub(super) use compose::Slot;
use compose::{Contract, Runtime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Contribution {
    Progress,
    Words,
    Random,
    Statistics,
    Recent,
    Groups,
    Timer,
    Welcome,
}
use Contribution::*;
impl Contribution {
    fn required(self) -> &'static [&'static str] {
        match self {
            Progress => &["active-note.read", "ui.reader"],
            Words => &["active-note.read", "ui.reader", "storage.private"],
            Random => &["notes.pick", "ui.command"],
            Statistics => &["statistics.read", "ui.dashboard"],
            Recent => &["history.read", "ui.dashboard"],
            Groups => &["ui.graph"],
            Timer => &["ui.command", "ui.status", "storage.private"],
            Welcome => &["ui.dashboard", "storage.private"],
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const LOCAL: &str = include_str!("../../examples/extensions/local-welcome.json");
    #[test]
    fn disabled_install_preserves_running_timer() {
        let mut settings = Extensions::default();
        let mut host = Host::new(&settings);
        let deadline = Instant::now() + Duration::from_secs(120);
        host.deadline = Some(deadline);
        host.installed(settings.install(LOCAL.into()).unwrap());
        assert_eq!(host.deadline, Some(deadline));
        assert!(!settings.enabled("studio.welcome", false));
        assert_eq!(host.query, "studio.welcome");
        assert_eq!(host.entries.len(), 9);
    }
    #[test]
    fn manifests_deny_version_drift_excess_privilege_and_code() {
        for raw in [
            LOCAL.replace("ui.dashboard", "vault.write"),
            LOCAL.replace("storage.private", "network"),
            LOCAL.replace("studio.", "viro."),
            LOCAL.replace("studio.", "../"),
            LOCAL.replace("api_version\": 1", "api_version\": 2"),
            LOCAL.replace(
                "\"contributes\": \"welcome\"",
                "\"contributes\": \"script\"",
            ),
            LOCAL.replacen('{', "{\"run\":\"shell\",", 1),
            " ".repeat(16385),
        ] {
            assert!(Manifest::parse(&raw, false).is_err());
        }
    }
    #[test]
    fn isolated_local_extension_can_be_disabled_reloaded_and_removed() {
        let mut settings = Extensions::default();
        let mut host = Host::new(&settings);
        assert_eq!(host.entries.len(), 8);
        assert!(host.diagnostics.is_empty());
        settings.install(LOCAL.into()).unwrap();
        assert!(settings.install(LOCAL.into()).is_err());
        assert!(settings.private["studio.welcome"]
            .message
            .starts_with("Welcome back"));
        settings.local.insert("broken.id".into(), "{".into());
        host.reload(&settings);
        assert_eq!(host.diagnostics.len(), 1);
        assert_eq!(host.active(&settings, Welcome).unwrap().id, "viro.welcome");
        settings.disabled.insert("viro.welcome".into());
        assert!(host.active(&settings, Welcome).is_none());
        settings.disabled.remove("studio.welcome");
        assert_eq!(
            host.active(&settings, Welcome).unwrap().id,
            "studio.welcome"
        );
        host.forced_safe = true;
        assert!(host.active(&settings, Welcome).is_none());
        host.forced_safe = false;
        settings.safe = true;
        assert!(host.active(&settings, Welcome).is_none());
        settings.safe = false;
        settings
            .private
            .insert("studio.welcome".into(), Options::default());
        host.reload_one(&settings, "studio.welcome").unwrap();
        settings.local.insert("studio.welcome".into(), "{".into());
        assert!(host.reload_one(&settings, "studio.welcome").is_err());
        assert!(host.active(&settings, Welcome).is_none());
        settings.remove("studio.welcome");
        settings.remove("broken.id");
        host.reload(&settings);
        assert!(
            host.diagnostics.is_empty()
                && settings.private.is_empty()
                && host.active(&settings, Welcome).is_none()
        );
    }
    #[test]
    fn safe_mode_only_restores_automatically_displaced_builtins() {
        let mut s = Extensions::default();
        s.install(LOCAL.into()).unwrap();
        let mut host = Host::new(&s);
        let local = host
            .entries
            .iter()
            .find(|m| m.id == "studio.welcome")
            .unwrap();
        s.toggle(local, &host.entries, false);
        assert_eq!(host.active(&s, Welcome).unwrap().id, "studio.welcome");
        s.safe = true;
        assert_eq!(host.active(&s, Welcome).unwrap().id, "viro.welcome");
        assert!(host.active(&s, Groups).is_none());
        s.safe = false;
        host.forced_safe = true;
        assert_eq!(host.active(&s, Welcome).unwrap().id, "viro.welcome");
        host.forced_safe = false;
        s.remove("studio.welcome");
        assert!(host.active(&s, Welcome).is_none());
    }
    #[test]
    fn local_appearance_pack_follows_enablement_and_safe_mode() {
        let raw = include_str!("../../examples/extensions/lagoon.json");
        let mut settings = Extensions::default();
        settings.install(raw.into()).unwrap();
        let host = Host::new(&settings);
        assert_eq!(host.packages(&settings).count(), 0);
        settings.disabled.remove("studio.lagoon");
        let entry = host.packages(&settings).next().unwrap();
        assert!(entry.theme.as_ref().is_some_and(theme::Theme::valid));
        assert!(matches!(entry.icons.unwrap()[0], Icon::Book));
        settings.safe = true;
        assert_eq!(host.packages(&settings).count(), 0);
        assert!(Manifest::parse(&raw.replace("ui.theme", "ui.command"), false).is_err());
    }
    #[test]
    fn desktop_extensions_safe_mode_clears_scrollbar() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let mut right = 0.;
        for _ in 0..2 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 480.))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    right = ui.available_rect_before_wrap().right();
                    app.extension_page(ui);
                });
            });
            let edge = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "Safe mode" => {
                        Some(t.pos.x + t.galley.size().x)
                    }
                    _ => None,
                })
                .expect("Safe mode label");
            assert!(right - edge >= SPACE_MD - 0.5, "clearance {}", right - edge);
        }
    }
    #[test]
    fn builtin_controls_use_live_graph_and_active_provider() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let files = [(
            "First.md".to_string(),
            crate::parse::File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan("one two three")),
            },
        )]
        .into_iter()
        .collect();
        app.g = Arc::new(Graph::build(&files));
        app.execute(Action::Random, &ctx);
        assert_eq!(app.ws.current().page.path, "First.md");
        assert_eq!(app.ws.recent, ["First.md"]);
        assert!(app.enabled(Progress) && app.enabled(Recent) && app.enabled(Statistics));
        assert!(!app.enabled(Groups));
        app.ws.extensions.disabled.remove("viro.groups");
        assert!(app.enabled(Groups));
        app.ws
            .extensions
            .private
            .entry("viro.words".into())
            .or_default()
            .wpm = 170;
        assert_eq!(app.reading_speed(), 170);
        app.ws
            .extensions
            .private
            .entry("viro.welcome".into())
            .or_default()
            .message = "Testing".into();
        assert_eq!(app.welcome(), "Testing");
        let output = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| app.dashboard(ui));
        });
        assert!(output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains("1 notes"))));
        app.ws.extensions.disabled.insert("viro.random".into());
        app.show_view(View::Home);
        app.execute(Action::Random, &ctx);
        assert_eq!(app.ws.view(), View::Home);
    }
    #[test]
    fn timer_cancels_and_provider_state_is_vault_local() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.timer();
        assert!(app.platform.host.deadline.is_some());
        app.timer();
        assert!(app.platform.host.deadline.is_none());
        app.ws.extensions.disabled.insert("viro.timer".into());
        app.timer();
        assert!(app.platform.host.deadline.is_none());
        app.ws.annotations.insert("A.md".into(), "draft".into());
        let other = App::new("second".into(), &ctx);
        assert!(other.enabled(Timer) && other.ws.annotations.is_empty());
    }
}
const BUILTINS: [&str; 8] = [
    include_str!("../../examples/extensions/progress.json"),
    include_str!("../../examples/extensions/words.json"),
    include_str!("../../examples/extensions/random.json"),
    include_str!("../../examples/extensions/statistics.json"),
    include_str!("../../examples/extensions/recent.json"),
    include_str!("../../examples/extensions/groups.json"),
    include_str!("../../examples/extensions/timer.json"),
    include_str!("../../examples/extensions/welcome.json"),
];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub id: String,
    pub name: String,
    version: String,
    author: String,
    api_version: u8,
    description: String,
    #[serde(default)]
    message: Option<String>,
    category: String,
    permissions: Vec<String>,
    contributes: Contract,
    pub theme: Option<theme::Theme>,
    pub icons: Option<[Icon; 12]>,
}
impl Manifest {
    fn parse(raw: &str, builtin: bool) -> Result<Self, &'static str> {
        if raw.len() > 16384 {
            return Err("Manifest exceeds 16 KiB");
        }
        let m: Self =
            serde_json::from_str(raw).map_err(|_| "Malformed manifest or unknown capability")?;
        if !matches!(
            (m.api_version, &m.contributes),
            (1, Contract::Exclusive(_)) | (2, Contract::Many(_))
        ) {
            return Err("Requires a different extension API");
        }
        if m.id.len() > 64
            || !m.id.contains('.')
            || m.id.split('.').any(|s| {
                s.is_empty()
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            || m.id.starts_with("viro.") != builtin
        {
            return Err("Invalid or reserved extension ID");
        }
        if m.version.split('.').count() != 3
            || !m.version.split('.').all(|n| {
                !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u16>().is_ok()
            })
        {
            return Err("Expected a three-part numeric version");
        }
        for (s, max) in [
            (&m.name, 72),
            (&m.author, 72),
            (&m.category, 40),
            (&m.description, 320),
        ] {
            if s.trim().is_empty() || s.len() > max || s.contains(char::is_control) {
                return Err("Invalid display text");
            }
        }
        if m.message.as_ref().is_some_and(|v| {
            !matches!(m.contributes, Contract::Exclusive(Welcome))
                || v.len() > 640
                || v.contains(char::is_control)
        }) {
            return Err("Only welcome widgets accept a short message");
        }
        let mut required = m.contributes.permissions()?;
        if m.icons.is_some() || m.theme.is_some() {
            if m.api_version != 2 {
                return Err("appearance packages require API 2");
            }
            if m.icons.is_some() {
                required.insert("ui.icons");
            }
            if let Some(theme) = &m.theme {
                if !theme.valid() {
                    return Err("invalid extension theme");
                }
                required.insert("ui.theme");
            }
        }
        if m.permissions.len() != required.len()
            || !required
                .iter()
                .all(|p| m.permissions.iter().any(|v| v == p))
        {
            return Err("Missing or excessive permissions");
        }
        Ok(m)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Extensions {
    local: BTreeMap<String, String>,
    disabled: BTreeSet<String>,
    displaced: BTreeMap<String, String>,
    private: BTreeMap<String, Options>,
    pub safe: bool,
    grants: BTreeMap<String, lua::Grant>,
    #[serde(deserialize_with = "lua::registry_url")]
    registry: String,
}
#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    minutes: u16,
    wpm: u16,
    message: String,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            minutes: 25,
            wpm: 220,
            message: "What would you like to explore today?".into(),
        }
    }
}
impl Default for Extensions {
    fn default() -> Self {
        Self {
            local: Default::default(),
            disabled: BTreeSet::from(["viro.groups".into()]),
            displaced: Default::default(),
            private: Default::default(),
            safe: false,
            grants: Default::default(),
            registry: lua::DEFAULT_URL.into(),
        }
    }
}
impl Extensions {
    pub(super) fn valid(&self) -> bool {
        self.local.len() <= 32
            && self.local.values().all(|raw| raw.len() <= 16384)
            && self.private.len() <= 40
            && self.private.values().all(|v| {
                (1..=120).contains(&v.minutes)
                    && (80..=600).contains(&v.wpm)
                    && v.message.len() <= 640
            })
    }
    fn install(&mut self, raw: String) -> Result<Manifest, &'static str> {
        let manifest = Manifest::parse(&raw, false)?;
        if self.local.contains_key(&manifest.id) {
            return Err("ID already installed");
        }
        if self.local.len() >= 32 {
            return Err("Local extension limit reached");
        }
        if let Some(message) = manifest
            .message
            .clone()
            .or_else(|| matches!(manifest.contributes, Contract::Many(_)).then(String::new))
        {
            self.private.insert(
                manifest.id.clone(),
                Options {
                    message,
                    ..Default::default()
                },
            );
        }
        self.disabled.insert(manifest.id.clone());
        self.local.insert(manifest.id.clone(), raw);
        Ok(manifest)
    }
    fn enabled(&self, id: &str, forced: bool) -> bool {
        let safe = forced || self.safe;
        if !id.starts_with("viro.") {
            return !safe && self.local.contains_key(id) && !self.disabled.contains(id);
        }
        !self.disabled.contains(id)
            || (safe
                && self.displaced.get(id).is_some_and(|local| {
                    self.local.contains_key(local) && !self.disabled.contains(local)
                }))
    }
    fn toggle(&mut self, m: &Manifest, entries: &[Manifest], active: bool) {
        if active {
            self.disabled.insert(m.id.clone());
            self.displaced.retain(|id, by| id != &m.id && by != &m.id);
            return;
        }
        if let Contract::Exclusive(slot) = m.contributes {
            for other in entries
                .iter()
                .filter(|o| matches!(o.contributes,Contract::Exclusive(k) if k == slot))
            {
                if other.id.starts_with("viro.")
                    && self.local.contains_key(&m.id)
                    && (!self.disabled.contains(&other.id)
                        || self.displaced.contains_key(&other.id))
                {
                    self.displaced.insert(other.id.clone(), m.id.clone());
                }
                self.disabled.insert(other.id.clone());
            }
        }
        self.disabled.remove(&m.id);
        self.displaced.remove(&m.id);
    }
    fn remove(&mut self, id: &str) {
        self.displaced.retain(|_, provider| provider != id);
        self.local.remove(id);
        self.disabled.remove(id);
        self.private.remove(id);
    }
}
#[derive(Default)]
pub(super) struct Host {
    pub entries: Vec<Manifest>,
    pub diagnostics: Vec<String>,
    query: String,
    category: String,
    pub forced_safe: bool,
    deadline: Option<Instant>,
    confirm: Option<String>,
    feedback: Option<Result<String, &'static str>>,
    runtime: Runtime,
}
impl Host {
    pub(super) fn new(settings: &Extensions) -> Self {
        let mut host = Self::default();
        host.reload(settings);
        host
    }
    fn installed(&mut self, manifest: Manifest) {
        // A new package starts disabled. Rebuilding the host would also stop unrelated timers.
        self.query.clone_from(&manifest.id);
        self.category.clear();
        self.feedback = Some(Ok(format!(
            "Installed {}. Enable it when you’re ready.",
            manifest.name
        )));
        self.entries.push(manifest);
    }
    pub(super) fn reload(&mut self, settings: &Extensions) {
        self.confirm = None;
        self.runtime = Runtime::default();
        self.entries.clear();
        self.diagnostics.clear();
        self.deadline = None;
        for raw in BUILTINS {
            match Manifest::parse(raw, true) {
                Ok(m) => self.entries.push(m),
                Err(e) => self.diagnostics.push(e.into()),
            }
        }
        for (id, raw) in &settings.local {
            match Manifest::parse(raw, false) {
                Ok(m) if &m.id == id => self.entries.push(m),
                _ => self.diagnostics.push(format!(
                    "{} · invalid saved manifest",
                    id.chars().take(64).collect::<String>()
                )),
            }
        }
    }
    fn reload_one(&mut self, settings: &Extensions, id: &str) -> Result<(), &'static str> {
        self.runtime.revoke(id);
        let current = self
            .entries
            .iter()
            .position(|m| m.id == id)
            .ok_or("Provider unavailable")?;
        if self.active(settings, Timer).is_some_and(|m| m.id == id) {
            self.deadline = None;
        }
        let raw = if id.starts_with("viro.") {
            BUILTINS
                .iter()
                .copied()
                .find(|raw| Manifest::parse(raw, true).is_ok_and(|m| m.id == id))
        } else {
            settings.local.get(id).map(String::as_str)
        };
        let Some(parsed) = raw
            .and_then(|s| Manifest::parse(s, id.starts_with("viro.")).ok())
            .filter(|m| m.id == id)
        else {
            self.entries.remove(current);
            self.diagnostics.push(format!("{id} · reload failed"));
            return Err("Provider failed validation and was unloaded");
        };
        self.entries[current] = parsed;
        Ok(())
    }
    pub(super) fn packages<'a>(&'a self, s: &'a Extensions) -> impl Iterator<Item = &'a Manifest> {
        self.entries.iter().filter(move |m| {
            !s.safe
                && !self.forced_safe
                && !s.disabled.contains(&m.id)
                && s.local.contains_key(&m.id)
        })
    }
    pub(super) fn active(&self, settings: &Extensions, k: Contribution) -> Option<&Manifest> {
        self.entries.iter().find(|m| {
            matches!(m.contributes,Contract::Exclusive(c) if c==k)
                && settings.enabled(&m.id, self.forced_safe)
        })
    }
    pub(super) fn tick(&mut self, ctx: &Context) -> bool {
        if self.deadline.is_some_and(|d| d <= Instant::now()) {
            self.deadline = None;
            return true;
        }
        if let Some(d) = self.deadline {
            let left = d.saturating_duration_since(Instant::now());
            TopBottomPanel::bottom("focus session")
                .frame(bottom_bar_frame())
                .show(ctx, |ui| {
                    bottom_bar_fill(ui);
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            tokens().accent,
                            format!(
                                "Focus   {:02}:{:02}",
                                left.as_secs() / 60,
                                left.as_secs() % 60
                            ),
                        );
                        if ui_button_sized(ui, "End session", ButtonVariant::Ghost, CONTROL_SM)
                            .clicked()
                        {
                            self.deadline = None;
                        }
                    });
                });
            ctx.request_repaint_after(left.min(Duration::from_secs(1)));
        }
        false
    }
}
impl App {
    pub(super) fn enabled(&self, k: Contribution) -> bool {
        self.platform.host.active(&self.ws.extensions, k).is_some()
    }
    pub(super) fn reading_speed(&self) -> usize {
        self.platform
            .host
            .active(&self.ws.extensions, Words)
            .and_then(|m| self.ws.extensions.private.get(&m.id))
            .map_or(220, |o| usize::from(o.wpm))
    }
    pub(super) fn welcome(&self) -> &str {
        self.platform
            .host
            .active(&self.ws.extensions, Welcome)
            .and_then(|m| self.ws.extensions.private.get(&m.id))
            .map_or("What would you like to explore today?", |o| {
                o.message.as_str()
            })
    }
    pub(super) fn timer(&mut self) {
        let host = &mut self.platform.host;
        if host.deadline.take().is_some() {
            return;
        }
        if let Some(m) = host.active(&self.ws.extensions, Timer) {
            let minutes = self
                .ws
                .extensions
                .private
                .get(&m.id)
                .map_or(25, |o| o.minutes);
            host.deadline = Some(Instant::now() + Duration::from_secs(u64::from(minutes) * 60));
        }
    }
    pub(super) fn extensions_view(&mut self, ui: &mut Ui) {
        let pad = if ui.available_width() < 620. { 14 } else { 24 };
        egui_frame(tokens().bg, pad).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width().min(920.), ui.available_height()),
                    Layout::top_down(Align::Min),
                    |ui| {
                        self.extension_page(ui);
                    },
                );
            });
        });
    }
    fn extension_page(&mut self, ui: &mut Ui) {
        let community = self.lua.community;
        ScrollArea::vertical()
            .id_salt(("extensions", community))
            .show(ui, |ui| {
                eframe::egui::Frame::NONE
                    .inner_margin(Margin {
                        right: SPACE_MD as i8,
                        ..Margin::ZERO
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.multiply_opacity(
                            0.85 + 0.15
                                * page_entrance(ui, ui.id().with(("extensions", community))),
                        );
                        ui.spacing_mut().item_spacing.y = SPACE_MD;
                        let mut actions = |ui: &mut Ui, narrow: bool| {
                            let tabs = |ui: &mut Ui, community: &mut bool| {
                                ui_segmented(
                                    ui,
                                    "extensions-tabs",
                                    community,
                                    &[(false, "Installed"), (true, "Community")],
                                )
                            };
                            if narrow {
                                tabs(ui, &mut self.lua.community);
                            }
                            if self.platform.host.forced_safe {
                                badge(ui, "Safe startup", tokens().warning);
                            } else if ui_toggle(ui, &mut self.ws.extensions.safe, "Safe mode")
                                .on_hover_text("Disable local extensions")
                                .changed()
                            {
                                self.platform.host.reload(&self.ws.extensions);
                                self.lua.invalidate();
                                ui.ctx().request_repaint();
                            }
                            if !narrow {
                                tabs(ui, &mut self.lua.community);
                            }
                        };
                        let subtitle = Some(
                            "Built-in capabilities, local Luau plugins, and community registries",
                        );
                        if ui.available_width() < 680. {
                            ui_page_header(ui, Icon::Code, "Extensions", subtitle, |_| {});
                            ui.horizontal_wrapped(|ui| actions(ui, true));
                        } else {
                            ui_page_header(ui, Icon::Code, "Extensions", subtitle, |ui| {
                                actions(ui, false)
                            });
                        }
                        if self.ws.extensions.safe || self.platform.host.forced_safe {
                            squircle_panel(
                                ui,
                                tokens().warning.gamma_multiply(0.08),
                                Stroke::NONE,
                                radius_sm(),
                                Margin::same(10),
                                |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.colored_label(
                                tokens().warning,
                                "Safe mode is on. Local extensions and Luau plugins are paused.",
                            );
                                },
                            );
                        }
                        if self.lua.community {
                            self.community_ui(ui);
                        } else {
                            self.plugins_ui(ui);
                            self.extension_list(ui);
                        }
                    });
            });
    }
    fn extension_list(&mut self, ui: &mut Ui) {
        let conflicts = self
            .extension_rows(Slot::Command)
            .into_iter()
            .filter_map(|r| r.conflict.map(|key| (r.id, key)))
            .collect::<Vec<_>>();
        let settings = &mut self.ws.extensions;
        let host = &mut self.platform.host;
        let mut error = None;
        let mut reload = false;
        let mut provider = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Built-in & Local Providers").font(semibold(16.)));
            badge(ui, "API 1 + 2", tokens().muted);
        });
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2((width - 470.).clamp(160., 260.).min(width), CONTROL_MD),
                Layout::top_down(Align::Min),
                |ui| {
                    field(
                        ui,
                        &mut host.query,
                        "Find extensions…",
                        ui.make_persistent_id("extension-filter"),
                    )
                },
            );
            let mut choice = None;
            ui_select_menu(
                ui,
                "category",
                if host.category.is_empty() {
                    "All categories"
                } else {
                    &host.category
                },
                150.,
                |ui| {
                    if ui_menu_item(
                        ui,
                        None,
                        "All categories",
                        "",
                        host.category.is_empty(),
                        true,
                    )
                    .clicked()
                    {
                        choice = Some(String::new());
                        ui.close();
                    }
                    for name in host
                        .entries
                        .iter()
                        .map(|m| m.category.as_str())
                        .collect::<BTreeSet<_>>()
                    {
                        if ui_menu_item(ui, None, name, "", name == host.category, true).clicked() {
                            choice = Some(name.to_owned());
                            ui.close();
                        }
                    }
                },
            );
            if let Some(name) = choice {
                host.category = name;
            }
            if (!host.query.is_empty() || !host.category.is_empty())
                && ui_button(ui, "Clear filters", ButtonVariant::Ghost).clicked()
            {
                host.query.clear();
                host.category.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Refresh, "Reload all").clicked() {
                    reload = true;
                }
                if ui_icon_text_button(ui, Icon::Plus, "Install JSON…", ButtonVariant::Secondary)
                    .clicked()
                {
                    if let Some(file) = rfd::FileDialog::new()
                        .add_filter("Manifest", &["json"])
                        .pick_file()
                    {
                        match super::platform::read_text(&file, 16384)
                            .and_then(|s| settings.install(s))
                        {
                            Ok(manifest) => host.installed(manifest),
                            Err(e) => error = Some(e),
                        }
                    }
                }
            });
        });
        if let Some(message) = &host.feedback {
            let dismiss = ui
                .horizontal_wrapped(|ui| {
                    match message {
                        Ok(message) => ui.label(message),
                        Err(reason) => ui.colored_label(tokens().error, *reason),
                    };
                    icon_button(ui, Icon::Close, "Dismiss message").clicked()
                })
                .inner;
            if dismiss {
                host.feedback = None;
            }
        }
        for diag in &host.diagnostics {
            ui.colored_label(tokens().error, diag);
        }
        for id in settings
            .local
            .keys()
            .filter(|id| !host.entries.iter().any(|m| m.id == **id))
            .cloned()
            .collect::<Vec<_>>()
        {
            if ui_button(
                ui,
                &format!("Remove invalid copy · {id}"),
                ButtonVariant::Danger,
            )
            .clicked()
            {
                settings.remove(&id);
                reload = true;
            }
        }
        let q = host.query.to_lowercase();
        let mut visible = 0;
        for m in &host.entries {
            if (!host.category.is_empty() && host.category != m.category)
                || (!q.is_empty()
                    && ![&m.name, &m.description, &m.author, &m.id]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&q)))
            {
                continue;
            }
            visible += 1;
            let local = settings.local.contains_key(&m.id);
            let blocked = local && (settings.safe || host.forced_safe);
            let active = settings.enabled(&m.id, host.forced_safe);
            ui.push_id(&m.id, |ui| {
                ui_card(ui, 14., |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 5.;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(&m.name)
                                .font(semibold(15.))
                                .color(tokens().text),
                        );
                        badge(
                            ui,
                            if local { "Local" } else { "Built in" },
                            if local {
                                tokens().warning
                            } else {
                                tokens().muted
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let help = if matches!(m.contributes, Contract::Many(_)) {
                                "Adds independent entries alongside other providers."
                            } else {
                                "One provider per feature. Enabling replaces its current provider."
                            };
                            let mut enabled = active;
                            if ui
                                .add_enabled_ui(!blocked, |ui| ui_toggle(ui, &mut enabled, ""))
                                .inner
                                .on_disabled_hover_text("Local providers are disabled in safe mode")
                                .on_hover_text(help)
                                .changed()
                            {
                                settings.toggle(m, &host.entries, active);
                                host.runtime.revoke(&m.id);
                                if matches!(m.contributes, Contract::Exclusive(Timer)) {
                                    host.deadline = None;
                                }
                            }
                            if blocked {
                                badge(ui, "Safe mode", tokens().warning);
                            }
                        });
                    });
                    ui.label(
                        RichText::new(&m.description)
                            .size(13.)
                            .color(tokens().secondary),
                    );
                    for (id, key) in &conflicts {
                        if id.split_once(':').is_some_and(|(p, _)| p == m.id) {
                            ui.colored_label(
                                tokens().warning,
                                format!("{id} · {key} already assigned · palette only"),
                            );
                        }
                    }
                    ui.label(
                        RichText::new(format!("{} · {} · v{}", m.category, m.author, m.version))
                            .size(11.5)
                            .color(tokens().muted),
                    );
                    ui_collapsible(
                        ui,
                        "provider-settings",
                        "Permissions and settings",
                        false,
                        |ui| {
                            ui.label(format!("{}   ·   API {} compatible", m.id, m.api_version));
                            if !m.permissions.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("Permissions");
                                    for permission in &m.permissions {
                                        badge(ui, permission, tokens().muted);
                                    }
                                });
                            }
                            if let Contract::Many(entries) = &m.contributes {
                                for entry in entries {
                                    ui.small(entry.description(&m.id));
                                }
                                ui.label("Private label prefix");
                                let message =
                                    &mut settings.private.entry(m.id.clone()).or_default().message;
                                if ui_text_input(
                                    ui,
                                    message,
                                    "Label prefix",
                                    Some(ui.available_width().min(320.)),
                                )
                                .changed()
                                {
                                    *message = message.chars().take(80).collect();
                                }
                            }
                            if let Contract::Exclusive(k) = m.contributes {
                                match k {
                                    Timer => ui_setting_row(
                                        ui,
                                        "Focus duration",
                                        "",
                                        false,
                                        &mut false,
                                        |ui| {
                                            let minutes = &mut settings
                                                .private
                                                .entry(m.id.clone())
                                                .or_default()
                                                .minutes;
                                            let mut n = *minutes as u8;
                                            if ui_slider_u8(ui, &mut n, 1..=120, " min").changed() {
                                                *minutes = n.into();
                                            }
                                        },
                                    ),
                                    Words => ui_setting_row(
                                        ui,
                                        "Reading speed",
                                        "",
                                        false,
                                        &mut false,
                                        |ui| {
                                            let wpm = &mut settings
                                                .private
                                                .entry(m.id.clone())
                                                .or_default()
                                                .wpm;
                                            let mut n = usize::from(*wpm);
                                            if ui_slider_usize(ui, &mut n, 80..=600, " wpm")
                                                .changed()
                                            {
                                                *wpm = n as u16;
                                            }
                                        },
                                    ),
                                    Welcome => ui_setting_row(
                                        ui,
                                        "Greeting message",
                                        "",
                                        false,
                                        &mut false,
                                        |ui| {
                                            let message = &mut settings
                                                .private
                                                .entry(m.id.clone())
                                                .or_default()
                                                .message;
                                            if ui_text_input(
                                                ui,
                                                message,
                                                "Welcome message",
                                                Some(ui.available_width().min(360.)),
                                            )
                                            .changed()
                                            {
                                                *message = message.chars().take(160).collect();
                                            }
                                        },
                                    ),
                                    _ => {}
                                }
                            }
                            ui.horizontal_wrapped(|ui| {
                                if ui_button(ui,"Reload",ButtonVariant::Secondary)
                                .on_hover_text(
                                    "Recheck the installed manifest and clear its running session",
                                )
                                .clicked()
                            {
                                provider = Some(m.id.clone());
                            }
                                if settings.private.contains_key(&m.id)
                                    && ui_button(ui, "Reset preferences", ButtonVariant::Secondary)
                                        .clicked()
                                {
                                    settings.private.remove(&m.id);
                                    if matches!(m.contributes, Contract::Many(_)) {
                                        settings
                                            .private
                                            .entry(m.id.clone())
                                            .or_default()
                                            .message
                                            .clear();
                                    }
                                }
                                if local {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let confirming = host.confirm.as_ref() == Some(&m.id);
                                        if ui_button(
                                            ui,
                                            if host.confirm.as_ref() == Some(&m.id) {
                                                "Confirm uninstall"
                                            } else {
                                                "Uninstall"
                                            },
                                            ButtonVariant::Danger,
                                        )
                                        .clicked()
                                        {
                                            if host.confirm.as_ref() == Some(&m.id) {
                                                settings.remove(&m.id);
                                                host.confirm = None;
                                                reload = true;
                                            } else {
                                                host.confirm = Some(m.id.clone())
                                            }
                                        }
                                        if confirming
                                            && ui_button(ui, "Cancel", ButtonVariant::Ghost)
                                                .clicked()
                                        {
                                            host.confirm = None;
                                        }
                                    });
                                }
                            });
                        },
                    );
                });
            });
        }
        if visible == 0 {
            ui_empty_state(
                ui,
                Icon::Filter,
                "No matching extensions",
                "Try a different name or category.",
                |ui| {
                    if ui_button(ui, "Clear filters", ButtonVariant::Secondary).clicked() {
                        host.query.clear();
                        host.category.clear();
                    }
                },
            );
        }
        if reload {
            host.reload(settings);
        } else if let Some(id) = provider {
            match host.reload_one(settings, &id) {
                Ok(()) => self.platform.notify("Provider reloaded", false),
                Err(reason) => error = Some(reason),
            }
        }
        if let Some(e) = error {
            self.platform.host.feedback = Some(Err(e));
            self.platform.notify(e, true)
        }
    }
}
