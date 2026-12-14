//! Self-update from the GitHub Releases of laurenttowers/viro.
//!
//! Checks are off until the user turns them on; then a check reads the latest
//! release once a day (or on request). Installing downloads `SHA256SUMS.txt`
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
    fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) == CANCELLED
    }
    /// Returns false once the worker has started replacing files.
    fn cancel(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || self.cancelled()
    }
    /// Returns false if the job was cancelled first.
    fn commit(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, COMMITTED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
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
    Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version is semver")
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
impl Updater {
    pub fn start(ctx: &Context) -> Self {
        let settings = cache::updates()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let mut this = Self {
            prompt: !cargo_build(),
            settings,
            ..Default::default()
        };
        // A previous install leaves the replaced binaries behind; they can be
        // removed once those processes have exited.
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(sibling(&exe, ".old"));
            let _ = std::fs::remove_file(sibling(&exe.with_file_name(MCP), ".old"));
        }
        this.check_if_due(ctx);
        this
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
    /// Starts an automatic check when one is due: daily after a success,
    /// hourly after a failure. Long sessions get checked too.
    fn check_if_due(&mut self, ctx: &Context) {
        let now = now();
        if self.settings.auto
            && self.settings.asked
            && !cargo_build()
            && !self.busy()
            && self.job.is_none()
            && now.saturating_sub(self.settings.checked) >= DAY
            && now.saturating_sub(self.attempted) >= RETRY
        {
            self.attempted = now;
            self.check(ctx, false);
        }
    }
    fn save(&self) {
        let Some(path) = cache::updates() else { return };
        let Ok(bytes) = serde_json::to_vec_pretty(&self.settings) else {
            return;
        };
        let _ = cache::replace(&path, |w| w.write_all(&bytes));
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
    fn install(&mut self, ctx: &Context) {
        let State::Available(release) = std::mem::take(&mut self.state) else {
            return;
        };
        let version = release.version.clone();
        let cancel = Arc::<Cancel>::default();
        self.state = State::Installing(version.clone(), cancel.clone());
        self.shown = true;
        self.restart_when_ready = true;
        self.spawn(ctx, cancel, move |cancel| {
            Reply::Installed(
                version,
                install(&release, cancel).map_err(|e| e.to_string()),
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
                self.settings.checked = now();
                self.save();
                let skipped = self.settings.skip.as_deref() == Some(&release.version.to_string());
                self.shown = !cargo_build() && (self.manual || !skipped);
                self.state = State::Available(release);
            }
            Reply::Checked(Ok(None)) => {
                self.settings.checked = now();
                self.save();
                self.state = State::Current;
            }
            Reply::Checked(Err(e)) => {
                self.shown = false;
                self.state = State::Failed(e)
            }
            Reply::Installed(v, Ok(exe)) => {
                if std::mem::take(&mut self.restart_when_ready) {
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
    fn answer(&mut self, ctx: &Context, auto: bool) {
        self.settings.asked = true;
        self.settings.auto = auto;
        self.prompt = false;
        self.save();
        self.check_if_due(ctx);
    }
    /// The bottom bar for the first-run question and for an available,
    /// installing or installed update.
    pub fn bar(&mut self, ctx: &Context) {
        self.poll(ctx);
        self.check_if_due(ctx);
        if self.prompt && !self.settings.asked {
            TopBottomPanel::bottom("self-update")
                .frame(egui_frame(tokens().panel, 6))
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Check for Viro updates once a day?");
                        ui.weak(format!(
                            "Viro asks GitHub for the latest release of {REPO}. No space data is sent."
                        ));
                        if ui.button("Turn on").clicked() {
                            self.answer(ctx, true);
                        }
                        if ui.button("Not now").clicked() {
                            self.answer(ctx, false);
                        }
                    });
                });
            return;
        }
        if !self.shown {
            return;
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        TopBottomPanel::bottom("self-update")
            .frame(egui_frame(tokens().panel, 6))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| match &self.state {
                    State::Available(r) => {
                        let v = r.version.to_string();
                        ui.colored_label(tokens().accent, format!("Viro {v} is available."));
                        ui.label(format!("You have {}.", env!("CARGO_PKG_VERSION")));
                        if ui.button("Update and restart").clicked() {
                            self.install(ctx);
                        }
                        if ui.button("Skip this version").clicked() {
                            self.settings.skip = Some(v);
                            self.save();
                            self.shown = false;
                        }
                        if ui.button("Later").clicked() {
                            self.shown = false;
                        }
                    }
                    State::Installing(v, cancel) => {
                        ui.spinner();
                        ui.label(format!("Downloading Viro {v}…"));
                        // Once files are being replaced, the install runs to the end.
                        if cancel.0.load(Ordering::Acquire) != COMMITTED
                            && ui.button("Cancel").clicked()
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
                        if ui.button("Restart now").clicked() {
                            self.restart(ctx, exe);
                        }
                        if ui.button("Later").clicked() {
                            self.shown = false;
                        }
                    }
                    State::Failed(e) => {
                        ui.colored_label(tokens().warning, format!("Update failed · {e}"));
                        if ui.button("Dismiss").clicked() {
                            self.shown = false;
                        }
                    }
                    _ => self.shown = false,
                });
            });
    }
    /// The Updates section of Settings → Space.
    pub fn settings_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        if ui
            .checkbox(&mut self.settings.auto, "Check for updates automatically")
            .on_hover_text(format!(
                "Once a day, Viro asks GitHub for the latest release of {REPO}. No space data is sent."
            ))
            .changed()
        {
            self.settings.asked = true;
            self.prompt = false;
            self.save();
            self.check_if_due(&ctx);
        }
        let cargo = cargo_build();
        ui.horizontal_wrapped(|ui| {
            match &self.state {
                State::Idle => {
                    ui.label(format!("Viro {}", env!("CARGO_PKG_VERSION")));
                }
                State::Checking => {
                    ui.spinner();
                    ui.label("Checking for updates…");
                }
                State::Current => {
                    ui.label(format!("Viro {} is up to date.", env!("CARGO_PKG_VERSION")));
                }
                State::Available(r) => {
                    ui.colored_label(tokens().accent, format!("Viro {} is available.", r.version));
                    if !cargo && ui.button("Update and restart").clicked() {
                        self.install(&ctx);
                    }
                }
                State::Installing(v, _) => {
                    ui.spinner();
                    ui.label(format!("Downloading Viro {v}…"));
                }
                State::Ready(v, exe) => {
                    ui.label(format!("Viro {v} is installed."));
                    if ui.button("Restart now").clicked() {
                        self.restart(&ctx, exe);
                    }
                }
                State::Failed(e) => {
                    ui.colored_label(tokens().warning, format!("Update check failed · {e}"));
                }
            }
            if !self.busy()
                && !matches!(self.state, State::Ready(..))
                && ui.button("Check now").clicked()
            {
                self.check(&ctx, true);
            }
        });
        if cargo {
            ui.small("This copy was built with Cargo. Update it with git pull and cargo build.");
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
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
    Ok((version > *have).then_some(Release {
        version,
        assets: latest.assets,
    }))
}
fn latest(cancel: &Cancel) -> Res<Option<Release>> {
    let raw = get(
        &agent(),
        cancel,
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
        TEXT_LIMIT,
    )?;
    newer(&raw, &current())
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
/// Undoes `swap`: puts `*.old` back over `target`.
fn unswap(target: &Path) {
    let old = sibling(target, ".old");
    let _ = std::fs::remove_file(target);
    let _ = std::fs::rename(&old, target);
}
/// Swaps every staged file into place, or none: a failure part-way restores
/// the files already swapped, and staged files never outlive the call.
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
            unswap(target);
        }
    }
    for (_, s) in staged {
        let _ = std::fs::remove_file(s);
    }
    result
}
/// Keeps two Viro windows from installing into the same folder at once.
struct InstallLock(PathBuf);
impl InstallLock {
    fn take(exe: &Path) -> Res<Self> {
        let path = sibling(exe, ".update-lock");
        // A lock older than the download timeout was left by a crash.
        let stale = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > Duration::from_secs(900)));
        if stale {
            let _ = std::fs::remove_file(&path);
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| "another Viro window is installing an update")?;
        Ok(Self(path))
    }
}
impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn install(release: &Release, cancel: &Cancel) -> Res<PathBuf> {
    install_with(
        release,
        cancel,
        &std::env::current_exe()?,
        RELEASE_KEY,
        |url, limit| get(&agent(), cancel, url, limit),
    )
}
fn install_with(
    release: &Release,
    cancel: &Cancel,
    exe: &Path,
    key: &str,
    fetch: impl Fn(&str, u64) -> Res<Vec<u8>>,
) -> Res<PathBuf> {
    let _lock = InstallLock::take(exe)?;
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
        match stage(&fetch, release, &sums, name, &target) {
            Ok(s) => staged.push((target, s)),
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
        for (_, s) in &staged {
            let _ = std::fs::remove_file(s);
        }
        return Err(e);
    }
    commit(&staged)?;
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
    assert!(newer(release("latest", false).as_bytes(), &have).is_err());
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
                .filter(|n| n.ends_with(".new") || n.ends_with(".update-lock"))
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
}
