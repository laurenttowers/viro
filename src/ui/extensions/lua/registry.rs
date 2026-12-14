use super::*;
#[cfg(test)]
pub(super) use network::validate;
use network::{Client, NetJob};
use sha2::{Digest, Sha256};
use std::sync::atomic::AtomicBool;
pub(super) type Pins = BTreeMap<String, String>;
pub(super) fn verify(
    pins: &Option<Pins>,
    manifest: &str,
    script: &str,
    style: Option<&str>,
) -> Result<()> {
    let Some(pins) = pins else { return Ok(()) };
    for (name, raw) in [
        ("manifest.json", Some(manifest)),
        ("main.lua", Some(script)),
        ("styles.json", style),
    ] {
        if name == "styles.json" {
            match (pins.contains_key(name), raw) {
                (false, None) => continue,
                (false, Some(_)) => return Err("unpinned asset styles.json".into()),
                (true, None) => return Err("missing pinned asset".into()),
                (true, Some(_)) => {}
            }
        }
        let hash = format!(
            "{:x}",
            Sha256::digest(raw.ok_or("missing pinned asset")?.as_bytes())
        );
        if !pins
            .get(name)
            .is_some_and(|v| v.eq_ignore_ascii_case(&hash))
        {
            return Err(format!("SHA-256 mismatch for {name}").into());
        }
    }
    Ok(())
}
#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Entry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub repo: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Pins>,
    /// The exact release `sha256` describes. With both set, Viro installs that
    /// release rather than the newest one in the author's `versions.json`, so
    /// the pins can never be checked against a different version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<Version>,
    #[serde(default)]
    pub digest: String,
    #[serde(skip)]
    pub haystack: String,
}
fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s != "."
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}
pub(super) fn repo(s: &str) -> bool {
    s.split_once('/')
        .is_some_and(|(a, b)| segment(a) && segment(b))
}
impl Entry {
    pub fn index(&mut self) {
        self.haystack = format!(
            "{} {} {} {}",
            self.id, self.name, self.author, self.description
        )
        .to_lowercase()
    }
    pub fn valid(&self) -> bool {
        id(&self.id)
            && repo(&self.repo)
            && self.branch.as_deref().is_none_or(segment)
            && !self.name.trim().is_empty()
            && [&self.name, &self.author, &self.description]
                .iter()
                .all(|s| clean_display(s))
            && self.sha256.as_ref().is_none_or(|p| {
                self.version.is_some()
                    && p.contains_key("manifest.json")
                    && p.contains_key("main.lua")
                    && p.iter().all(|(k, v)| {
                        matches!(k.as_str(), "manifest.json" | "main.lua" | "styles.json")
                            && v.len() == 64
                            && v.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            })
            && self.name.len() <= 128
            && self.author.len() <= 128
            && self.description.len() <= 2048
    }
    pub fn source(dir: &Path) -> Option<Self> {
        let mut e: Self =
            serde_json::from_str(&read(&dir.join("source.json"), MANIFEST).ok()?).ok()?;
        e.index();
        e.valid().then_some(e)
    }
}
#[cfg(test)]
pub(super) fn parse(raw: &str) -> Result<Vec<Entry>> {
    Ok(catalog::parse(raw.as_bytes())?.0.entries)
}
/// The releases in a `versions.json` that this build of Viro can run.
fn compatible(raw: &str) -> Result<Vec<Version>> {
    let host = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let versions: BTreeMap<Version, Version> = serde_json::from_str(raw)?;
    Ok(versions
        .into_iter()
        .filter(|(_, min)| !min.cmp_precedence(&host).is_gt())
        .map(|(v, _)| v)
        .collect())
}
pub(super) fn newest(raw: &str) -> Result<Version> {
    compatible(raw)?
        .into_iter()
        .max_by(Version::cmp_precedence)
        .ok_or_else(|| "no compatible release".into())
}
/// Picks the release to install: the pinned one when the registry pins an
/// exact version (it must still be listed as compatible), else the newest.
pub(super) fn choose(raw: &str, pinned: Option<&Version>) -> Result<Version> {
    match pinned {
        Some(v) => compatible(raw)?
            .into_iter()
            .find(|c| c.cmp_precedence(v).is_eq())
            .ok_or_else(|| format!("pinned release {v} is missing or needs a newer Viro").into()),
        None => newest(raw),
    }
}
fn versions(client: &Client, repository: &str, branch: &str) -> Result<String> {
    if !repo(repository) || !segment(branch) {
        return Err("invalid repository or branch".into());
    }
    client.required(
        &format!("https://raw.githubusercontent.com/{repository}/{branch}/versions.json"),
        DATA,
    )
}
fn latest(client: &Client, repository: &str, branch: &str) -> Result<Version> {
    newest(&versions(client, repository, branch)?)
}
#[derive(Clone, Debug)]
pub(super) struct InstallPlan {
    pub repo: String,
    pub branch: Option<String>,
    pub expected_id: Option<String>,
    pub root: PathBuf,
    pub previous: Option<Version>,
    pub expected_base_digest: Option<String>,
    pub require_pins: bool,
    pub sha256: Option<Pins>,
    pub pinned_version: Option<Version>,
}
fn normalized_branch(branch: Option<&str>) -> &str {
    branch.unwrap_or("main")
}
impl InstallPlan {
    pub fn check_source_against(&self, installed: &Entry) -> Result<()> {
        if self.expected_id.as_deref() != Some(installed.id.as_str())
            || self.repo != installed.repo
            || normalized_branch(self.branch.as_deref())
                != normalized_branch(installed.branch.as_deref())
        {
            return Err("installed source origin changed".into());
        }
        if installed.sha256.is_some() && !self.has_complete_pins() {
            return Err(
                "refusing to downgrade pinned plugin to an unpinned release; refresh the registry"
                    .into(),
            );
        }
        Ok(())
    }
    pub fn has_complete_pins(&self) -> bool {
        self.pinned_version.is_some()
            && self.sha256.as_ref().is_some_and(|p| {
                p.contains_key("manifest.json")
                    && p.contains_key("main.lua")
                    && p.iter().all(|(k, v)| {
                        matches!(k.as_str(), "manifest.json" | "main.lua" | "styles.json")
                            && v.len() == 64
                            && v.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            })
    }
    pub fn validate(&self) -> Result<()> {
        if !repo(&self.repo) || !self.branch.as_deref().is_none_or(segment) {
            return Err("invalid repository or branch".into());
        }
        if (self.require_pins || self.sha256.is_some()) && !self.has_complete_pins() {
            return Err("pinned install requires an exact version and valid SHA-256 pins".into());
        }
        Ok(())
    }
}
pub(super) fn check_candidate(installed: &Entry, candidate: Option<&Entry>) -> Result<Entry> {
    let Some(entry) = candidate else {
        return Ok(installed.clone());
    };
    if entry.id != installed.id
        || entry.repo != installed.repo
        || normalized_branch(entry.branch.as_deref())
            != normalized_branch(installed.branch.as_deref())
    {
        return Err("refreshed registry changed plugin origin or branch".into());
    }
    if installed.sha256.is_some() && (entry.sha256.is_none() || entry.version.is_none()) {
        return Err("refreshed registry dropped SHA-256 pins for a pinned plugin".into());
    }
    Ok(entry.clone())
}
pub(super) fn plan_install(
    entry: &Entry,
    installed: Option<(&Entry, &Version, &str)>,
    candidate: Option<&Entry>,
    root: PathBuf,
) -> Result<InstallPlan> {
    if let Some((source, current_version, current_digest)) = installed {
        let chosen = check_candidate(source, candidate)?;
        let plan = InstallPlan {
            repo: chosen.repo.clone(),
            branch: chosen.branch.clone(),
            expected_id: Some(source.id.clone()),
            root,
            previous: Some(current_version.clone()),
            expected_base_digest: Some(current_digest.to_owned()),
            require_pins: source.sha256.is_some() || chosen.sha256.is_some(),
            sha256: chosen.sha256.clone(),
            pinned_version: chosen
                .version
                .clone()
                .or_else(|| chosen.sha256.as_ref().map(|_| current_version.clone())),
        };
        plan.check_source_against(source)?;
        plan.validate()?;
        Ok(plan)
    } else {
        let plan = InstallPlan {
            repo: entry.repo.clone(),
            branch: entry.branch.clone(),
            expected_id: Some(entry.id.clone()),
            root,
            previous: None,
            expected_base_digest: None,
            require_pins: entry.sha256.is_some(),
            sha256: entry.sha256.clone(),
            pinned_version: entry.version.clone(),
        };
        plan.validate()?;
        Ok(plan)
    }
}
pub(super) enum Request {
    Refresh(String, PathBuf),
    Check(Vec<Entry>),
    Install(InstallPlan),
}
#[derive(Default)]
enum Reply {
    #[default]
    Failed,
    Error(String),
    List(catalog::Catalog),
    Versions(BTreeMap<String, std::result::Result<Version, String>>),
    Installed(String, String),
}
struct Release {
    root: PathBuf,
    source: Entry,
    manifest: String,
    script: String,
    styles: Option<String>,
    previous: Option<Version>,
    expected_base_digest: Option<String>,
    require_pins: bool,
}
impl Request {
    fn execute(self, cancel: &AtomicBool) -> Result<Reply> {
        let client = Client::new(cancel);
        match self {
            Self::Refresh(url, dir) => Ok(Reply::List(catalog::refresh(&client, &url, &dir)?)),
            Self::Check(entries) => {
                let versions = std::thread::scope(|scope| {
                    let mut workers = Vec::new();
                    for chunk in entries.chunks(entries.len().div_ceil(4).max(1)) {
                        let client = &client;
                        workers.push(
                            std::thread::Builder::new()
                                .name("viro-update".into())
                                .spawn_scoped(scope, move || {
                                    chunk
                                        .iter()
                                        .take_while(|_| !cancel.load(Ordering::Acquire))
                                        .map(|e| {
                                            // A pinned registry entry names its exact release;
                                            // pins without a version never fall back to unpinned latest.
                                            let found = match (&e.sha256, &e.version) {
                                                (Some(_), Some(v)) => Ok(v.clone()),
                                                (Some(_), None) => Err(
                                                    "pinned entry is missing an exact release version"
                                                        .into(),
                                                ),
                                                (None, _) => latest(
                                                    client,
                                                    &e.repo,
                                                    normalized_branch(e.branch.as_deref()),
                                                ),
                                            };
                                            (e.id.clone(), found.map_err(|e| e.to_string()))
                                        })
                                        .collect::<Vec<_>>()
                                })?,
                        );
                    }
                    let mut results = BTreeMap::new();
                    for worker in workers {
                        results.extend(worker.join().map_err(|_| "update worker failed")?)
                    }
                    Ok::<_, Box<dyn std::error::Error>>(results)
                })?;
                Ok(Reply::Versions(versions))
            }
            Self::Install(plan) => {
                plan.validate()?;
                let branch_name = normalized_branch(plan.branch.as_deref());
                let raw = versions(&client, &plan.repo, branch_name)?;
                // Pins describe one exact release; never check them against another.
                let version = choose(
                    &raw,
                    if plan.require_pins || plan.sha256.is_some() {
                        Some(
                            plan.pinned_version
                                .as_ref()
                                .ok_or("pinned release requires an exact version")?,
                        )
                    } else {
                        None
                    },
                )?;
                if plan
                    .previous
                    .as_ref()
                    .is_some_and(|v| !version.cmp_precedence(v).is_gt())
                {
                    return Err(if plan.sha256.is_some() {
                        "no newer pinned release; refresh the Community registry".into()
                    } else {
                        "already up to date".into()
                    });
                }
                // The default branch can describe a newer, incompatible release.
                // Pin identity there, then validate compatibility against the selected asset.
                #[derive(Deserialize)]
                struct Identity {
                    id: String,
                }
                let metadata = client.required(
                    &format!(
                        "https://raw.githubusercontent.com/{}/{branch_name}/manifest.json",
                        plan.repo
                    ),
                    MANIFEST,
                )?;
                let identity: Identity = serde_json::from_str(&metadata)?;
                if !id(&identity.id)
                    || plan
                        .expected_id
                        .as_ref()
                        .is_some_and(|id| id != &identity.id)
                {
                    return Err("repository ID mismatch".into());
                }
                let base = format!(
                    "https://github.com/{}/releases/download/{version}",
                    plan.repo
                );
                let manifest = client.required(&format!("{base}/manifest.json"), MANIFEST)?;
                let m = Manifest::parse(&manifest, Some(&identity.id))?;
                if m.version != version || m.entry != "main.lua" {
                    return Err("release version or entry mismatch".into());
                }
                let script = client.required(&format!("{base}/main.lua"), SCRIPT)?;
                let style = client.fetch(&format!("{base}/styles.json"), STYLE)?;
                if let Some(raw) = &style {
                    styles(raw, &m)?;
                }
                let source = Entry {
                    id: m.id,
                    name: m.name,
                    author: m.author,
                    description: m.description,
                    repo: plan.repo,
                    branch: plan.branch,
                    sha256: plan.sha256,
                    version: Some(version),
                    digest: String::new(),
                    haystack: String::new(),
                };
                let id = source.id.clone();
                let release = Release {
                    root: plan.root,
                    source,
                    manifest,
                    script,
                    styles: style,
                    previous: plan.previous,
                    expected_base_digest: plan.expected_base_digest,
                    require_pins: plan.require_pins,
                };
                let message = release.install_checked(cancel)?;
                Ok(Reply::Installed(id, message))
            }
        }
    }
}
pub(super) struct InstallerLease {
    _guard: std::sync::MutexGuard<'static, ()>,
    _file: fs::File,
    root: PathBuf,
}
impl InstallerLease {
    pub fn take(root: &Path) -> Result<Self> {
        let guard = INSTALL.lock().map_err(|_| "installer unavailable")?;
        fs::create_dir_all(root)?;
        check_dir(root)?;
        let lock_path = root.join(".viro-installer.lock");
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)?;
        file.try_lock()
            .map_err(|_| "another plugin installer operation is in progress")?;
        Ok(Self {
            _guard: guard,
            _file: file,
            root: root.to_path_buf(),
        })
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum PluginTxPhase {
    Swapping,
    Completed,
    RollingBack,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct PluginTx {
    id: String,
    phase: PluginTxPhase,
    stage: String,
    backup: Option<String>,
    old_digest: Option<String>,
    new_digest: String,
    stamp: u128,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct BackupRecord {
    id: String,
    dir: String,
    digest: String,
    stamp: u128,
}
#[derive(Default, Deserialize, Serialize)]
struct BackupLedger {
    records: Vec<BackupRecord>,
}
fn tx_path(root: &Path, plugin_id: &str) -> PathBuf {
    root.join(format!(".viro-tx-{plugin_id}.json"))
}
fn ledger_path(root: &Path) -> PathBuf {
    root.join(".viro-backups.json")
}
fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    crate::cache::replace(path, |out| std::io::Write::write_all(out, &bytes))?;
    Ok(())
}
fn valid_child_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}
fn record_completed_backup(lease: &InstallerLease, record: BackupRecord) -> Result<()> {
    let path = ledger_path(&lease.root);
    let mut ledger: BackupLedger = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if !ledger.records.iter().any(|r| r.dir == record.dir) {
        ledger.records.push(record);
    }
    write_json(&path, &ledger)
}
pub(super) fn retain_backups(lease: &InstallerLease) -> Result<()> {
    let path = ledger_path(&lease.root);
    let Ok(bytes) = fs::read(&path) else {
        return Ok(());
    };
    let Ok(ledger) = serde_json::from_slice::<BackupLedger>(&bytes) else {
        return Ok(());
    };
    let mut by_plugin: BTreeMap<String, Vec<BackupRecord>> = BTreeMap::new();
    for rec in ledger.records {
        if !id(&rec.id) || !valid_child_name(&rec.dir) {
            continue;
        }
        let dir = lease.root.join(&rec.dir);
        if !dir.is_dir() || check_dir(&dir).is_err() {
            continue;
        }
        if Package::load(&dir, &rec.id).is_ok_and(|p| p.digest == rec.digest) {
            by_plugin.entry(rec.id.clone()).or_default().push(rec);
        }
    }
    let mut kept = Vec::new();
    for records in by_plugin.values_mut() {
        records.sort_unstable_by_key(|r| std::cmp::Reverse(r.stamp));
        for stale in records.iter().skip(2) {
            let dir = lease.root.join(&stale.dir);
            if check_dir(&dir).is_ok() {
                let _ = fs::remove_dir_all(&dir);
            }
        }
        kept.extend(records.iter().take(2).cloned());
    }
    write_json(&path, &BackupLedger { records: kept })
}
pub(super) fn reconcile_transactions(lease: &InstallerLease) -> Result<()> {
    let Ok(entries) = fs::read_dir(&lease.root) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(plugin_id) = name
            .strip_prefix(".viro-tx-")
            .and_then(|s| s.strip_suffix(".json"))
        else {
            continue;
        };
        if !id(plugin_id) {
            continue;
        }
        let path = entry.path();
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(mut tx) = serde_json::from_slice::<PluginTx>(&bytes) else {
            continue;
        };
        if tx.id != plugin_id
            || !valid_child_name(&tx.stage)
            || tx.backup.as_deref().is_some_and(|b| !valid_child_name(b))
        {
            continue;
        }
        let target = lease.root.join(&tx.id);
        let stage = lease.root.join(&tx.stage);
        let backup = tx.backup.as_deref().map(|b| lease.root.join(b));
        let live_matches_new =
            Package::load(&target, &tx.id).is_ok_and(|p| p.digest == tx.new_digest);
        if (tx.phase == PluginTxPhase::Swapping || tx.phase == PluginTxPhase::Completed)
            && live_matches_new
        {
            if tx.phase != PluginTxPhase::Completed {
                tx.phase = PluginTxPhase::Completed;
                let _ = write_json(&path, &tx);
            }
            if let (Some(backup_name), Some(backup_dir), Some(old_digest)) =
                (&tx.backup, &backup, &tx.old_digest)
            {
                if Package::load(backup_dir, &tx.id).is_ok_and(|p| p.digest == *old_digest) {
                    let _ = record_completed_backup(
                        lease,
                        BackupRecord {
                            id: tx.id.clone(),
                            dir: backup_name.clone(),
                            digest: old_digest.clone(),
                            stamp: tx.stamp,
                        },
                    );
                }
            }
            if stage.exists() && check_dir(&stage).is_ok() {
                let _ = fs::remove_dir_all(&stage);
            }
            let _ = fs::remove_file(&path);
            continue;
        }
        if tx.phase != PluginTxPhase::RollingBack {
            tx.phase = PluginTxPhase::RollingBack;
            let _ = write_json(&path, &tx);
        }
        match (&backup, &tx.old_digest) {
            (Some(backup_dir), Some(old_digest)) => {
                let mut restored =
                    Package::load(&target, &tx.id).is_ok_and(|p| p.digest == *old_digest);
                if !restored
                    && backup_dir.is_dir()
                    && Package::load(backup_dir, &tx.id).is_ok_and(|p| p.digest == *old_digest)
                {
                    if target.exists() {
                        let displaced =
                            lease
                                .root
                                .join(format!(".displaced-{}-{}", tx.id, stamp()?));
                        fs::rename(&target, &displaced)?;
                        if let Err(e) = fs::rename(backup_dir, &target) {
                            let _ = fs::rename(&displaced, &target);
                            return Err(e.into());
                        }
                        let _ = fs::remove_dir_all(&displaced);
                    } else {
                        fs::rename(backup_dir, &target)?;
                    }
                    restored =
                        Package::load(&target, &tx.id).is_ok_and(|p| p.digest == *old_digest);
                }
                if restored {
                    if stage.exists() && check_dir(&stage).is_ok() {
                        let _ = fs::remove_dir_all(&stage);
                    }
                    let _ = fs::remove_file(&path);
                } else {
                    return Err(format!(
                        "plugin {} has an incomplete update; backup preserved",
                        tx.id
                    )
                    .into());
                }
            }
            _ => {
                if stage.exists() && check_dir(&stage).is_ok() {
                    let _ = fs::remove_dir_all(&stage);
                }
                let _ = fs::remove_file(&path);
            }
        }
    }
    Ok(())
}
pub(super) fn archive(dir: &Path) -> Result<PathBuf> {
    let root = dir.parent().ok_or("invalid path")?;
    let lease = InstallerLease::take(root)?;
    reconcile_transactions(&lease)?;
    check_dir(dir)?;
    let plugin_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid path")?
        .to_owned();
    let digest = id(&plugin_name)
        .then(|| Package::load(dir, &plugin_name).ok().map(|p| p.digest))
        .flatten();
    let now_stamp = stamp()?;
    let backup_name = format!(".backup-{plugin_name}-{now_stamp}");
    let backup = dir.with_file_name(&backup_name);
    fs::rename(dir, &backup)?;
    if let Some(digest) = digest {
        let _ = record_completed_backup(
            &lease,
            BackupRecord {
                id: plugin_name,
                dir: backup_name,
                digest,
                stamp: now_stamp,
            },
        );
        let _ = retain_backups(&lease);
    }
    Ok(backup)
}
fn stamp() -> Result<u128> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos())
}
impl Release {
    #[cfg(test)]
    fn install(self) -> Result<String> {
        self.install_checked(&AtomicBool::new(false))
    }
    fn install_checked(mut self, cancel: &AtomicBool) -> Result<String> {
        if self.require_pins && (self.source.sha256.is_none() || self.source.version.is_none()) {
            return Err("pinned plugin requires an exact version and SHA-256 pins".into());
        }
        verify(
            &self.source.sha256,
            &self.manifest,
            &self.script,
            self.styles.as_deref(),
        )?;
        self.source.digest = digest([
            &self.manifest,
            &self.script,
            self.styles.as_deref().unwrap_or_default(),
        ]);
        let lease = InstallerLease::take(&self.root)?;
        reconcile_transactions(&lease)?;
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".into());
        }
        let root = &self.root;
        let target = root.join(&self.source.id);
        let old_digest = if let Some(v) = &self.previous {
            let old = Package::load(&target, &self.source.id)?;
            if old.manifest.version != *v {
                return Err("installed source changed".into());
            }
            if let Some(expected_base) = &self.expected_base_digest {
                if old.digest != *expected_base {
                    return Err("installed package digest changed before update".into());
                }
            }
            let Some(old_source) = Entry::source(&target) else {
                return Err("installed source changed".into());
            };
            if old_source.repo != self.source.repo
                || old_source.id != self.source.id
                || normalized_branch(old_source.branch.as_deref())
                    != normalized_branch(self.source.branch.as_deref())
            {
                return Err("installed source changed".into());
            }
            if old_source.sha256.is_some()
                && (self.source.sha256.is_none() || self.source.version.is_none())
            {
                return Err("refusing to downgrade pinned plugin to an unpinned release".into());
            }
            Some(old.digest)
        } else {
            if target.try_exists()? {
                return Err("plugin ID already installed".into());
            }
            if fs::read_dir(root)?
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_str().is_some_and(id))
                .take(64)
                .count()
                >= 64
            {
                return Err("plugin limit reached".into());
            }
            None
        };
        let now_stamp = stamp()?;
        let stage_name = format!(".install-{now_stamp}");
        let stage = root.join(&stage_name);
        let backup_name = self
            .previous
            .is_some()
            .then(|| format!(".backup-{}-{now_stamp}", self.source.id));
        let backup_dir = backup_name.as_deref().map(|n| root.join(n));
        let tx_file = tx_path(root, &self.source.id);
        fs::create_dir(&stage)?;
        let result = (|| -> Result<()> {
            fs::write(stage.join("manifest.json"), self.manifest)?;
            fs::write(stage.join("main.lua"), self.script)?;
            fs::write(stage.join("source.json"), serde_json::to_vec(&self.source)?)?;
            if let Some(raw) = self.styles {
                fs::write(stage.join("styles.json"), raw)?
            }
            if self.previous.is_some() && target.join("data.json").try_exists()? {
                fs::write(
                    stage.join("data.json"),
                    read(&target.join("data.json"), DATA)?,
                )?;
            }
            let package = Package::load(&stage, &self.source.id)?;
            if package.digest != self.source.digest {
                return Err("staged package changed".into());
            }
            let compiler = Lua::new();
            compiler.set_memory_limit(16 * 1024 * 1024)?;
            compiler.sandbox(true)?;
            compiler
                .load(&package.script)
                .set_mode(mlua::ChunkMode::Text)
                .into_function()?;
            if cancel.load(Ordering::Acquire) {
                return Err("Cancelled".into());
            }
            let mut tx = PluginTx {
                id: self.source.id.clone(),
                phase: PluginTxPhase::Swapping,
                stage: stage_name.clone(),
                backup: backup_name.clone(),
                old_digest: old_digest.clone(),
                new_digest: self.source.digest.clone(),
                stamp: now_stamp,
            };
            write_json(&tx_file, &tx)?;
            if let Some(backup) = &backup_dir {
                check_dir(&target)?;
                fs::rename(&target, backup)?;
            }
            let publish = fs::rename(&stage, &target).and_then(|()| {
                let installed = Package::load(&target, &self.source.id)
                    .map_err(|e| std::io::Error::other(e.to_string()))?;
                if installed.digest != self.source.digest {
                    return Err(std::io::Error::other("installed package digest mismatch"));
                }
                Ok(())
            });
            if let Err(e) = publish {
                tx.phase = PluginTxPhase::RollingBack;
                let _ = write_json(&tx_file, &tx);
                if let (Some(backup), Some(old_digest)) = (&backup_dir, &old_digest) {
                    if target.exists() {
                        let _ = fs::remove_dir_all(&target);
                    }
                    if fs::rename(backup, &target).is_ok()
                        && Package::load(&target, &self.source.id)
                            .is_ok_and(|p| p.digest == *old_digest)
                    {
                        let _ = fs::remove_file(&tx_file);
                    }
                } else if !target.exists() {
                    let _ = fs::remove_file(&tx_file);
                }
                return Err(e.into());
            }
            tx.phase = PluginTxPhase::Completed;
            write_json(&tx_file, &tx)?;
            if let (Some(backup_name), Some(old_digest)) = (backup_name, old_digest) {
                let _ = record_completed_backup(
                    &lease,
                    BackupRecord {
                        id: self.source.id.clone(),
                        dir: backup_name,
                        digest: old_digest,
                        stamp: now_stamp,
                    },
                );
            }
            let _ = fs::remove_file(&tx_file);
            let _ = retain_backups(&lease);
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&stage);
        }
        result?;
        Ok(format!(
            "Installed {}. Review permissions under Installed.",
            self.source.name
        ))
    }
}
#[derive(Default)]
pub(super) struct Community {
    pub entries: Vec<Entry>,
    pub query: String,
    pub limit: usize,
    pub direct: String,
    pub versions: BTreeMap<String, Version>,
    pub message: String,
    job: Option<NetJob<Reply>>,
    pub updating: Option<String>,
    pub filtered: Vec<usize>,
    filter: Option<String>,
    pub failures: BTreeMap<String, String>,
    check_blocked: usize,
}
#[cfg(test)]
#[test]
fn staged_install_preserves_data_and_rejects_broken_updates() {
    let temp = super::tests::Temp::new();
    let root = temp.0.join("plugins");
    let release = |version: &str, previous: Option<&str>, script: &str| Release {
        root: root.clone(),
        source: Entry {
            id: "vault-pulse".into(),
            name: "Vault Pulse".into(),
            author: "test".into(),
            description: String::new(),
            repo: "owner/repo".into(),
            branch: None,
            sha256: None,
            version: None,
            digest: String::new(),
            haystack: String::new(),
        },
        manifest: include_str!("../../../../examples/plugins/vault-pulse/manifest.json")
            .replace("1.0.0", version),
        script: script.into(),
        styles: None,
        previous: previous.map(|v| Version::parse(v).unwrap()),
        expected_base_digest: None,
        require_pins: false,
    };
    let script = "function onload(v) end";
    let mut invalid = release("1.0.0", None, script);
    invalid.source.sha256 = Some(BTreeMap::from([
        ("manifest.json".into(), "0".repeat(64)),
        ("main.lua".into(), "1".repeat(64)),
    ]));
    assert!(invalid
        .install()
        .unwrap_err()
        .to_string()
        .contains("SHA-256 mismatch"));
    assert!(!root.exists());
    release("1.0.0", None, script).install().unwrap();
    let dir = root.join("vault-pulse");
    assert_eq!(
        Entry::source(&dir).unwrap().digest,
        Package::load(&dir, "vault-pulse").unwrap().digest
    );
    let raw = r#"{"storage":{"count":3}}"#;
    fs::write(dir.join("data.json"), raw).unwrap();
    assert!(release("2.0.0", None, script).install().is_err());
    assert!(release("2.0.0", Some("1.0.0"), "function broken(")
        .install()
        .is_err());
    assert_eq!(
        Package::load(&dir, "vault-pulse")
            .unwrap()
            .manifest
            .version
            .to_string(),
        "1.0.0"
    );
    release("2.0.0", Some("1.0.0"), script).install().unwrap();
    assert_eq!(read(&dir.join("data.json"), DATA).unwrap(), raw);
    let backup = archive(&dir).unwrap();
    assert!(!dir.exists());
    assert_eq!(read(&backup.join("data.json"), DATA).unwrap(), raw);
}

#[cfg(test)]
#[test]
fn journaled_update_reconciles_interrupted_rename_and_rejects_downgrade_or_drift() {
    let temp = super::tests::Temp::new();
    let root = temp.0.join("plugins");
    let script = "function onload(v) end";
    let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
    let manifest_for = |ver: &str| {
        include_str!("../../../../examples/plugins/vault-pulse/manifest.json").replace("1.0.0", ver)
    };
    let make_pinned = |ver: &str, previous: Option<&str>, base_digest: Option<String>| {
        let manifest = manifest_for(ver);
        Release {
            root: root.clone(),
            source: Entry {
                id: "vault-pulse".into(),
                name: "Vault Pulse".into(),
                author: "test".into(),
                description: String::new(),
                repo: "owner/repo".into(),
                branch: None,
                sha256: Some(BTreeMap::from([
                    ("manifest.json".into(), hash(&manifest)),
                    ("main.lua".into(), hash(script)),
                ])),
                version: Some(Version::parse(ver).unwrap()),
                digest: String::new(),
                haystack: String::new(),
            },
            manifest,
            script: script.into(),
            styles: None,
            previous: previous.map(|v| Version::parse(v).unwrap()),
            expected_base_digest: base_digest,
            require_pins: true,
        }
    };

    make_pinned("1.0.0", None, None).install().unwrap();
    let dir = root.join("vault-pulse");
    let v1_digest = Package::load(&dir, "vault-pulse").unwrap().digest;

    // Unpinned downgrade against a pinned installed plugin is refused.
    let mut downgrade = make_pinned("2.0.0", Some("1.0.0"), Some(v1_digest.clone()));
    downgrade.source.sha256 = None;
    downgrade.require_pins = false;
    assert!(downgrade.install().is_err());

    // Wrong expected base digest is refused without mutating the installed plugin.
    assert!(make_pinned("2.0.0", Some("1.0.0"), Some("0".repeat(64)))
        .install()
        .is_err());

    // Simulate interruption between renaming target -> backup and stage -> target.
    let stage_name = ".install-999";
    let backup_name = ".backup-vault-pulse-999";
    let stage = root.join(stage_name);
    fs::create_dir(&stage).unwrap();
    let v2_manifest = manifest_for("2.0.0");
    fs::write(stage.join("manifest.json"), &v2_manifest).unwrap();
    fs::write(stage.join("main.lua"), script).unwrap();
    let v2_digest = Package::load(&stage, "vault-pulse").unwrap().digest;
    fs::rename(&dir, root.join(backup_name)).unwrap();
    write_json(
        &tx_path(&root, "vault-pulse"),
        &PluginTx {
            id: "vault-pulse".into(),
            phase: PluginTxPhase::Swapping,
            stage: stage_name.into(),
            backup: Some(backup_name.into()),
            old_digest: Some(v1_digest.clone()),
            new_digest: v2_digest,
            stamp: 999,
        },
    )
    .unwrap();
    assert!(!dir.exists());

    // Reconciling under the installer lease restores v1 and removes the interrupted stage/tx.
    let lease = InstallerLease::take(&root).unwrap();
    reconcile_transactions(&lease).unwrap();
    drop(lease);
    assert_eq!(
        Package::load(&dir, "vault-pulse").unwrap().digest,
        v1_digest
    );
    assert!(!stage.exists());
    assert!(!tx_path(&root, "vault-pulse").exists());

    // Three completed updates keep only the two most recent validated backups.
    let mut prev_ver = "1.0.0".to_owned();
    let mut prev_digest = v1_digest;
    for next_ver in ["2.0.0", "3.0.0", "4.0.0"] {
        make_pinned(next_ver, Some(&prev_ver), Some(prev_digest))
            .install()
            .unwrap();
        prev_ver = next_ver.to_owned();
        prev_digest = Package::load(&dir, "vault-pulse").unwrap().digest;
    }
    let backup_count = fs::read_dir(&root)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(".backup-vault-pulse-"))
        })
        .count();
    assert_eq!(backup_count, 2);
}
impl Community {
    pub(super) fn prepare_check(&mut self, sources: &[&Entry]) -> Option<Request> {
        if self.busy() {
            return None;
        }
        self.versions.clear();
        self.failures.clear();
        let mut eligible = Vec::new();
        for &source in sources {
            let candidate = self
                .entries
                .iter()
                .find(|e| e.id == source.id && e.repo == source.repo);
            match check_candidate(source, candidate) {
                Ok(entry) => eligible.push(entry),
                Err(err) => {
                    self.failures.insert(source.id.clone(), err.to_string());
                }
            }
        }
        if eligible.is_empty() {
            self.check_blocked = 0;
            self.message = if sources.is_empty() {
                "No global plugins with update sources to check.".into()
            } else {
                format!("No versions checked: {} blocked.", self.failures.len())
            };
            None
        } else {
            self.check_blocked = self.failures.len();
            Some(Request::Check(eligible))
        }
    }

    fn finish_check(
        &mut self,
        results: BTreeMap<String, std::result::Result<Version, String>>,
    ) -> String {
        let blocked = self.check_blocked;
        let mut failed = 0;
        for (id, result) in results {
            match result {
                Ok(version) => {
                    self.versions.insert(id, version);
                }
                Err(err) => {
                    failed += 1;
                    self.failures.insert(id, err);
                }
            }
        }
        format!(
            "Version check: {} resolved, {blocked} blocked, {failed} failed.",
            self.versions.len()
        )
    }
    pub fn cancel(&mut self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::Release);
            self.message = "Cancelling…".into();
        }
    }
    pub fn filter(&mut self) {
        if self.filter.as_deref() == Some(&self.query) {
            return;
        }
        let q = self.query.trim().to_lowercase();
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.haystack.contains(&q).then_some(i))
            .collect();
        self.filter = Some(self.query.clone());
        self.limit = 50;
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn start(&mut self, req: Request) {
        if self.busy() {
            return;
        }
        self.message.clear();
        self.updating = match &req {
            Request::Install(plan) if plan.previous.is_some() => plan.expected_id.clone(),
            _ => None,
        };
        match NetJob::new(move |cancel| {
            req.execute(cancel)
                .unwrap_or_else(|e| Reply::Error(e.to_string()))
        }) {
            Ok(job) => self.job = Some(job),
            Err(e) => {
                self.message = e.to_string();
                self.updating = None
            }
        }
    }
    pub fn poll(
        &mut self,
        ctx: &Context,
        plugins: &mut BTreeMap<String, Plugin>,
        initialized: &mut bool,
        settings: &mut Extensions,
    ) {
        let Some(reply) = self.job.as_ref().and_then(|j| j.poll(ctx)) else {
            return;
        };
        let cancelled = self
            .job
            .take()
            .is_some_and(|j| j.cancel.load(Ordering::Acquire));
        if self.updating.take().is_some() {
            *initialized = false
        }
        if cancelled && !matches!(reply, Reply::Installed(..)) {
            self.message = "Cancelled".into();
            return;
        }
        self.message = match reply {
            Reply::Failed => "Registry job failed".into(),
            Reply::Error(e) => e.chars().take(512).collect(),
            Reply::List(list) => {
                self.versions.clear();
                self.failures.clear();
                self.check_blocked = 0;
                self.entries = list.entries;
                self.filter = None;
                format!(
                    "{} community plugins · {} skipped{}",
                    self.entries.len(),
                    list.skipped,
                    if list.offline {
                        " · offline cache"
                    } else {
                        ""
                    }
                )
            }
            Reply::Versions(v) => self.finish_check(v),
            Reply::Installed(id, message) => {
                self.versions.remove(&id);
                self.failures.remove(&id);
                let scope = format!("1:{id}");
                if let Some(p) = plugins.get_mut(&id).filter(|p| p.scope == scope) {
                    p.revoke();
                }
                if plugins.get(&id).is_some_and(|p| p.scope == scope) {
                    plugins.remove(&id);
                }
                settings.grants.remove(&scope);
                *initialized = false;
                message
            }
        }
    }
}
static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[test]
fn mixed_version_checks_preserve_local_rejections_for_one_run() {
    let source = |id: &str| Entry {
        id: id.into(),
        name: id.into(),
        author: "test".into(),
        description: String::new(),
        repo: format!("owner/{id}"),
        branch: None,
        sha256: None,
        version: None,
        digest: String::new(),
        haystack: String::new(),
    };
    let blocked = source("blocked");
    let good = source("good");
    let unavailable = source("unavailable");
    let mut remote = Community::default();
    remote.entries.push(Entry {
        branch: Some("different".into()),
        ..blocked.clone()
    });
    let Some(Request::Check(batch)) = remote.prepare_check(&[&blocked, &good, &unavailable]) else {
        panic!("eligible plugins must be checked");
    };
    assert_eq!(batch.len(), 2);
    assert!(batch.iter().all(|s| s.id != "blocked"));
    remote
        .failures
        .insert("install".into(), "invalid install plan".into());
    let summary = remote.finish_check(BTreeMap::from([
        (good.id.clone(), Ok(Version::new(2, 0, 0))),
        (unavailable.id.clone(), Err("offline".into())),
    ]));
    assert_eq!(summary, "Version check: 1 resolved, 1 blocked, 1 failed.");
    assert_eq!(remote.versions["good"], Version::new(2, 0, 0));
    assert!(remote.failures["blocked"].contains("branch"));
    assert_eq!(remote.failures["unavailable"], "offline");
    assert_eq!(remote.failures["install"], "invalid install plan");
    assert!(remote.prepare_check(&[&blocked]).is_none());
    assert_eq!(remote.message, "No versions checked: 1 blocked.");
    assert!(remote.versions.is_empty());
    assert_eq!(remote.failures.len(), 1);
    assert!(remote.prepare_check(&[]).is_none());
    assert_eq!(remote.check_blocked, 0);
    assert!(remote.failures.is_empty());
    assert!(!remote.busy());
}
