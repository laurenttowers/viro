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
        if name == "styles.json" && !pins.contains_key(name) {
            continue;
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
                p.contains_key("manifest.json")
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
pub(super) enum Request {
    Refresh(String, PathBuf),
    Check(Vec<Entry>),
    Install(
        String,
        Option<String>,
        Option<String>,
        PathBuf,
        Option<Version>,
        Option<Pins>,
        // The exact release the pins describe.
        Option<Version>,
    ),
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
                                            // A pinned registry entry names its release.
                                            let found = match (&e.sha256, &e.version) {
                                                (Some(_), Some(v)) => Ok(v.clone()),
                                                _ => latest(
                                                    client,
                                                    &e.repo,
                                                    e.branch.as_deref().unwrap_or("main"),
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
            Self::Install(repository, branch, expected, root, previous, sha256, pinned) => {
                let raw = versions(&client, &repository, branch.as_deref().unwrap_or("main"))?;
                // Pins describe one release; never check them against another.
                let version = choose(&raw, sha256.as_ref().and(pinned.as_ref()))?;
                if previous
                    .as_ref()
                    .is_some_and(|v| !version.cmp_precedence(v).is_gt())
                {
                    return Err(if sha256.is_some() {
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
                        "https://raw.githubusercontent.com/{repository}/{}/manifest.json",
                        branch.as_deref().unwrap_or("main")
                    ),
                    MANIFEST,
                )?;
                let identity: Identity = serde_json::from_str(&metadata)?;
                if !id(&identity.id) || expected.as_ref().is_some_and(|id| id != &identity.id) {
                    return Err("repository ID mismatch".into());
                }
                let base = format!("https://github.com/{repository}/releases/download/{version}");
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
                    repo: repository,
                    branch,
                    sha256,
                    version: Some(version.clone()),
                    digest: String::new(),
                    haystack: String::new(),
                };
                let id = source.id.clone();
                let release = Release {
                    root,
                    source,
                    manifest,
                    script,
                    styles: style,
                    previous,
                };
                let message = release.install_checked(cancel)?;
                Ok(Reply::Installed(id, message))
            }
        }
    }
}
pub(super) fn archive(dir: &Path) -> Result<PathBuf> {
    check_dir(dir)?;
    let backup = dir.with_file_name(format!(
        ".backup-{}-{}",
        dir.file_name().ok_or("invalid path")?.to_string_lossy(),
        stamp()?
    ));
    fs::rename(dir, &backup)?;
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
        let _guard = INSTALL.lock().map_err(|_| "installer unavailable")?;
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".into());
        }
        let root = &self.root;
        fs::create_dir_all(root)?;
        check_dir(root)?;
        let target = root.join(&self.source.id);
        if let Some(v) = &self.previous {
            let old = Package::load(&target, &self.source.id)?;
            if old.manifest.version != *v
                || Entry::source(&target)
                    .is_none_or(|e| e.repo != self.source.repo || e.id != self.source.id)
            {
                return Err("installed source changed".into());
            }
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
        }
        let stage = root.join(format!(".install-{}", stamp()?));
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
            let backup = if self.previous.is_some() {
                Some(archive(&target)?)
            } else {
                None
            };
            if let Err(e) = fs::rename(&stage, &target) {
                if let Some(old) = backup {
                    fs::rename(old, &target)?
                }
                return Err(e.into());
            }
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
impl Community {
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
            Request::Install(_, _, id, _, Some(_), _, _) => id.clone(),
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
            Reply::Versions(v) => {
                self.versions.clear();
                self.failures.clear();
                for (id, r) in v {
                    match r {
                        Ok(version) => {
                            self.versions.insert(id, version);
                        }
                        Err(e) => {
                            self.failures.insert(id, e);
                        }
                    }
                }
                format!("Update check complete · {} failed", self.failures.len())
            }
            Reply::Installed(id, message) => {
                let scope = format!("1:{id}");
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
pub(super) fn cleanup(root: &Path) {
    let Ok(_guard) = INSTALL.try_lock() else {
        return;
    };
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut backups: BTreeMap<String, Vec<(u128, PathBuf)>> = BTreeMap::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !entry.file_type().is_ok_and(|f| f.is_dir()) || check_dir(&entry.path()).is_err() {
            continue;
        }
        if name
            .strip_prefix(".install-")
            .is_some_and(|s| s.parse::<u128>().is_ok())
        {
            let _ = fs::remove_dir_all(entry.path());
        } else if let Some((plugin, stamp)) = name
            .strip_prefix(".backup-")
            .and_then(|s| s.rsplit_once('-'))
        {
            if let Ok(n) = stamp.parse::<u128>() {
                if id(plugin) {
                    backups
                        .entry(plugin.to_owned())
                        .or_default()
                        .push((n, entry.path()));
                }
            }
        }
    }
    for dirs in backups.values_mut() {
        dirs.sort_unstable_by_key(|d| std::cmp::Reverse(d.0));
        for (_, dir) in dirs.iter().skip(2) {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
