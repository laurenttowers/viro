use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;

pub(super) fn clean_display(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}
pub(super) fn digest(parts: [&str; 3]) -> String {
    let mut hash = Sha256::new();
    for s in parts {
        hash.update((s.len() as u64).to_be_bytes());
        hash.update(s.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

pub(super) const MANIFEST: u64 = 32 * 1024;
pub(super) const SCRIPT: u64 = 256 * 1024;
pub(super) const STYLE: u64 = 64 * 1024;
pub(super) const DATA: u64 = 128 * 1024;
const PERMISSIONS: [&str; 11] = [
    "ui.command",
    "ui.view",
    "ui.slot",
    "ui.notify",
    "ui.theme",
    "vault.read",
    "graph.read",
    "search.run",
    "navigation.open",
    "storage.private",
    "events.subscribe",
];

pub(super) fn id(s: &str) -> bool {
    (2..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !device(s)
}
fn device(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or_default().to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()))
}
pub(super) fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn entry() -> String {
    "main.lua".into()
}
#[derive(Clone, Deserialize, PartialEq)]
pub(super) struct Manifest {
    pub api_version: u8,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub min_viro_version: Version,
    pub author: String,
    pub description: String,
    pub category: String,
    #[serde(default = "entry")]
    pub entry: String,
    pub permissions: Vec<String>,
    #[serde(default)]
    pub settings: Vec<Setting>,
}
#[derive(Clone, Deserialize, PartialEq)]
pub(super) struct Setting {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub default: Json,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    #[serde(default)]
    pub options: Vec<String>,
}
impl Setting {
    pub fn accepts(&self, v: &Json) -> bool {
        match self.kind.as_str() {
            "toggle" => v.is_boolean(),
            "slider" => {
                matches!((self.min,self.max,v.as_f64()),(Some(a),Some(b),Some(x)) if a<b && a>=-1e9 && b<=1e9 && (a..=b).contains(&x) && self.step.is_none_or(|s|s>=1e-9&&s<=b-a))
            }
            "text" => v.as_str().is_some_and(|s| s.len() <= 2048),
            "color" => v.as_str().and_then(color).is_some(),
            "select" => {
                self.options.len() <= 64
                    && self.options.iter().all(|s| !s.is_empty() && s.len() <= 128)
                    && self.options.iter().any(|s| v == s)
            }
            "section" => v.is_null(),
            _ => false,
        }
    }
}
impl Manifest {
    pub fn parse(raw: &str, expected: Option<&str>) -> Result<Self> {
        if raw.len() > MANIFEST as usize {
            return Err("manifest exceeds size limit".into());
        }
        let m: Self = serde_json::from_str(raw)?;
        if m.api_version != 3
            || !id(&m.id)
            || expected.is_some_and(|x| x != m.id)
            || m.min_viro_version
                .cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION"))?)
                .is_gt()
            || [&m.name, &m.author, &m.category]
                .iter()
                .any(|s| !clean_display(s) || s.trim().is_empty() || s.len() > 128)
            || !clean_display(&m.description)
            || m.description.len() > 2048
            || !m.entry.strip_suffix(".lua").is_some_and(key)
            || device(&m.entry)
            || m.permissions.len() > PERMISSIONS.len()
            || m.permissions.iter().collect::<BTreeSet<_>>().len() != m.permissions.len()
            || m.permissions
                .iter()
                .any(|p| !PERMISSIONS.contains(&p.as_str()))
            || m.settings.len() > 64
        {
            return Err("invalid or incompatible API 3 manifest".into());
        }
        let mut seen = BTreeSet::new();
        for s in &m.settings {
            if !key(&s.id)
                || !seen.insert(&s.id)
                || !clean_display(&s.label)
                || !clean_display(&s.description)
                || s.options.iter().any(|v| !clean_display(v))
                || s.label.trim().is_empty()
                || s.label.len() > 128
                || s.description.len() > 1024
                || !s.accepts(&s.default)
            {
                return Err(format!("invalid setting {}", s.id).into());
            }
        }
        Ok(m)
    }
    pub fn allows(&self, p: &str) -> bool {
        self.permissions.iter().any(|s| s == p)
    }
}

pub(super) fn color(s: &str) -> Option<Color32> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}
pub(super) type Styles = BTreeMap<String, Json>;
fn luminance(c: Color32) -> f64 {
    let channel = |v: u8| {
        let v = f64::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}
pub(super) fn apply(target: &mut Tokens, styles: &Styles) -> Result<()> {
    let mut p = *target;
    for (k, v) in styles {
        if k == "radius" {
            p.radius = v.as_u64().filter(|x| *x <= 32).ok_or("invalid radius")? as u8;
            continue;
        }
        let c = v.as_str().and_then(color).ok_or("invalid style color")?;
        match k.as_str() {
            "window" => p.window = c,
            "sidebar" => p.sidebar = c,
            "bg" => p.bg = c,
            "panel" => p.panel = c,
            "elevated" => p.elevated = c,
            "input" => p.input = c,
            "hover" => p.hover = c,
            "selected" => p.selected = c,
            "pressed" => p.pressed = c,
            "subtle" => p.subtle = c,
            "border" => p.border = c,
            "strong" => p.strong = c,
            "text" => p.text = c,
            "secondary" => p.secondary = c,
            "muted" => p.muted = c,
            "accent" => p.accent = c,
            "lavender" => p.lavender = c,
            "purple_bg" => p.purple_bg = c,
            "success" => p.success = c,
            "warning" => p.warning = c,
            "error" => p.error = c,
            "info" => p.info = c,
            _ => return Err("unknown style token".into()),
        }
    }
    for (a, b) in [(p.text, p.bg), (p.text, p.panel), (p.error, p.bg)] {
        let (a, b) = (luminance(a), luminance(b));
        if (a.max(b) + 0.05) / (a.min(b) + 0.05) < 3. {
            return Err("plugin style contrast below 3:1".into());
        }
    }
    *target = p;
    Ok(())
}
pub(super) fn styles(raw: &str, m: &Manifest) -> Result<Styles> {
    let s: Styles = serde_json::from_str(raw)?;
    if !s.is_empty() && !m.allows("ui.theme") {
        return Err("styles require ui.theme".into());
    }
    apply(&mut tokens(), &s)?;
    Ok(s)
}
pub(super) fn read(path: &Path, max: u64) -> Result<String> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > max {
        return Err("not a regular file or exceeds size limit".into());
    }
    let mut s = String::new();
    fs::File::open(path)?.take(max + 1).read_to_string(&mut s)?;
    if s.len() as u64 > max {
        return Err("file exceeds size limit".into());
    }
    Ok(s)
}
pub(super) fn optional(path: &Path, max: u64) -> Result<String> {
    if !path.try_exists()? {
        return Ok("{}".into());
    }
    read(path, max)
}
fn is_zero(v: &u64) -> bool {
    *v == 0
}
#[derive(Clone, Default, Deserialize, Serialize, PartialEq, Eq, Debug)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Data {
    pub storage: BTreeMap<String, Json>,
    pub settings: BTreeMap<String, Json>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub revision: u64,
}
use std::sync::{mpsc, OnceLock};
struct WriteDelta {
    base_revision: u64,
    storage: BTreeMap<String, Json>,
    settings: BTreeMap<String, Json>,
}
type WriteReply = std::result::Result<Data, String>;
type Ack = mpsc::Sender<WriteReply>;
type WriteJob = (PathBuf, WriteDelta, Ack);
fn persist_merged(dir: &Path, delta: &WriteDelta) -> Result<Data> {
    check_dir(dir)?;
    let lock_target = cache::plugin_data_lock(dir)?;
    let (_lease, _) = cache::acquire_wait(lock_target, Duration::from_secs(2))?;
    check_dir(dir)?;
    let data_path = dir.join("data.json");
    let mut disk: Data = serde_json::from_str(&optional(&data_path, DATA)?)?;
    for (k, v) in &delta.storage {
        disk.storage.insert(k.clone(), v.clone());
    }
    for (k, v) in &delta.settings {
        disk.settings.insert(k.clone(), v.clone());
    }
    disk.revision = disk.revision.max(delta.base_revision).saturating_add(1);
    let bytes = serde_json::to_vec(&disk)?;
    if bytes.len() > DATA as usize {
        return Err("data.json exceeds 128 KiB".into());
    }
    cache::replace(&data_path, |f| f.write_all(&bytes))?;
    Ok(disk)
}
fn writer(rx: mpsc::Receiver<WriteJob>) {
    while let Ok(first) = rx.recv() {
        let mut batch: BTreeMap<PathBuf, (WriteDelta, Vec<Ack>)> = BTreeMap::new();
        for (dir, delta, ack) in std::iter::once(first).chain(rx.try_iter()) {
            let (merged, acks) = batch.entry(dir).or_insert_with(|| {
                (
                    WriteDelta {
                        base_revision: 0,
                        storage: BTreeMap::new(),
                        settings: BTreeMap::new(),
                    },
                    Vec::new(),
                )
            });
            merged.base_revision = merged.base_revision.max(delta.base_revision);
            merged.storage.extend(delta.storage);
            merged.settings.extend(delta.settings);
            acks.push(ack);
        }
        for (dir, (delta, acks)) in batch {
            let result = persist_merged(&dir, &delta).map_err(|e| e.to_string());
            for ack in acks {
                let _ = ack.send(result.clone());
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Pending {
    pub dirty_since: Option<Instant>,
    latest_revision: u64,
    persisted_revision: u64,
    in_flight: Option<(u64, mpsc::Receiver<WriteReply>)>,
    storage_deltas: BTreeMap<String, (u64, Json)>,
    settings_deltas: BTreeMap<String, (u64, Json)>,
    failures: u32,
    retry_after: Option<Instant>,
    #[cfg(test)]
    pub writes: usize,
}
impl Pending {
    pub fn is_dirty(&self) -> bool {
        self.latest_revision > self.persisted_revision || self.in_flight.is_some()
    }
    #[cfg(test)]
    pub fn latest_revision(&self) -> u64 {
        self.latest_revision
    }
    #[cfg(test)]
    pub fn persisted_revision(&self) -> u64 {
        self.persisted_revision
    }
    #[cfg(test)]
    pub fn retry_after(&self) -> Option<Instant> {
        self.retry_after
    }
    pub fn mark_storage(&mut self, key: String, value: Json) {
        self.latest_revision = self.latest_revision.saturating_add(1);
        self.storage_deltas
            .insert(key, (self.latest_revision, value));
        self.dirty_since.get_or_insert_with(Instant::now);
        self.retry_after = None;
    }
    pub fn mark_setting(&mut self, key: String, value: Json) {
        self.latest_revision = self.latest_revision.saturating_add(1);
        self.settings_deltas
            .insert(key, (self.latest_revision, value));
        self.dirty_since.get_or_insert_with(Instant::now);
        self.retry_after = None;
    }
    fn backoff(failures: u32) -> Duration {
        let shift = failures.saturating_sub(1).min(5);
        Duration::from_millis(250u64.saturating_mul(1u64 << shift))
    }
    fn apply_ack(&mut self, sent_rev: u64, reply: WriteReply, p: &mut Package) -> Result<()> {
        match reply {
            Ok(disk) => {
                self.persisted_revision = self.persisted_revision.max(sent_rev);
                self.failures = 0;
                self.retry_after = None;
                self.storage_deltas.retain(|_, (rev, _)| *rev > sent_rev);
                self.settings_deltas.retain(|_, (rev, _)| *rev > sent_rev);
                p.data.revision = disk.revision;
                for (k, v) in disk.storage {
                    if !self.storage_deltas.contains_key(&k) {
                        p.data.storage.insert(k, v);
                    }
                }
                for (k, v) in disk.settings {
                    if !self.settings_deltas.contains_key(&k) {
                        p.data.settings.insert(k, v);
                    }
                }
                if self.persisted_revision >= self.latest_revision {
                    self.dirty_since = None;
                } else {
                    self.dirty_since.get_or_insert_with(Instant::now);
                }
                Ok(())
            }
            Err(err) => {
                // Keep dirty state until a write ack confirms persistence.
                self.dirty_since.get_or_insert_with(Instant::now);
                self.failures = self.failures.saturating_add(1);
                self.retry_after = Some(Instant::now() + Self::backoff(self.failures));
                Err(err.into())
            }
        }
    }
    pub fn flush(&mut self, p: &mut Package, ctx: Option<&Context>) -> Result<()> {
        if let Some((sent_rev, rx)) = self.in_flight.take() {
            if let Some(ctx) = ctx {
                match rx.try_recv() {
                    Ok(reply) => {
                        if let Err(e) = self.apply_ack(sent_rev, reply, p) {
                            if let Some(at) = self.retry_after {
                                ctx.request_repaint_after(
                                    at.saturating_duration_since(Instant::now()),
                                );
                            }
                            return Err(e);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        self.in_flight = Some((sent_rev, rx));
                        ctx.request_repaint_after(Duration::from_millis(100));
                        return Ok(());
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let res = self.apply_ack(sent_rev, Err("writer stopped".into()), p);
                        if let Some(at) = self.retry_after {
                            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
                        }
                        return res;
                    }
                }
            } else {
                let reply = rx
                    .recv()
                    .map_err(|_| "writer stopped".to_string())
                    .and_then(|r| r);
                self.apply_ack(sent_rev, reply, p)?;
            }
        }
        if self.latest_revision <= self.persisted_revision {
            self.dirty_since = None;
            return Ok(());
        }
        if let Some(ctx) = ctx {
            if let Some(at) = self.retry_after {
                let wait = at.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    ctx.request_repaint_after(wait);
                    return Ok(());
                }
            }
            if self.failures == 0 {
                let since = self.dirty_since.get_or_insert_with(Instant::now);
                let wait = Duration::from_millis(500).saturating_sub(since.elapsed());
                if !wait.is_zero() {
                    ctx.request_repaint_after(wait);
                    return Ok(());
                }
            }
        }
        let bytes = serde_json::to_vec(&p.data)?;
        if bytes.len() > DATA as usize {
            return Err("data.json exceeds 128 KiB".into());
        }
        let target_rev = self.latest_revision;
        let delta = WriteDelta {
            base_revision: p.data.revision,
            storage: self
                .storage_deltas
                .iter()
                .map(|(k, (_, v))| (k.clone(), v.clone()))
                .collect(),
            settings: self
                .settings_deltas
                .iter()
                .map(|(k, (_, v))| (k.clone(), v.clone()))
                .collect(),
        };
        static TX: OnceLock<std::result::Result<mpsc::Sender<WriteJob>, String>> = OnceLock::new();
        let tx = TX
            .get_or_init(|| {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("viro-plugin-data".into())
                    .spawn(move || writer(rx))
                    .map(|_| tx)
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let (ack, rx) = mpsc::channel();
        if tx.send((p.dir.clone(), delta, ack)).is_err() {
            self.failures = self.failures.saturating_add(1);
            self.retry_after = Some(Instant::now() + Self::backoff(self.failures));
            return Err("writer stopped".into());
        }
        #[cfg(test)]
        {
            self.writes += 1;
        }
        if let Some(ctx) = ctx {
            self.in_flight = Some((target_rev, rx));
            ctx.request_repaint_after(Duration::from_millis(100));
            Ok(())
        } else {
            let reply = rx
                .recv()
                .map_err(|_| "writer stopped".to_string())
                .and_then(|r| r);
            self.apply_ack(target_rev, reply, p)
        }
    }
}
// Reject junctions as well as symlinks, including redirected parent folders.
pub(super) fn check_dir(dir: &Path) -> Result<()> {
    for path in dir.ancestors().take(3) {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() {
            return Err("unsafe plugin directory".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("redirected plugin directory".into());
            }
        }
    }
    Ok(())
}
#[derive(Clone)]
pub(super) struct Package {
    pub manifest_raw: String,
    pub digest: String,
    pub manifest: Manifest,
    pub script: String,
    pub styles: Styles,
    pub dir: PathBuf,
    pub data: Data,
}
impl Package {
    #[cfg(test)]
    pub fn grant(&self) -> Grant {
        Grant {
            permissions: self.manifest.permissions.clone(),
            digest: self.digest.clone(),
        }
    }
    pub fn approved(&self, grant: Option<&Grant>) -> bool {
        grant.is_some_and(|g| g.permissions == self.manifest.permissions && g.digest == self.digest)
    }

    pub fn load(dir: &Path, name: &str) -> Result<Self> {
        check_dir(dir)?;
        let manifest_raw = read(&dir.join("manifest.json"), MANIFEST)?;
        let manifest = Manifest::parse(&manifest_raw, Some(name))?;
        let script = read(&dir.join(&manifest.entry), SCRIPT)?;
        let style_path = dir.join("styles.json");
        let raw = style_path
            .try_exists()?
            .then(|| read(&style_path, STYLE))
            .transpose()?;
        let styles = styles(raw.as_deref().unwrap_or("{}"), &manifest)?;
        let digest = digest([&manifest_raw, &script, raw.as_deref().unwrap_or_default()]);
        let data = serde_json::from_str(&optional(&dir.join("data.json"), DATA)?)?;
        Ok(Self {
            manifest_raw,
            digest,
            manifest,
            script,
            styles,
            dir: dir.into(),
            data,
        })
    }
}
