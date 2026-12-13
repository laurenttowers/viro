//! Bounded desktop I/O and transient feedback, scoped to one vault session.
use super::*;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};
pub(super) fn read_text(file: &Path, limit: u64) -> Result<String, &'static str> {
    if !file.is_file() {
        return Err("Select a regular file");
    }
    let mut raw = String::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(limit + 1).read_to_string(&mut raw))
        .map_err(|_| "Cannot read UTF-8 file")?;
    if raw.len() as u64 > limit {
        return Err("File exceeds the size limit");
    }
    Ok(raw)
}

#[test]
fn toast_is_bounded_and_muting_hides_it() {
    let ctx = Context::default();
    let mut app = App::new(Default::default(), &ctx);
    app.platform.notify("Done", false);
    app.platform.warning(&"é".repeat(350));
    let (msg, severity) = app.platform.toast.as_ref().unwrap();
    assert_eq!(msg.chars().count(), 320);
    assert_eq!(severity.name(), "Warning");
    app.platform.notify("Retry", true);
    assert_eq!(app.platform.toast.as_ref().unwrap().1.name(), "Error");
    app.ws.dnd = true;
    let draw = |app: &mut App| {
        ctx.run(Default::default(), |ctx| {
            app.platform.overlays(ctx, &app.ws)
        })
        .shapes
        .len()
    };
    let muted = draw(&mut app);
    app.ws.dnd = false;
    draw(&mut app);
    assert!(draw(&mut app) > muted);
}
pub(super) fn read_json<T: DeserializeOwned>(file: &Path, limit: u64) -> Result<T, &'static str> {
    serde_json::from_str(&read_text(file, limit)?).map_err(|_| "Invalid JSON document")
}
#[derive(Clone, Copy, PartialEq)]
enum Severity {
    Info,
    Warning,
    Error,
}
impl Severity {
    fn color(self) -> Color32 {
        match self {
            Self::Info => tokens().accent,
            Self::Warning => tokens().warning,
            Self::Error => tokens().error,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}
pub(super) struct Platform {
    pub close_failed: bool,
    pub rebuilding: bool,
    pub confirm_reload: bool,
    pub backup_error: String,
    pub readers: [Option<(dock::TabId, reader::Reader)>; 8],
    pub catalog: catalog::Editor,
    pub profile: cache::Profile,
    pub pending_profile: Option<cache::Profile>,
    pub profile_name: String,
    pub theme: theme::ThemeState,
    pub host: extensions::Host,
    pub filter: String,
    pub refine: search::Refinement,
    pub bookmarks_only: bool,
    pub keys_filter: String,
    pub recording: Option<Action>,
    pub key_error: String,
    toast: Option<(String, Severity)>,
    until: Option<Instant>,
    pub exporting: Option<search::Job<Option<String>>>,
    pub insights: dashboard::Insights,
}
impl Platform {
    pub fn new(settings: &extensions::Extensions, profile: cache::Profile, safe: bool) -> Self {
        let mut host = extensions::Host::new(settings);
        host.forced_safe = safe;
        Self {
            close_failed: false,
            rebuilding: false,
            confirm_reload: false,
            backup_error: String::new(),
            readers: Default::default(),
            catalog: Default::default(),
            profile,
            pending_profile: None,
            profile_name: String::new(),
            theme: Default::default(),
            host,
            filter: String::new(),
            refine: Default::default(),
            bookmarks_only: false,
            keys_filter: String::new(),
            recording: None,
            key_error: String::new(),
            toast: None,
            until: None,
            exporting: None,
            insights: Default::default(),
        }
    }
    pub fn notify(&mut self, msg: &str, error: bool) {
        self.publish(
            msg,
            if error {
                Severity::Error
            } else {
                Severity::Info
            },
        );
    }
    pub fn warning(&mut self, msg: &str) {
        self.publish(msg, Severity::Warning)
    }
    fn publish(&mut self, msg: &str, severity: Severity) {
        self.toast = Some((msg.chars().take(320).collect(), severity));
        self.until = Some(Instant::now() + Duration::from_secs(5));
    }
    pub fn export(&mut self, root: &Path, kind: &str, data: &impl Serialize) {
        let result = (|| -> std::io::Result<_> {
            let dir = cache::directory(root)?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let name = format!("viro-{kind}-{stamp}.json");
            let bytes = serde_json::to_vec_pretty(data)?;
            let mut out = std::fs::File::create_new(dir.join(&name))?;
            out.write_all(&bytes)?;
            out.sync_all()?;
            Ok(name)
        })();
        match result {
            Ok(name) => self.notify(&format!("Saved {name} · Settings → Vault"), false),
            Err(_) => self.notify("Export failed. Check storage access.", true),
        }
    }
    pub fn overlays(&mut self, ctx: &Context, w: &Workspace) {
        let now = Instant::now();
        if let Some(until) = self.until.filter(|&u| u > now && !w.dnd) {
            ctx.request_repaint_after(until - now);
            if let Some((msg, error)) = &self.toast {
                Area::new("notification".into())
                    .anchor(Align2::RIGHT_BOTTOM, [-18., -18.])
                    .order(Order::Foreground)
                    .show(ctx, |ui| {
                        surface(tokens().elevated, 12).show(ui, |ui| {
                            ui.set_max_width(320.);
                            ui.colored_label(
                                error.color(),
                                format!("{}   ·   {msg}", error.name()),
                            );
                            if ui.small_button("Dismiss").clicked() {
                                self.until = None;
                            }
                        });
                    });
            }
        }
        if self.exporting.is_some() {
            TopBottomPanel::bottom("export-job").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Exporting records…");
                    if ui.button("Cancel").clicked() {
                        self.exporting = None;
                        self.warning("Export canceled");
                    }
                });
            });
        }
    }
}
