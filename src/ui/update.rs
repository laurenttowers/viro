//! Self-update from the GitHub Releases of laurenttowers/viro.
//!
//! Checks are off until the user turns them on; then a check reads the latest
//! release on a schedule or on request. Installing downloads `SHA256SUMS.txt`
//! and its Ed25519 signature `SHA256SUMS.txt.sig`, verifies the signature
//! against the key built into this binary (which also binds the release
//! version), then downloads `viro.exe` (and `viro-mcp.exe` when one sits
//! beside it) and checks each against the signed sums. It renames the running
//! binaries to `*.old` and moves the new ones into place, rolling every file
//! back if any step fails. Windows allows renaming a running executable, so
//! the swap needs no helper process.
use super::*;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    ffi::OsString,
    io::{Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

const MAIN_KEY: &str = "bbdc3468e7c2541df50a136b5184b635309110d5d3efa0aea4717bb9cc0b84c6";
const REPO: &str = "laurenttowers/viro";
const DAY: u64 = 24 * 60 * 60;
/// Retry a failed automatic check after an hour rather than a day.
const RETRY: u64 = 60 * 60;
const SUMS: &str = "SHA256SUMS.txt";
const SIG: &str = "SHA256SUMS.txt.sig";
/// The Ed25519 public key that signs releases (see docs/RELEASING.md).
const RELEASE_KEY: &str = "586f0a9645246beb4680353d10d46b68c5fdfe94f9a03fd9dbf7442169339c25";
const MAIN: &str = "viro.exe";
const MCP: &str = "viro-mcp.exe";
const EXE_LIMIT: u64 = 256 << 20;
const TEXT_LIMIT: u64 = 1 << 20;
type Res<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// The executable and arguments to launch once the window has closed, set by "Restart now".
pub(crate) static RESTART: Mutex<Option<(PathBuf, Vec<OsString>)>> = Mutex::new(None);

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    /// Off until the user agrees: Viro makes no network request on its own.
    auto: bool,
    // Legacy users consented to checks only.
    background: Option<bool>,
    /// Whether the user has answered the first-run question.
    asked: bool,
    checked: u64,
    skip: Option<String>,
}
#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}
#[derive(Deserialize)]
struct Latest {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}
#[derive(Clone)]
struct Release {
    version: Version,
    assets: Vec<Asset>,
}
impl Release {
    fn asset(&self, name: &str) -> Res<&Asset> {
        self.assets
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| format!("release has no {name}").into())
    }
}
#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Installing(Version, Arc<Cancel>),
    Ready(Version, PathBuf),
    Failed(String),
}
enum Reply {
    Checked(std::result::Result<Option<Release>, String>),
    Installed(Version, std::result::Result<PathBuf, String>),
}
/// Cancellation that cannot race the binary swap: once the worker commits,
/// cancelling fails, and once cancelled, committing fails.
#[derive(Default)]
pub(crate) struct Cancel(AtomicU8);
const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTED: u8 = 2;
impl Cancel {
    pub(crate) fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) == CANCELLED
    }
    /// Returns false once the worker has started replacing files.
    pub(crate) fn cancel(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || self.cancelled()
    }
    /// Returns false if the job was cancelled first.
    pub(crate) fn commit(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, COMMITTED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    pub(crate) fn committed(&self) -> bool {
        self.0.load(Ordering::Acquire) == COMMITTED
    }
}
struct Job {
    rx: mpsc::Receiver<Reply>,
    cancel: Arc<Cancel>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
#[derive(Default)]
pub(crate) struct Updater {
    settings: Settings,
    state: State,
    job: Option<Job>,
    /// Whether the bottom bar shows the current state.
    shown: bool,
    manual: bool,
    /// Whether to show the first-run question (never in tests).
    prompt: bool,
    /// Restart as soon as the install finishes ("Update and restart").
    restart_when_ready: bool,
    /// Re-issue close once a committed install finishes.
    close_again: bool,
    /// When the last automatic check started, successful or not.
    attempted: u64,
    /// Arguments that reopen the current vault and profile after a restart.
    relaunch: Vec<OsString>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn current() -> Version {
    let mut v = Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version is semver");
    if let Some(build) = option_env!("VIRO_MAIN_BUILD") {
        v.build = semver::BuildMetadata::new(build).expect("invalid CI build number");
    }
    v
}
/// A Cargo build under `target/` is updated with git and cargo, not replaced.
fn cargo_build() -> bool {
    cfg!(debug_assertions)
        || std::env::current_exe().is_ok_and(|exe| {
            exe.ancestors()
                .skip(1)
                .take(3)
                .any(|p| p.file_name().is_some_and(|n| n == "target"))
        })
}
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    path.with_file_name(name)
}
fn read_settings(path: &Path) -> std::io::Result<Settings> {
    match std::fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e),
    }
}
fn update_settings_at(path: &Path, edit: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
    let (_lock, path) = cache::acquire_wait(path.to_path_buf(), Duration::from_secs(2))?;
    let mut current = read_settings(&path)?;
    edit(&mut current);
    let bytes = serde_json::to_vec_pretty(&current)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    cache::replace(&path, |w| w.write_all(&bytes))?;
    Ok(current)
}
impl Settings {
    fn interval(&self) -> u64 {
        if self.background == Some(true) {
            RETRY
        } else {
            DAY
        }
    }
    fn permits(&self, version: &Version) -> bool {
        self.asked
            && self.auto
            && self.background == Some(true)
            && self.skip.as_deref() != Some(&version.to_string())
    }
}
fn still_allowed(version: &Version) -> bool {
    cache::updates()
        .and_then(|p| read_settings(&p).ok())
        .is_some_and(|s| s.permits(version))
}
/// Re-reads durable update consent before starting an automatic check.
/// Fails closed on any read or parse error so an opt-out is never bypassed.
fn should_auto_check_at(path: &Path, now: u64, in_memory: &mut Settings) -> bool {
    let Ok(stored) = read_settings(path) else {
        return false;
    };
    *in_memory = stored;
    in_memory.auto
        && in_memory.asked
        && now.saturating_sub(in_memory.checked) >= in_memory.interval()
}
impl Updater {
    pub fn start(ctx: &Context) -> Self {
        let settings = cache::updates()
            .and_then(|p| read_settings(&p).ok())
            .unwrap_or_default();
        let mut this = Self {
            prompt: !cargo_build(),
            settings,
            ..Default::default()
        };
        // Reconcile any interrupted install and clean up verified `.old`
        // backups only while holding the OS updater lock.
        if let Ok(exe) = std::env::current_exe() {
            let _ = recover_and_cleanup(&exe);
        }
        this.check_if_due(ctx);
        this
    }
    pub fn is_committing(&self) -> bool {
        self.job.is_some()
            && matches!(&self.state, State::Installing(_, cancel) if cancel.committed())
    }
    pub fn tick(&mut self, ctx: &Context) {
        self.poll(ctx);
        if self.close_again && !self.is_committing() {
            self.close_again = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    pub fn ready_to_close(&mut self, ctx: &Context) -> bool {
        self.poll(ctx);
        if self.is_committing() {
            self.close_again = true;
            ctx.request_repaint_after(Duration::from_millis(20));
            return false;
        }
        true
    }
    /// Sets the arguments a restart passes to the new binary, so it reopens
    /// the space and profile shown now rather than the ones Viro started with.
    pub fn relaunch_with(&mut self, root: &Path, profile: &str, safe: bool) {
        let mut args: Vec<OsString> = vec!["--space".into(), root.as_os_str().to_owned()];
        args.extend(["--profile".into(), profile.into()]);
        if safe {
            args.push("--safe-mode".into());
        }
        self.relaunch = args;
    }
    /// Schedule the next check without polling while idle.
    fn check_if_due(&mut self, ctx: &Context) {
        let now = now();
        if self.settings.auto
            && self.settings.asked
            && !cargo_build()
            && !self.busy()
            && self.job.is_none()
            && !matches!(self.state, State::Ready(..))
        {
            let due = self
                .settings
                .checked
                .saturating_add(self.settings.interval())
                .max(self.attempted.saturating_add(RETRY));
            if now < due {
                ctx.request_repaint_after(Duration::from_secs((due - now).min(DAY)));
                return;
            }
            self.attempted = now;
            let Some(path) = cache::updates() else {
                return;
            };
            if !should_auto_check_at(&path, now, &mut self.settings) {
                return;
            }
            self.check(ctx, false);
        }
    }
    fn update_settings(&mut self, edit: impl FnOnce(&mut Settings)) {
        if let Some(path) = cache::updates() {
            if let Ok(merged) = update_settings_at(&path, edit) {
                self.settings = merged;
            }
        } else {
            edit(&mut self.settings);
        }
    }
    fn busy(&self) -> bool {
        matches!(self.state, State::Checking | State::Installing(..))
    }
    fn spawn(
        &mut self,
        ctx: &Context,
        cancel: Arc<Cancel>,
        work: impl FnOnce(&Cancel) -> Reply + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let token = cancel.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("viro-self-update".into())
            .spawn(move || {
                let _ = tx.send(work(&token));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.job = Some(Job { rx, cancel }),
            Err(e) => self.state = State::Failed(e.to_string()),
        }
    }
    fn check(&mut self, ctx: &Context, manual: bool) {
        if self.busy() {
            return;
        }
        self.manual = manual;
        self.state = State::Checking;
        self.shown = false;
        self.spawn(ctx, Default::default(), |cancel| {
            Reply::Checked(latest(cancel).map_err(|e| e.to_string()))
        });
    }
    fn install(&mut self, ctx: &Context, automatic: bool) {
        let State::Available(release) = std::mem::take(&mut self.state) else {
            return;
        };
        let version = release.version.clone();
        let cancel = Arc::<Cancel>::default();
        self.state = State::Installing(version.clone(), cancel.clone());
        self.shown = true;
        self.restart_when_ready = !automatic;
        self.spawn(ctx, cancel, move |cancel| {
            Reply::Installed(
                version,
                install(&release, cancel, automatic).map_err(|e| e.to_string()),
            )
        });
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        let reply = match job.rx.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Reply::Checked(Err("update worker stopped".into()))
            }
        };
        self.job = None;
        match reply {
            Reply::Checked(Ok(Some(release))) => {
                let checked_at = now();
                self.update_settings(|s| s.checked = s.checked.max(checked_at));
                let skipped = self.settings.skip.as_deref() == Some(&release.version.to_string());
                self.shown = !cargo_build() && (self.manual || !skipped);
                let background =
                    !self.manual && !cargo_build() && !skipped && still_allowed(&release.version);
                self.state = State::Available(release);
                if background {
                    self.install(ctx, true);
                }
            }
            Reply::Checked(Ok(None)) => {
                let checked_at = now();
                self.update_settings(|s| s.checked = s.checked.max(checked_at));
                self.state = State::Current;
            }
            Reply::Checked(Err(e)) => {
                self.shown = false;
                self.state = State::Failed(e)
            }
            Reply::Installed(v, Ok(exe)) => {
                self.shown = true;
                if std::mem::take(&mut self.restart_when_ready) {
                    self.close_again = false;
                    self.restart(ctx, &exe);
                }
                self.state = State::Ready(v, exe)
            }
            Reply::Installed(_, Err(e)) => {
                self.restart_when_ready = false;
                self.shown = true;
                self.state = State::Failed(e)
            }
        }
    }
    fn restart(&self, ctx: &Context, exe: &Path) {
        *RESTART.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((exe.to_owned(), self.relaunch.clone()));
        // Closing goes through `close_requested`, so the workspace is saved first.
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    fn answer(&mut self, ctx: &Context, auto: bool, background: bool) {
        self.prompt = false;
        self.update_settings(|s| {
            s.asked = true;
            s.auto = auto;
            s.background = Some(auto && background);
        });
        self.check_if_due(ctx);
    }
    /// The bottom bar for the first-run question and for an available,
    /// installing or installed update.
    pub fn bar(&mut self, ctx: &Context) {
        self.poll(ctx);
        self.check_if_due(ctx);
        if self.prompt
            && (!self.settings.asked || (self.settings.auto && self.settings.background.is_none()))
        {
            TopBottomPanel::bottom("self-update")
                .frame(bottom_bar_frame())
                .show(ctx, |ui| {
                    bottom_bar_fill(ui);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Install signed Viro updates automatically?");
                        ui.weak(format!(
                            "Hourly checks on GitHub for {REPO}. Updates take effect next launch. No notes are sent."
                        ));
                        if ui_button(ui, "Turn on", ButtonVariant::Primary).clicked() {
                            self.answer(ctx, true, true);
                        }
                        if ui_button(ui, "Check only", ButtonVariant::Secondary).clicked() {
                            self.answer(ctx, true, false);
                        }
                        if ui_button(ui, "Off", ButtonVariant::Ghost).clicked() {
                            self.answer(ctx, false, false);
                        }
                    });
                });
            platform::remember_bottom_inset(ctx);
            return;
        }
        if !self.shown {
            return;
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        TopBottomPanel::bottom("self-update")
            .frame(bottom_bar_frame())
            .show(ctx, |ui| {
                bottom_bar_fill(ui);
                ui.horizontal_wrapped(|ui| match &self.state {
                    State::Available(r) => {
                        let v = r.version.to_string();
                        ui.colored_label(tokens().accent, format!("Viro {v} is available."));
                        ui.label(format!("You have {}.", current()));
                        if ui_button(ui, "Update and restart", ButtonVariant::Primary).clicked() {
                            self.install(ctx, false);
                        }
                        if ui_button(ui, "Skip this version", ButtonVariant::Ghost).clicked() {
                            let skip = v;
                            self.update_settings(|s| s.skip = Some(skip));
                            self.shown = false;
                        }
                        if ui_button(ui, "Later", ButtonVariant::Ghost).clicked() {
                            self.shown = false;
                        }
                    }
                    State::Installing(v, cancel) => {
                        ui.spinner();
                        ui.label(format!("Downloading Viro {v}…"));
                        // Once files are being replaced, the install runs to the end.
                        if cancel.0.load(Ordering::Acquire) != COMMITTED
                            && ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked()
                            && cancel.cancel()
                        {
                            self.job = None;
                            self.shown = false;
                            self.restart_when_ready = false;
                            self.state = State::Idle;
                        }
                    }
                    State::Ready(v, exe) => {
                        ui.colored_label(
                            tokens().accent,
                            format!("Viro {v} is installed. Restart to use it."),
                        );
                        if ui_button(ui, "Restart now", ButtonVariant::Primary).clicked() {
                            self.restart(ctx, exe);
                        }
                        if ui_button(ui, "Later", ButtonVariant::Ghost).clicked() {
                            self.shown = false;
                        }
                    }
                    State::Failed(e) => {
                        ui.colored_label(tokens().warning, format!("Update failed · {e}"));
                        if ui_button(ui, "Dismiss", ButtonVariant::Ghost).clicked() {
                            self.shown = false;
                        }
                    }
                    _ => self.shown = false,
                });
            });
        platform::remember_bottom_inset(ctx);
    }
    /// The Updates section of Settings → Space.
    pub fn settings_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        ui_section_card(
            ui,
            "Updates",
            None,
            |_| {},
            |ui| {
                ui_setting_row(
                    ui,
                    "Check for updates automatically",
                    "",
                    false,
                    &mut false,
                    |ui| {
                        if ui_toggle(ui, &mut self.settings.auto, "")
                            .on_hover_text(format!(
                                "Viro checks GitHub for {REPO} daily, or hourly with automatic installation. No notes are sent."
                            ))
                            .changed()
                        {
                            let auto = self.settings.auto;
                            self.prompt = false;
                            self.update_settings(|s| {
                                s.asked = true;
                                s.auto = auto;
                                if !auto || s.background.is_none() {
                                    s.background = Some(false);
                                }
                            });
                            self.check_if_due(&ctx);
                        }
                    },
                );
                let cargo = cargo_build();
                if !cargo && self.settings.auto {
                    let mut enabled = self.settings.background == Some(true);
                    ui_setting_row(
                        ui,
                        "Install signed updates automatically",
                        "Hourly while Viro is open. Changes apply on your next launch.",
                        false,
                        &mut false,
                        |ui| {
                            if ui_toggle(ui, &mut enabled, "").changed() {
                                self.update_settings(|s| {
                                    s.background = Some(enabled && s.auto);
                                    if enabled {
                                        s.checked = 0;
                                    }
                                });
                                self.check_if_due(&ctx);
                            }
                        },
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    match &self.state {
                        State::Idle => {
                            ui.label(format!("Viro {}", current()));
                        }
                        State::Checking => {
                            ui.spinner();
                            ui.label("Checking for updates…");
                        }
                        State::Current => {
                            ui.label(format!("Viro {} is up to date.", current()));
                        }
                        State::Available(r) => {
                            ui.colored_label(
                                tokens().accent,
                                format!("Viro {} is available.", r.version),
                            );
                        }
                        State::Installing(v, _) => {
                            ui.spinner();
                            ui.label(format!("Downloading Viro {v}…"));
                        }
                        State::Ready(v, _) => {
                            ui.label(format!("Viro {v} is installed."));
                        }
                        State::Failed(e) => {
                            ui.colored_label(
                                tokens().warning,
                                format!("Update check failed · {e}"),
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        match &self.state {
                            State::Available(_) if !cargo => {
                                if ui_button(ui, "Update and restart", ButtonVariant::Primary)
                                    .clicked()
                                {
                                    self.install(&ctx, false);
                                }
                            }
                            State::Ready(_, exe) => {
                                if ui_button(ui, "Restart now", ButtonVariant::Primary).clicked() {
                                    self.restart(&ctx, exe);
                                }
                            }
                            _ => {
                                if !self.busy()
                                    && ui_button(ui, "Check now", ButtonVariant::Secondary)
                                        .clicked()
                                {
                                    self.check(&ctx, true);
                                }
                            }
                        }
                    });
                });
                if cargo {
                    ui.small(
                        "This copy was built with Cargo. Update it with git pull and cargo build.",
                    );
                }
                if self.busy() {
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
            },
        );
    }
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "objects.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
            )
        )
}
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(600)))
        .user_agent(concat!("Viro/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}
/// GETs `raw`, following redirects only to GitHub hosts, and reads at most `limit` bytes.
fn get(agent: &ureq::Agent, cancel: &Cancel, raw: &str, limit: u64) -> Res<Vec<u8>> {
    let mut url = Url::parse(raw)?;
    for _ in 0..5 {
        if !allowed(&url) {
            return Err(format!("refusing download from {}", url.host_str().unwrap_or("?")).into());
        }
        let res = agent
            .get(url.as_str())
            .header(
                "Accept",
                "application/vnd.github+json, application/octet-stream",
            )
            .call()?;
        match res.status().as_u16() {
            200 => {
                let mut reader = res.into_body().into_reader().take(limit + 1);
                let mut out = Vec::new();
                let mut chunk = vec![0; 64 * 1024];
                loop {
                    if cancel.cancelled() {
                        return Err("cancelled".into());
                    }
                    let n = reader.read(&mut chunk)?;
                    if n == 0 {
                        break;
                    }
                    out.extend_from_slice(&chunk[..n]);
                }
                if out.len() as u64 > limit {
                    return Err("download exceeds size limit".into());
                }
                return Ok(out);
            }
            301 | 302 | 303 | 307 | 308 => {
                let location = res
                    .headers()
                    .get("location")
                    .ok_or("redirect without location")?
                    .to_str()?;
                url = url.join(location)?;
            }
            404 => return Err("no published release".into()),
            status => return Err(format!("HTTP {status}").into()),
        }
    }
    Err("too many redirects".into())
}
fn newer(raw: &[u8], have: &Version) -> Res<Option<Release>> {
    let latest: Latest = serde_json::from_slice(raw)?;
    if latest.draft || latest.prerelease {
        return Ok(None);
    }
    let version = Version::parse(latest.tag_name.trim_start_matches('v'))?;
    // Reject prerelease SemVer versions on the stable channel even if the
    // GitHub `prerelease` JSON flag was mistakenly set to false.
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Ok(None);
    }
    Ok((version > *have).then_some(Release {
        version,
        assets: latest.assets,
    }))
}
fn main_release(raw: &[u8], have: &Version) -> Res<Option<Release>> {
    #[derive(Deserialize)]
    struct Channel {
        body: String,
        assets: Vec<Asset>,
    }
    let channel: Channel = serde_json::from_slice(raw)?;
    let Some(version) = channel
        .body
        .lines()
        .find_map(|line| line.strip_prefix("<!-- viro-update:")?.strip_suffix(" -->"))
    else {
        return Ok(None);
    };
    let v = Version::parse(version)?;
    if !v.pre.is_empty()
        || v.build.as_str().split('.').count() != 2
        || !v
            .build
            .as_str()
            .split('.')
            .all(|x| x.parse::<u64>().is_ok())
    {
        return Err("Invalid main update version".into());
    }
    if v <= *have {
        return Ok(None);
    }
    let prefix = format!("main-{}-", version.replace('+', "-"));
    let mut assets = Vec::new();
    for name in [MAIN, MCP, SUMS, SIG] {
        let expected = format!("{prefix}{name}");
        let mut asset = channel
            .assets
            .iter()
            .find(|a| a.name == expected)
            .ok_or("Incomplete main update")?
            .clone();
        asset.name = name.to_owned();
        assets.push(asset);
    }
    Ok(Some(Release { version: v, assets }))
}

fn latest(cancel: &Cancel) -> Res<Option<Release>> {
    let raw = get(
        &agent(),
        cancel,
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
        TEXT_LIMIT,
    )?;
    let have = current();
    let stable = newer(&raw, &have)?;
    let channel = get(
        &agent(),
        cancel,
        &format!("https://api.github.com/repos/{REPO}/releases/tags/0.0.0-main"),
        TEXT_LIMIT,
    )
    .and_then(|data| main_release(&data, &have));
    match (stable, channel) {
        (Some(stable), Ok(Some(main))) if main.version > stable.version => Ok(Some(main)),
        (Some(stable), _) => Ok(Some(stable)),
        (None, result) => result,
    }
}
fn sums(raw: &str) -> HashMap<String, String> {
    raw.lines()
        .filter_map(|line| {
            let (hash, name) = line.trim().split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (name.to_owned(), hash.to_ascii_lowercase()))
        })
        .collect()
}
/// Downloads and verifies one binary, staging it beside `target` as `*.new`.
fn stage(
    fetch: &impl Fn(&str, u64) -> Res<Vec<u8>>,
    release: &Release,
    sums: &HashMap<String, String>,
    name: &str,
    target: &Path,
) -> Res<PathBuf> {
    let asset = release.asset(name)?;
    let expected = sums
        .get(name)
        .ok_or_else(|| format!("{SUMS} has no entry for {name}"))?;
    if let Some(digest) = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
    {
        if !digest.eq_ignore_ascii_case(expected) {
            return Err(format!("{name} digest disagrees with {SUMS}").into());
        }
    }
    if asset.size > EXE_LIMIT {
        return Err(format!("{name} is too large").into());
    }
    let bytes = fetch(&asset.browser_download_url, EXE_LIMIT)?;
    if bytes.len() as u64 != asset.size {
        return Err(format!("{name} download is incomplete").into());
    }
    if format!("{:x}", Sha256::digest(&bytes)) != *expected {
        return Err(format!("SHA-256 mismatch for {name}").into());
    }
    let staged = sibling(target, ".new");
    let mut file = std::fs::File::create(&staged).map_err(|e| {
        format!(
            "cannot write to {}: {e}",
            target.parent().unwrap_or(target).display()
        )
    })?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(staged)
}
fn hex(raw: &str) -> Option<Vec<u8>> {
    let raw = raw.trim();
    if !raw.len().is_multiple_of(2) {
        return None;
    }
    (0..raw.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(raw.get(i..i + 2)?, 16).ok())
        .collect()
}
/// The bytes a release signature covers: a fixed prefix, the version (so an
/// old release cannot be republished under a newer tag) and the sums file.
fn signed_message(version: &Version, sums: &[u8]) -> Vec<u8> {
    let mut message = format!("viro-release\n{version}\n").into_bytes();
    message.extend_from_slice(sums);
    message
}
/// Checks the release's Ed25519 signature over its version and sums file.
fn verify(key: &str, version: &Version, sums: &[u8], sig: &[u8]) -> Res<()> {
    use ring::signature::{UnparsedPublicKey, ED25519};
    let key = hex(key).ok_or("release key is not hex")?;
    let sig = std::str::from_utf8(sig)
        .ok()
        .and_then(hex)
        .ok_or_else(|| format!("{SIG} is not a hex signature"))?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&signed_message(version, sums), &sig)
        .map_err(|_| format!("{SIG} does not match Viro {version}; refusing to install").into())
}
/// Moves `staged` over `target`, keeping the replaced file as `*.old`.
fn swap(target: &Path, staged: &Path) -> Res<()> {
    let old = sibling(target, ".old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(target, &old)?;
    if let Err(e) = std::fs::rename(staged, target) {
        let _ = std::fs::rename(&old, target);
        return Err(e.into());
    }
    Ok(())
}
/// Undoes `swap`: puts `*.old` back over `target` without leaving `target`
/// missing if the restore fails.
fn unswap(target: &Path) -> std::io::Result<()> {
    let old = sibling(target, ".old");
    if !old.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("missing backup {}", old.display()),
        ));
    }
    let displaced = sibling(target, ".rollback");
    let _ = std::fs::remove_file(&displaced);
    let moved_target = if target.exists() {
        std::fs::rename(target, &displaced)?;
        true
    } else {
        false
    };
    if let Err(e) = std::fs::rename(&old, target) {
        if moved_target {
            let _ = std::fs::rename(&displaced, target);
        }
        return Err(e);
    }
    let _ = std::fs::remove_file(&displaced);
    Ok(())
}
/// Swaps every staged file into place, or none: a failure part-way restores
/// the files already swapped, and staged files never outlive the call.
#[cfg(test)]
fn commit(staged: &[(PathBuf, PathBuf)]) -> Res<()> {
    let mut done: Vec<&Path> = Vec::new();
    let mut result = Ok(());
    for (target, s) in staged {
        match swap(target, s) {
            Ok(()) => done.push(target),
            Err(e) => {
                result = Err(format!("cannot replace {}: {e}", target.display()).into());
                break;
            }
        }
    }
    if result.is_err() {
        for target in done.into_iter().rev() {
            let _ = unswap(target);
        }
    }
    for (_, s) in staged {
        let _ = std::fs::remove_file(s);
    }
    result
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct TxEntry {
    name: String,
    old_sha256: String,
    new_sha256: String,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum TxPhase {
    Swapping,
    Committed,
    RollingBack,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct TxJournal {
    version: String,
    phase: TxPhase,
    entries: Vec<TxEntry>,
}
fn journal_path(exe: &Path) -> PathBuf {
    sibling(exe, ".update-journal.json")
}
fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
fn write_journal(exe: &Path, journal: &TxJournal) -> Res<()> {
    let bytes = serde_json::to_vec_pretty(journal)?;
    cache::replace(&journal_path(exe), |out| out.write_all(&bytes))?;
    Ok(())
}
fn read_journal(exe: &Path) -> Res<Option<TxJournal>> {
    match std::fs::read(journal_path(exe)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn entry_target(exe: &Path, name: &str) -> Res<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err(format!("invalid journal entry {name:?}").into());
    }
    Ok(exe.with_file_name(name))
}
fn all_targets_match(exe: &Path, entries: &[TxEntry], want_new: bool) -> Res<bool> {
    for entry in entries {
        let target = entry_target(exe, &entry.name)?;
        let expected = if want_new {
            &entry.new_sha256
        } else {
            &entry.old_sha256
        };
        if sha256_file(&target).ok().as_deref() != Some(expected.as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}
fn try_cleanup_committed(exe: &Path, entries: &[TxEntry]) -> Res<()> {
    let mut all_backups_removed = true;
    for entry in entries {
        let target = entry_target(exe, &entry.name)?;
        let _ = std::fs::remove_file(sibling(&target, ".new"));
        let _ = std::fs::remove_file(sibling(&target, ".rollback"));
        let old = sibling(&target, ".old");
        if old.exists() && std::fs::remove_file(&old).is_err() {
            all_backups_removed = false;
        }
    }
    if all_backups_removed {
        let _ = std::fs::remove_file(journal_path(exe));
    }
    Ok(())
}
fn reconcile_under_lock(exe: &Path, _lock: &InstallLock) -> Res<()> {
    let Some(mut journal) = read_journal(exe)? else {
        for target in [exe.to_owned(), exe.with_file_name(MCP)] {
            let old = sibling(&target, ".old");
            if !old.exists() {
                continue;
            }
            if !target.exists() {
                let _ = std::fs::rename(&old, &target);
            } else if !sibling(&target, ".new").exists() {
                let _ = std::fs::remove_file(&old);
            }
        }
        return Ok(());
    };
    if journal.entries.is_empty() {
        let _ = std::fs::remove_file(journal_path(exe));
        return Ok(());
    }
    let all_new = all_targets_match(exe, &journal.entries, true)?;
    if journal.phase == TxPhase::Swapping && all_new {
        journal.phase = TxPhase::Committed;
        write_journal(exe, &journal)?;
    }
    if journal.phase == TxPhase::Committed {
        if all_new {
            return try_cleanup_committed(exe, &journal.entries);
        }
        let any_backup_or_stage = journal.entries.iter().any(|entry| {
            entry_target(exe, &entry.name).is_ok_and(|target| {
                sibling(&target, ".old").exists() || sibling(&target, ".new").exists()
            })
        });
        if !any_backup_or_stage {
            let _ = std::fs::remove_file(journal_path(exe));
        }
        return Ok(());
    }
    if journal.phase != TxPhase::RollingBack {
        journal.phase = TxPhase::RollingBack;
        let _ = write_journal(exe, &journal);
    }
    for entry in journal.entries.iter().rev() {
        let target = entry_target(exe, &entry.name)?;
        if sha256_file(&target).ok().as_deref() == Some(entry.old_sha256.as_str()) {
            continue;
        }
        let old = sibling(&target, ".old");
        if sha256_file(&old).ok().as_deref() == Some(entry.old_sha256.as_str()) {
            let _ = unswap(&target);
        }
    }
    if all_targets_match(exe, &journal.entries, false)? {
        for entry in &journal.entries {
            let target = entry_target(exe, &entry.name)?;
            let _ = std::fs::remove_file(sibling(&target, ".new"));
            let _ = std::fs::remove_file(sibling(&target, ".old"));
            let _ = std::fs::remove_file(sibling(&target, ".rollback"));
        }
        let _ = std::fs::remove_file(journal_path(exe));
        Ok(())
    } else {
        Err(
            "previous update did not finish and could not be rolled back; backups were preserved"
                .into(),
        )
    }
}
fn recover_and_cleanup(exe: &Path) -> Res<()> {
    let lock = InstallLock::take(exe)?;
    reconcile_under_lock(exe, &lock)
}
struct StagedBinary {
    name: String,
    target: PathBuf,
    staged: PathBuf,
    old_sha256: String,
    new_sha256: String,
}
fn commit_journaled(
    exe: &Path,
    version: &Version,
    staged: &[StagedBinary],
    _lock: &InstallLock,
) -> Res<()> {
    let mut journal = TxJournal {
        version: version.to_string(),
        phase: TxPhase::Swapping,
        entries: staged
            .iter()
            .map(|s| TxEntry {
                name: s.name.clone(),
                old_sha256: s.old_sha256.clone(),
                new_sha256: s.new_sha256.clone(),
            })
            .collect(),
    };
    write_journal(exe, &journal)?;
    let mut done: Vec<&Path> = Vec::new();
    let mut failure: Option<String> = None;
    for item in staged {
        match swap(&item.target, &item.staged) {
            Ok(()) => done.push(&item.target),
            Err(e) => {
                failure = Some(format!("cannot replace {}: {e}", item.target.display()));
                break;
            }
        }
    }
    if failure.is_none() && !all_targets_match(exe, &journal.entries, true)? {
        failure = Some("installed binaries failed post-swap verification".into());
    }
    if let Some(reason) = failure {
        journal.phase = TxPhase::RollingBack;
        let _ = write_journal(exe, &journal);
        for target in done.into_iter().rev() {
            let _ = unswap(target);
        }
        for item in staged {
            let _ = std::fs::remove_file(&item.staged);
        }
        if all_targets_match(exe, &journal.entries, false).unwrap_or(false) {
            for item in staged {
                let _ = std::fs::remove_file(sibling(&item.target, ".old"));
                let _ = std::fs::remove_file(sibling(&item.target, ".rollback"));
            }
            let _ = std::fs::remove_file(journal_path(exe));
            return Err(reason.into());
        }
        return Err(format!("{reason}; backups preserved for recovery").into());
    }
    journal.phase = TxPhase::Committed;
    write_journal(exe, &journal)?;
    for item in staged {
        let _ = std::fs::remove_file(&item.staged);
    }
    Ok(())
}
/// Keeps two Viro windows from installing or cleaning up into the same folder
/// at once, using an OS-managed file lock held through recovery and cleanup.
struct InstallLock {
    _file: std::fs::File,
}
impl InstallLock {
    fn take(exe: &Path) -> Res<Self> {
        let path = sibling(exe, ".update-lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| format!("cannot open update lock {}: {e}", path.display()))?;
        file.try_lock()
            .map_err(|_| "another Viro window is installing an update")?;
        Ok(Self { _file: file })
    }
}
fn install(release: &Release, cancel: &Cancel, automatic: bool) -> Res<PathBuf> {
    install_with(
        release,
        cancel,
        &std::env::current_exe()?,
        if release.version.build.is_empty() {
            RELEASE_KEY
        } else {
            MAIN_KEY
        },
        |url, limit| {
            if automatic && !still_allowed(&release.version) {
                return Err("Background installation disabled".into());
            }
            let bytes = get(&agent(), cancel, url, limit)?;
            if automatic && !still_allowed(&release.version) {
                return Err("Background installation disabled".into());
            }
            Ok(bytes)
        },
    )
}
fn install_with(
    release: &Release,
    cancel: &Cancel,
    exe: &Path,
    key: &str,
    fetch: impl Fn(&str, u64) -> Res<Vec<u8>>,
) -> Res<PathBuf> {
    if !release.version.pre.is_empty() {
        return Err(format!("refusing prerelease version {}", release.version).into());
    }
    let lock = InstallLock::take(exe)?;
    reconcile_under_lock(exe, &lock)?;
    let raw = fetch(&release.asset(SUMS)?.browser_download_url, TEXT_LIMIT)?;
    let sig = fetch(&release.asset(SIG)?.browser_download_url, TEXT_LIMIT)?;
    verify(key, &release.version, &raw, &sig)?;
    let sums = sums(std::str::from_utf8(&raw)?);
    let mcp = exe.with_file_name(MCP);
    // viro-mcp is updated only where it was installed beside viro.
    let mut wanted = Vec::new();
    if mcp.is_file() {
        wanted.push((MCP, mcp));
    }
    wanted.push((MAIN, exe.to_owned()));
    let mut staged = Vec::new();
    let mut result = Ok(());
    for (name, target) in wanted {
        match stage(&fetch, release, &sums, name, &target).and_then(|staged_path| {
            let old_sha256 = sha256_file(&target)?;
            let new_sha256 = sums
                .get(name)
                .cloned()
                .ok_or_else(|| format!("{SUMS} has no entry for {name}"))?;
            Ok(StagedBinary {
                name: name.to_owned(),
                target: target.clone(),
                staged: staged_path,
                old_sha256,
                new_sha256,
            })
        }) {
            Ok(item) => staged.push(item),
            Err(e) => {
                let _ = std::fs::remove_file(sibling(&target, ".new"));
                result = Err(e);
                break;
            }
        }
    }
    if result.is_ok() && !cancel.commit() {
        result = Err("cancelled".into());
    }
    if let Err(e) = result {
        for item in &staged {
            let _ = std::fs::remove_file(&item.staged);
        }
        return Err(e);
    }
    commit_journaled(exe, &release.version, &staged, &lock)?;
    Ok(exe.to_owned())
}

#[test]
fn only_github_https_hosts_are_followed() {
    for ok in [
        "https://api.github.com/repos/a/b/releases/latest",
        "https://github.com/a/b/releases/download/v1.0.0/viro.exe",
        "https://release-assets.githubusercontent.com/x",
    ] {
        assert!(allowed(&Url::parse(ok).unwrap()), "{ok}");
    }
    for bad in [
        "http://github.com/a",
        "https://github.com:8443/a",
        "https://user@github.com/a",
        "https://evil.example/viro.exe",
        "https://github.com.evil.example/a",
    ] {
        assert!(!allowed(&Url::parse(bad).unwrap()), "{bad}");
    }
}
#[test]
fn only_newer_stable_releases_are_offered() {
    let have = Version::parse("0.2.0").unwrap();
    let release = |tag: &str, pre: bool| {
        format!(
            r#"{{"tag_name":"{tag}","prerelease":{pre},"assets":[{{"name":"viro.exe","browser_download_url":"https://github.com/x","size":1}}]}}"#
        )
    };
    let found = newer(release("v0.3.0", false).as_bytes(), &have)
        .unwrap()
        .unwrap();
    assert_eq!(found.version, Version::parse("0.3.0").unwrap());
    assert!(found.asset(MAIN).is_ok() && found.asset(SUMS).is_err());
    assert!(newer(release("v0.2.0", false).as_bytes(), &have)
        .unwrap()
        .is_none());
    assert!(newer(release("v0.1.9", false).as_bytes(), &have)
        .unwrap()
        .is_none());
    assert!(newer(release("v0.4.0", true).as_bytes(), &have)
        .unwrap()
        .is_none());
    // Reject prerelease SemVer tags even when GitHub's prerelease flag is false.
    assert!(newer(release("v0.4.0-rc.1", false).as_bytes(), &have)
        .unwrap()
        .is_none());
    assert!(newer(release("v1.0.0-beta.2", false).as_bytes(), &have)
        .unwrap()
        .is_none());
    assert!(newer(release("latest", false).as_bytes(), &have).is_err());
}

#[test]
fn main_updates_are_complete_and_ordered_numerically() {
    let have = Version::parse("0.1.1+9.1").unwrap();
    let assets = [MAIN, MCP, SUMS, SIG].map(|name|serde_json::json!({
        "name":format!("main-0.1.1-10.1-{name}"),"browser_download_url":"https://github.com/","size":1
    }));
    let channel = |version: &str, n: usize| {
        serde_json::to_vec(&serde_json::json!({
            "body": format!("<!-- viro-update:{version} -->"), "assets":&assets[..n]
        }))
        .unwrap()
    };
    let raw = channel("0.1.1+10.1", 4);
    let release = main_release(&raw, &have).unwrap().unwrap();
    assert!(release.asset(MCP).is_ok());
    assert!(main_release(&raw, &release.version).unwrap().is_none());
    assert!(main_release(&raw, &Version::parse("0.1.2").unwrap())
        .unwrap()
        .is_none());
    assert!(main_release(&channel("0.1.1+10.1", 3), &have).is_err());
    assert!(main_release(&channel("0.1.1+bad.1", 4), &have).is_err());
}

#[test]
fn checking_is_separate_from_background_consent() {
    let mut settings: Settings = serde_json::from_str(r#"{"auto":true,"asked":true}"#).unwrap();
    let v = current();
    assert_eq!(settings.interval(), DAY);
    assert!(!settings.permits(&v));
    settings.background = Some(true);
    assert_eq!(settings.interval(), RETRY);
    assert!(settings.permits(&v));
    settings.skip = Some(v.to_string());
    assert!(!settings.permits(&v));
    settings.skip = None;
    settings.auto = false;
    assert!(!settings.permits(&v));
}

#[test]
#[ignore = "downloads the public signed Windows releases into a disposable directory"]
fn live_signed_updates() -> Res<()> {
    let cancel = Cancel::default();
    let http = agent();
    let have = Version::parse("0.1.0")?;
    for (endpoint, key) in [("tags/0.0.0-main", MAIN_KEY), ("latest", RELEASE_KEY)] {
        let raw = get(
            &http,
            &cancel,
            &format!("https://api.github.com/repos/{REPO}/releases/{endpoint}"),
            TEXT_LIMIT,
        )?;
        let release = if key == MAIN_KEY {
            main_release(&raw, &have)?
        } else {
            newer(&raw, &have)?
        }
        .ok_or("missing update")?;
        let dir = crate::fixture::Fixture::new();
        let exe = dir.0.join(MAIN);
        for file in [MAIN, MCP] {
            std::fs::write(dir.0.join(file), b"old")?;
        }
        install_with(&release, &cancel, &exe, key, |url, limit| {
            get(&http, &cancel, url, limit)
        })?;
        for file in [MAIN, MCP] {
            let hash = sha256_file(&dir.0.join(file))?;
            assert_eq!(
                release.asset(file)?.digest.as_deref(),
                Some(format!("sha256:{hash}").as_str())
            );
        }
        println!("Verified and installed {}", release.version);
    }
    Ok(())
}

#[test]
fn durable_opt_out_survives_other_window_updates_and_fails_closed() {
    let dir = crate::fixture::Fixture::new();
    let path = dir.0.join("updates.json");

    // Window A starts with auto=true.
    let mut win_a = update_settings_at(&path, |s| {
        s.asked = true;
        s.auto = true;
        s.checked = 100;
    })
    .unwrap();
    assert!(win_a.auto && win_a.asked);

    // Window B opts out.
    let win_b = update_settings_at(&path, |s| {
        s.asked = true;
        s.auto = false;
    })
    .unwrap();
    assert!(!win_b.auto);

    // Window A records its checked timestamp; read-modify-write must NOT clobber opt-out.
    let merged = update_settings_at(&path, |s| s.checked = s.checked.max(500)).unwrap();
    assert!(!merged.auto);
    assert_eq!(merged.checked, 500);

    // Before automatic check, Window A re-reads consent and honors Window B's opt-out.
    assert!(!should_auto_check_at(&path, 500 + DAY + 1, &mut win_a));
    assert!(!win_a.auto);

    // Corrupt updates.json fails closed (no auto check and no silent overwrite).
    std::fs::write(&path, b"{not valid json").unwrap();
    let mut stale = Settings {
        auto: true,
        background: None,
        asked: true,
        checked: 0,
        skip: None,
    };
    assert!(!should_auto_check_at(&path, DAY + 10, &mut stale));
    assert!(update_settings_at(&path, |s| s.checked = 999).is_err());
}
#[test]
fn checksum_files_parse_in_sha256sum_format() {
    let h = "AB".repeat(32);
    let parsed = sums(&format!(
        "{h}  viro.exe\r\n{h} *viro-mcp.exe\nnot a hash  x\n"
    ));
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[MAIN], h.to_ascii_lowercase());
    assert!(parsed.contains_key(MCP));
}
#[test]
fn swap_keeps_the_previous_binary_as_old() {
    let dir = std::env::temp_dir().join(format!("viro-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join(MAIN);
    std::fs::write(&target, b"old").unwrap();
    let staged = sibling(&target, ".new");
    std::fs::write(&staged, b"new").unwrap();
    swap(&target, &staged).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    assert_eq!(std::fs::read(sibling(&target, ".old")).unwrap(), b"old");
    assert!(!staged.exists());
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
#[ignore = "contacts api.github.com"]
fn live_release_check_reaches_github() {
    match latest(&Cancel::default()) {
        Ok(found) => println!("latest: {:?}", found.map(|r| r.version)),
        Err(e) => assert_eq!(e.to_string(), "no published release"),
    }
}
#[test]
fn release_signatures_bind_the_key_version_and_sums() {
    // Made with `openssl pkeyutl -sign -rawin` and the real release key, the
    // same way the Release workflow signs.
    let sig = b"92de5d25b785d9ae934832975893fb09eadd63d78f5ce06bf3c8ddabfc8f70cc\
d3aea3f10bf7924183c9e1f7f5efc655e6d36a5d4ae9026d939b0f517c19e009\n";
    let v = Version::parse("0.0.0").unwrap();
    verify(RELEASE_KEY, &v, b"test\n", sig).unwrap();
    assert!(verify(RELEASE_KEY, &v, b"test!\n", sig).is_err());
    assert!(verify(
        RELEASE_KEY,
        &Version::parse("9.9.9").unwrap(),
        b"test\n",
        sig
    )
    .is_err());
    assert!(verify(&"00".repeat(32), &v, b"test\n", sig).is_err());
    assert!(verify(RELEASE_KEY, &v, b"test\n", b"zz").is_err());
}
#[cfg(test)]
mod install_tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    struct Fixture {
        dir: PathBuf,
        exe: PathBuf,
        key: String,
        release: Release,
        files: HashMap<String, Vec<u8>>,
    }
    fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    fn fixture(name: &str, with_mcp: bool) -> Fixture {
        let dir = std::env::temp_dir().join(format!("viro-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(MAIN);
        std::fs::write(&exe, b"old main").unwrap();
        if with_mcp {
            std::fs::write(dir.join(MCP), b"old mcp").unwrap();
        }
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let version = Version::parse("9.0.0").unwrap();
        let mut files = HashMap::new();
        files.insert(MAIN.to_owned(), b"new main".to_vec());
        files.insert(MCP.to_owned(), b"new mcp".to_vec());
        let sums: String = [MAIN, MCP]
            .iter()
            .map(|n| format!("{}  {n}\n", to_hex(&Sha256::digest(&files[*n]))))
            .collect();
        let sig = pair.sign(&signed_message(&version, sums.as_bytes()));
        files.insert(SUMS.to_owned(), sums.into_bytes());
        files.insert(SIG.to_owned(), to_hex(sig.as_ref()).into_bytes());
        let assets = files
            .iter()
            .map(|(n, b)| Asset {
                name: n.clone(),
                browser_download_url: n.clone(),
                size: b.len() as u64,
                digest: None,
            })
            .collect();
        Fixture {
            dir,
            exe,
            key: to_hex(pair.public_key().as_ref()),
            release: Release { version, assets },
            files,
        }
    }
    impl Fixture {
        fn run(&self, cancel: &Cancel) -> Res<PathBuf> {
            install_with(&self.release, cancel, &self.exe, &self.key, |url, _| {
                self.files.get(url).cloned().ok_or_else(|| "404".into())
            })
        }
        fn read(&self, name: &str) -> Vec<u8> {
            std::fs::read(self.dir.join(name)).unwrap()
        }
        fn leftovers(&self) -> Vec<String> {
            std::fs::read_dir(&self.dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".new"))
                .collect()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_signed_release_replaces_both_binaries() {
        let f = fixture("ok", true);
        f.run(&Cancel::default()).unwrap();
        assert_eq!(f.read(MAIN), b"new main");
        assert_eq!(f.read(MCP), b"new mcp");
        assert_eq!(f.read("viro.exe.old"), b"old main");
        assert!(f.leftovers().is_empty());
    }
    #[test]
    fn a_wrong_signature_or_hash_changes_nothing() {
        let mut f = fixture("forged", true);
        f.key = to_hex(
            Ed25519KeyPair::from_seed_unchecked(&[8; 32])
                .unwrap()
                .public_key()
                .as_ref(),
        );
        assert!(f.run(&Cancel::default()).is_err());
        let mut f = fixture("tampered", true);
        f.files.insert(MAIN.to_owned(), b"evil main".to_vec());
        assert!(f.run(&Cancel::default()).is_err());
        assert_eq!(f.read(MAIN), b"old main");
        assert_eq!(f.read(MCP), b"old mcp");
        assert!(f.leftovers().is_empty());
    }
    #[test]
    fn a_missing_signature_is_refused() {
        let mut f = fixture("unsigned", false);
        f.release.assets.retain(|a| a.name != SIG);
        assert!(f.run(&Cancel::default()).is_err());
        assert_eq!(f.read(MAIN), b"old main");
    }
    #[test]
    fn cancelling_before_the_swap_stops_it_and_after_it_is_refused() {
        let f = fixture("cancel", true);
        let cancel = Cancel::default();
        assert!(cancel.cancel());
        assert!(f.run(&cancel).is_err());
        assert_eq!(f.read(MAIN), b"old main");
        assert!(f.leftovers().is_empty());
        let committed = Cancel::default();
        assert!(committed.commit());
        assert!(!committed.cancel());
    }
    #[test]
    fn a_failed_swap_restores_files_already_replaced() {
        let f = fixture("rollback", true);
        let mcp = f.dir.join(MCP);
        let main = f.exe.clone();
        let staged_mcp = sibling(&mcp, ".new");
        std::fs::write(&staged_mcp, b"new mcp").unwrap();
        // The second staged file is missing, so its swap fails.
        let result = commit(&[(mcp, staged_mcp), (main, f.dir.join("missing.new"))]);
        assert!(result.is_err());
        assert_eq!(f.read(MCP), b"old mcp");
        assert_eq!(f.read(MAIN), b"old main");
        assert!(f.leftovers().is_empty());
    }
    #[test]
    fn a_second_install_waits_for_the_first() {
        let f = fixture("lock", false);
        let _held = InstallLock::take(&f.exe).unwrap();
        assert!(f.run(&Cancel::default()).is_err());
        assert_eq!(f.read(MAIN), b"old main");
    }

    #[test]
    fn held_os_lock_is_never_evicted_and_blocks_startup_cleanup() {
        let f = fixture("lock-hold", true);
        f.run(&Cancel::default()).unwrap();
        assert!(f.dir.join("viro.exe.old").exists());
        assert!(f.dir.join("viro-mcp.exe.old").exists());
        // While another installer holds the lock, startup recovery/cleanup must not
        // evict the lock or delete `.old` backups.
        let held = InstallLock::take(&f.exe).unwrap();
        assert!(InstallLock::take(&f.exe).is_err());
        assert!(recover_and_cleanup(&f.exe).is_err());
        assert!(f.dir.join("viro.exe.old").exists());
        assert!(f.dir.join("viro-mcp.exe.old").exists());
        drop(held);
        // Once released, startup cleanup verifies both binaries and removes backups + journal.
        recover_and_cleanup(&f.exe).unwrap();
        assert!(!f.dir.join("viro.exe.old").exists());
        assert!(!f.dir.join("viro-mcp.exe.old").exists());
        assert!(!journal_path(&f.exe).exists());
    }

    #[test]
    fn interrupted_half_swap_recovers_both_binaries_together() {
        let f = fixture("half-swap", true);
        let mcp = f.dir.join(MCP);
        let old_mcp_hash = sha256_file(&mcp).unwrap();
        let old_main_hash = sha256_file(&f.exe).unwrap();
        let new_mcp_hash = to_hex(&Sha256::digest(b"new mcp"));
        let new_main_hash = to_hex(&Sha256::digest(b"new main"));

        // Simulate crash after swapping viro-mcp.exe but before swapping viro.exe.
        let journal = TxJournal {
            version: "9.0.0".into(),
            phase: TxPhase::Swapping,
            entries: vec![
                TxEntry {
                    name: MCP.into(),
                    old_sha256: old_mcp_hash,
                    new_sha256: new_mcp_hash,
                },
                TxEntry {
                    name: MAIN.into(),
                    old_sha256: old_main_hash,
                    new_sha256: new_main_hash,
                },
            ],
        };
        write_journal(&f.exe, &journal).unwrap();
        let staged_mcp = sibling(&mcp, ".new");
        std::fs::write(&staged_mcp, b"new mcp").unwrap();
        swap(&mcp, &staged_mcp).unwrap();
        assert_eq!(f.read(MCP), b"new mcp");
        assert_eq!(f.read(MAIN), b"old main");

        // Startup recovery rolls viro-mcp.exe back so the pair matches.
        recover_and_cleanup(&f.exe).unwrap();
        assert_eq!(f.read(MCP), b"old mcp");
        assert_eq!(f.read(MAIN), b"old main");
        assert!(!f.dir.join("viro-mcp.exe.old").exists());
        assert!(!journal_path(&f.exe).exists());
    }

    #[test]
    fn committed_cleanup_preserves_backups_if_pair_verification_fails() {
        let f = fixture("corrupt-after-commit", true);
        f.run(&Cancel::default()).unwrap();
        assert!(journal_path(&f.exe).exists());
        assert!(f.dir.join("viro.exe.old").exists());
        assert!(f.dir.join("viro-mcp.exe.old").exists());

        // Tamper/truncate one of the installed binaries before startup cleanup.
        std::fs::write(f.dir.join(MCP), b"truncated").unwrap();
        recover_and_cleanup(&f.exe).unwrap();
        assert!(f.dir.join("viro.exe.old").exists());
        assert!(f.dir.join("viro-mcp.exe.old").exists());
        assert!(journal_path(&f.exe).exists());
    }

    #[test]
    fn close_is_deferred_while_install_is_committing() {
        let ctx = Context::default();
        let mut updater = Updater::default();
        let cancel = Arc::<Cancel>::default();
        let (tx, rx) = mpsc::channel();
        updater.state = State::Installing(Version::parse("9.0.0").unwrap(), cancel.clone());
        updater.job = Some(Job {
            rx,
            cancel: cancel.clone(),
        });

        // Before commit, close is allowed.
        assert!(updater.ready_to_close(&ctx));

        // Once committed, close is deferred until the worker replies.
        assert!(cancel.commit());
        assert!(updater.is_committing());
        assert!(!updater.ready_to_close(&ctx));
        assert!(updater.close_again);

        tx.send(Reply::Installed(
            Version::parse("9.0.0").unwrap(),
            Err("simulated rollback".into()),
        ))
        .unwrap();
        updater.tick(&ctx);
        assert!(!updater.is_committing());
        assert!(!updater.close_again);
        assert!(updater.ready_to_close(&ctx));
    }

    #[derive(Deserialize)]
    struct ReleasePlan {
        bridge: Option<KeyRotationBridge>,
    }
    #[derive(Deserialize)]
    struct KeyRotationBridge {
        tag: String,
        signer_key: String,
        embedded_key: String,
    }
    impl ReleasePlan {
        fn signer_for_exact_tag(&self, tag: &str, built_client_key: &str) -> Res<String> {
            let Some(bridge) = &self.bridge else {
                return Ok(built_client_key.to_owned());
            };
            if bridge.tag != tag {
                return Err(
                    format!("bridge tag {} does not match release tag {tag}", bridge.tag).into(),
                );
            }
            if bridge.embedded_key != built_client_key {
                return Err("bridge embedded_key does not match built RELEASE_KEY".into());
            }
            if hex(&bridge.signer_key).is_none_or(|b| b.len() != 32)
                || bridge.signer_key == built_client_key
            {
                return Err("bridge signer_key must be a distinct 32-byte hex key".into());
            }
            Ok(bridge.signer_key.clone())
        }
    }

    #[test]
    fn checked_in_release_key_rotation_plan_is_valid() {
        let plan: ReleasePlan =
            serde_json::from_str(include_str!("../../.github/release-key-rotation.json")).unwrap();
        let signer = plan
            .signer_for_exact_tag(concat!("v", env!("CARGO_PKG_VERSION")), RELEASE_KEY)
            .unwrap();
        assert_eq!(signer, RELEASE_KEY);
    }

    #[test]
    fn planned_key_rotation_bridge_updates_previous_client_to_new_key() {
        let old_pair = Ed25519KeyPair::from_seed_unchecked(&[11; 32]).unwrap();
        let new_pair = Ed25519KeyPair::from_seed_unchecked(&[22; 32]).unwrap();
        let old_pub = to_hex(old_pair.public_key().as_ref());
        let new_pub = to_hex(new_pair.public_key().as_ref());

        let plan = ReleasePlan {
            bridge: Some(KeyRotationBridge {
                tag: "v9.0.0".into(),
                signer_key: old_pub.clone(),
                embedded_key: new_pub.clone(),
            }),
        };
        assert_eq!(
            plan.signer_for_exact_tag("v9.0.0", &new_pub).unwrap(),
            old_pub
        );
        assert!(plan.signer_for_exact_tag("v9.0.1", &new_pub).is_err());
        assert!(plan.signer_for_exact_tag("v9.0.0", &old_pub).is_err());

        // Previous client pinned to old_pub installs bridge v9.0.0 signed by old_pair.
        let make_release = |version_str: &str, signer: &Ed25519KeyPair, main_bytes: &[u8]| {
            let version = Version::parse(version_str).unwrap();
            let mut files = HashMap::new();
            files.insert(MAIN.to_owned(), main_bytes.to_vec());
            let sums = format!("{}  {MAIN}\n", to_hex(&Sha256::digest(main_bytes)));
            let sig = signer.sign(&signed_message(&version, sums.as_bytes()));
            files.insert(SUMS.to_owned(), sums.into_bytes());
            files.insert(SIG.to_owned(), to_hex(sig.as_ref()).into_bytes());
            let assets = files
                .iter()
                .map(|(n, b)| Asset {
                    name: n.clone(),
                    browser_download_url: n.clone(),
                    size: b.len() as u64,
                    digest: None,
                })
                .collect();
            (Release { version, assets }, files)
        };

        let f = fixture("rotation-bridge", false);
        let (bridge_release, bridge_files) = make_release("9.0.0", &old_pair, b"bridge main");
        install_with(
            &bridge_release,
            &Cancel::default(),
            &f.exe,
            &old_pub,
            |u, _| bridge_files.get(u).cloned().ok_or_else(|| "404".into()),
        )
        .unwrap();
        assert_eq!(f.read(MAIN), b"bridge main");
        recover_and_cleanup(&f.exe).unwrap();

        // Upgraded bridge client (pinned to new_pub) accepts v9.1.0 signed by new_pair
        // and rejects v9.1.0 signed by old_pair.
        let (next_bad, next_bad_files) = make_release("9.1.0", &old_pair, b"old-key main");
        assert!(
            install_with(&next_bad, &Cancel::default(), &f.exe, &new_pub, |u, _| {
                next_bad_files.get(u).cloned().ok_or_else(|| "404".into())
            })
            .is_err()
        );

        let (next_ok, next_ok_files) = make_release("9.1.0", &new_pair, b"new-key main");
        install_with(&next_ok, &Cancel::default(), &f.exe, &new_pub, |u, _| {
            next_ok_files.get(u).cloned().ok_or_else(|| "404".into())
        })
        .unwrap();
        assert_eq!(f.read(MAIN), b"new-key main");

        // Defense-in-depth: installer refuses prerelease versions on the stable channel.
        let (pre, pre_files) = make_release("9.2.0-rc.1", &new_pair, b"pre main");
        assert!(
            install_with(&pre, &Cancel::default(), &f.exe, &new_pub, |u, _| {
                pre_files.get(u).cloned().ok_or_else(|| "404".into())
            })
            .is_err()
        );
        assert_eq!(f.read(MAIN), b"new-key main");
    }
}
