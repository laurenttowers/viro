//! Local-only Snowflake XS. Package selection never grants permission for a vault.
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        Arc, Mutex,
    },
};
use tokenizers::Tokenizer;
type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
/// The native backend accepts only BERT-style INT8 encoders with CLS/L2 output.
struct ModelProfile {
    revision: &'static str,
    repo: &'static str,
    // Tokenizer first, then ONNX weights. Sizes are in bytes.
    files: [(&'static str, u64, &'static str); 2],
    query_prefix: &'static str,
    document_prefix: &'static str,
    dimensions: usize,
    limit: usize,
    overlap: usize,
    cls: i64,
    sep: i64,
    quantization: &'static str,
    pooling: &'static str,
    normalization: &'static str,
    version: u32,
}

const XS: ModelProfile = ModelProfile {
    revision: "d8c86521100d3556476a063fc2342036d45c106f",
    repo: "Snowflake/snowflake-arctic-embed-xs",
    files: [
        (
            "tokenizer.json",
            711649,
            "91f1def9b9391fdabe028cd3f3fcc4efd34e5d1f08c3bf2de513ebb5911a1854",
        ),
        (
            "onnx/model_int8.onnx",
            22972992,
            "e6aa5e656466a73d7c3111e9a3378bd13e5b93af30eaac2b3f13fd56692589a1",
        ),
    ],

    query_prefix: "Represent this sentence for searching relevant passages: ",
    document_prefix: "",
    dimensions: 384,
    limit: 512,
    overlap: 32,
    cls: 101,
    sep: 102,
    quantization: "int8",
    pooling: "cls",
    normalization: "l2",
    version: 2,
};

impl ModelProfile {
    // Preserve the existing XS v2 compatibility digest. Bump version if the
    // tokenization, prefixes, dimensions or special token IDs change.
    fn cache_seed(&self) -> Sha256 {
        Sha256::new()
            .chain_update(self.revision)
            .chain_update(format!(
                "xs-{}-{}-{}-{}-overlap{}-v{}",
                self.quantization,
                self.pooling,
                self.normalization,
                self.limit,
                self.overlap,
                self.version
            ))
    }
}
mod runtime;
pub const RUNTIME_BYTES: u64 = if cfg!(bundled_ort) { 20_944_382 } else { 0 };
pub const DOWNLOAD_BYTES: u64 = XS.files[0].1 + XS.files[1].1;
fn hash(b: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn check(p: &Path) -> R<()> {
    for a in p.ancestors() {
        match a.symlink_metadata() {
            Ok(m) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if m.file_attributes() & 1024 != 0 {
                        return Err("Reparse point in semantic storage".into());
                    }
                }
                if m.is_symlink() {
                    return Err("Symlink in semantic storage".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err(e)),
        }
    }
    Ok(())
}
fn base() -> R<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Local storage unavailable")?)
        .join("Viro");
    if !p.is_absolute() {
        return Err("Invalid local storage".into());
    }
    check(&p)?;
    Ok(p)
}
fn state(name: &str) -> R<PathBuf> {
    let p = base()?.join("semantic").join(name);
    check(&p)?;
    Ok(p)
}
fn model() -> R<PathBuf> {
    let p = base()?.join("models").join(XS.repo).join(XS.revision);
    check(&p)?;
    Ok(p)
}
fn lock(p: &Path) -> R<File> {
    acquire(p, None)
}
fn acquire(p: &Path, wait_for: Option<&Path>) -> R<File> {
    check(p)?;
    fs::create_dir_all(p.parent().ok_or("Missing parent")?).map_err(err)?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(p)
        .map_err(err)?;
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) => {
                let Some(root) = wait_for else {
                    return Err("Semantic storage busy; retry shortly".into());
                };
                permit(root)?;
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(err(e)),
        }
    }
}
fn atomic(p: &Path, b: &[u8]) -> R<()> {
    let tmp = PathBuf::from(format!("{}.writing", p.display()));
    check(&tmp)?;
    check(p)?;
    if tmp.exists() {
        fs::remove_file(&tmp).map_err(err)?
    }
    let mut f = File::create_new(&tmp).map_err(err)?;
    f.write_all(b).map_err(err)?;
    f.sync_all().map_err(err)?;
    drop(f);
    fs::rename(tmp, p).map_err(err)
}
fn read(p: &Path, max: u64) -> R<Vec<u8>> {
    check(p)?;
    let mut b = vec![];
    File::open(p)
        .map_err(err)?
        .take(max + 1)
        .read_to_end(&mut b)
        .map_err(err)?;
    if b.len() as u64 > max {
        return Err("Invalid file size".into());
    }
    Ok(b)
}
fn package(dir: &Path) -> R<[Vec<u8>; 2]> {
    let mut b = [vec![], vec![]];
    for (i, (name, size, digest)) in XS.files.iter().enumerate() {
        b[i] = read(&dir.join(name), *size)?;
        if b[i].len() as u64 != *size || hash(&b[i]) != *digest {
            return Err("Model verification failed".into());
        }
    }
    Ok(b)
}
pub fn installed() -> bool {
    model().and_then(|p| package(&p)).is_ok()
}
pub fn selected() -> bool {
    state("selected")
        .and_then(|p| read(&p, 64))
        .is_ok_and(|b| b == XS.revision.as_bytes())
}
pub fn select() -> R<()> {
    let _guard = lock(&state("package.lock")?)?;
    package(&model()?)?;
    atomic(&state("selected")?, XS.revision.as_bytes())
}
pub fn install(cancel: &AtomicBool, progress: impl Fn(u64)) -> R<()> {
    let _guard = lock(&state("package.lock")?)?;
    if cancel.load(Relaxed) {
        return Err("Cancelled".into());
    }
    let dir = model()?;
    if !installed() {
        let stage = dir.with_extension("partial");
        check(&stage)?;
        check(&stage.join("onnx"))?;
        fs::create_dir_all(stage.join("onnx")).map_err(err)?;
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_global(Some(std::time::Duration::from_secs(180)))
            .build()
            .new_agent();
        let mut total = 0;
        for (name, size, digest) in XS.files {
            if cancel.load(Relaxed) {
                return Err("Cancelled".into());
            }
            let path = stage.join(name);
            check(&path)?;
            if read(&path, size).is_ok_and(|b| hash(b) == digest) {
                total += size;
                progress(total);
                continue;
            }
            let mut res = agent
                .get(format!(
                    "https://huggingface.co/{}/resolve/{}/{name}",
                    XS.repo, XS.revision
                ))
                .call()
                .map_err(|_| "Model download failed")?;
            let mut r = res.body_mut().as_reader().take(size + 1);
            let mut data = Vec::new();
            let mut buf = [0; 32768];
            loop {
                if cancel.load(Relaxed) {
                    return Err("Cancelled".into());
                }
                let n = r.read(&mut buf).map_err(|_| "Download interrupted")?;
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                total += n as u64;
                progress(total)
            }
            if data.len() as u64 != size || hash(&data) != digest {
                return Err("Invalid model download".into());
            }
            atomic(&path, &data)?;
        }
        package(&stage)?;
        if cancel.load(Relaxed) {
            return Err("Cancelled".into());
        }
        if dir.exists() {
            // Preserve unrelated files in manually provisioned packages.
            check(&dir.join("onnx"))?;
            fs::create_dir_all(dir.join("onnx")).map_err(err)?;
            for (name, _, _) in XS.files {
                check(&dir.join(name))?;
                fs::rename(stage.join(name), dir.join(name)).map_err(err)?
            }
        } else {
            fs::rename(stage, &dir).map_err(err)?
        }
    }
    package(&dir)?;
    if cancel.load(Relaxed) {
        return Err("Cancelled".into());
    }
    atomic(&state("selected")?, XS.revision.as_bytes())
}
pub fn uninstall() -> R<()> {
    let _guard = lock(&state("package.lock")?)?;
    atomic(&state("selected")?, b"")?;
    for entry in
        fs::read_dir(state("selected")?.parent().ok_or("No semantic storage")?).map_err(err)?
    {
        let p = entry.map_err(err)?.path();
        if p.extension().is_some_and(|x| x == "permission")
            && p.file_stem()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.len() == 64 && x.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            atomic(&p, b"off")?
        }
    }
    for (name, size, digest) in XS.files {
        let p = model()?.join(name);
        if read(&p, size).is_ok_and(|b| hash(b) == digest) {
            fs::remove_file(p).map_err(err)?
        }
    }
    *ENGINE.lock().map_err(err)? = None;
    Ok(())
}
fn vault(root: &Path, ext: &str) -> R<PathBuf> {
    let key = hash(
        root.canonicalize()
            .map_err(|_| "Vault unavailable")?
            .as_os_str()
            .as_encoded_bytes(),
    );
    state(&format!("{key}.{ext}"))
}
fn mode(root: &Path) -> Vec<u8> {
    vault(root, "permission")
        .and_then(|p| read(&p, 64))
        .unwrap_or_default()
}
pub fn enabled(root: &Path) -> bool {
    selected() && matches!(mode(root).as_slice(), b"on" | b"paused")
}
pub fn paused(root: &Path) -> bool {
    mode(root) == b"paused"
}
pub fn configure(root: &Path, enable: bool, pause: bool) -> R<()> {
    let _guard = lock(&state("package.lock")?)?;
    if enable && !selected() {
        return Err("Choose the verified model first".into());
    }
    atomic(
        &vault(root, "permission")?,
        if !enable {
            b"off"
        } else if pause {
            b"paused"
        } else {
            b"on"
        },
    )
}
pub fn storage(root: &Path) -> u64 {
    ["vectors", "journal"]
        .iter()
        .filter_map(|ext| vault(root, ext).ok()?.metadata().ok())
        .map(|m| m.len())
        .sum()
}
pub fn clear(root: &Path) -> R<()> {
    let _guard = lock(&vault(root, "lock")?)?;
    for ext in ["vectors", "journal"] {
        let p = vault(root, ext)?;
        if p.exists() {
            fs::remove_file(p).map_err(err)?
        }
    }
    Ok(())
}
static DONE: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);
pub fn progress() -> (usize, usize) {
    (DONE.load(Relaxed), TOTAL.load(Relaxed))
}
thread_local! {static FLAG:RefCell<Option<Arc<AtomicBool>>>=const{RefCell::new(None)};}
pub fn with_cancel<T>(flag: Arc<AtomicBool>, f: impl FnOnce() -> T) -> T {
    let old = FLAG.replace(Some(flag));
    let out = f();
    FLAG.replace(old);
    out
}
fn cancelled() -> bool {
    FLAG.with_borrow(|v| v.as_ref().is_some_and(|f| f.load(Relaxed)))
}
fn permit(root: &Path) -> R<()> {
    if cancelled() || !selected() || mode(root) != b"on" {
        Err("Semantic indexing disabled, paused or cancelled".into())
    } else {
        Ok(())
    }
}
fn stamps() -> R<Vec<(u64, std::time::SystemTime)>> {
    XS.files
        .iter()
        .map(|(name, _, _)| {
            let path = model()?.join(name);
            check(&path)?;
            let m = path.metadata().map_err(err)?;
            Ok((m.len(), m.modified().map_err(err)?))
        })
        .collect()
}
struct Engine {
    stamp: Vec<(u64, std::time::SystemTime)>,
    tokenizer: Tokenizer,
    session: Session,
}
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
impl Engine {
    fn load() -> R<Self> {
        let stamp = stamps()?;
        let [tok, model] = package(&model()?)?;
        let mut tokenizer = Tokenizer::from_bytes(tok).map_err(err)?;
        tokenizer
            .with_truncation(None)
            .map_err(err)?
            .with_padding(None);
        let (dll, _guard) = runtime::locate()?;
        let env = ort::init_from(dll).map_err(err)?.build().map_err(err)?;
        let session = Session::builder(&env)
            .map_err(err)?
            .with_intra_threads(2)
            .map_err(err)?
            .commit_from_memory(&model)
            .map_err(err)?;
        Ok(Self {
            stamp,
            tokenizer,
            session,
        })
    }
    fn embed(&mut self, text: &str, query: bool) -> R<Vec<Vec<f32>>> {
        if text.trim().is_empty() || text.len() > 4 * 1024 * 1024 || text.contains('\0') {
            return Err("Invalid embedding input".into());
        }
        let ids = self.tokenizer.encode(text, false).map_err(err)?;
        let prefix = self
            .tokenizer
            .encode(
                if query {
                    XS.query_prefix
                } else {
                    XS.document_prefix
                },
                false,
            )
            .map_err(err)?;
        let width = XS
            .limit
            .checked_sub(2 + prefix.len())
            .filter(|&width| width > XS.overlap)
            .ok_or("Invalid model window")?;
        let mut out = vec![];
        let mut start = 0;
        while start < ids.len() {
            if cancelled() {
                return Err("Cancelled".into());
            }
            let end = (start + width).min(ids.len());
            let mut input = vec![XS.cls];
            input.extend(
                prefix
                    .get_ids()
                    .iter()
                    .chain(&ids.get_ids()[start..end])
                    .map(|&v| v as i64),
            );
            input.push(XS.sep);
            let n = input.len();
            let tensor = |v: Vec<i64>| Tensor::from_array(([1, n], v)).map_err(err);
            let result=self.session.run(ort::inputs!["input_ids"=>tensor(input)?,"attention_mask"=>tensor(vec![1;n])?,"token_type_ids"=>tensor(vec![0;n])?]).map_err(err)?;
            let (shape, data) = result
                .get("last_hidden_state")
                .ok_or("Unexpected ONNX output")?
                .try_extract_tensor::<f32>()
                .map_err(err)?;
            if **shape != [1, n as i64, XS.dimensions as i64] {
                return Err("Unexpected ONNX dimensions".into());
            }
            let mut v = data[..XS.dimensions].to_vec();
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            if !norm.is_finite() || norm <= 0. {
                return Err("Invalid vector".into());
            }
            for x in &mut v {
                *x /= norm
            }
            out.push(v);
            if end == ids.len() {
                break;
            }
            start = end - XS.overlap
        }
        if out.is_empty() {
            return Err("Empty token stream".into());
        }
        Ok(out)
    }
}

fn cosine(q: &[Vec<f32>], d: &[Vec<f32>]) -> f32 {
    q.iter()
        .flat_map(|a| {
            d.iter()
                .map(move |b| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>())
        })
        .fold(-1., f32::max)
}
const RECORD: usize = 32 + 4 + XS.dimensions * 4;
fn cache(path: &Path) -> HashMap<[u8; 32], Vec<Vec<f32>>> {
    let mut map = HashMap::new();
    if let Ok(b) = read(path, 512 * 1024 * 1024) {
        let mut records = b.as_chunks::<RECORD>().0.iter();
        while let Some(first) = records.next() {
            let mut key = [0; 32];
            key.copy_from_slice(&first[..32]);
            let remaining = |r: &[u8]| u32::from_le_bytes([r[32], r[33], r[34], r[35]]) as usize;
            let left = remaining(first);
            if left > records.len() {
                break;
            }
            let mut vectors = Vec::new();
            for (i, r) in std::iter::once(first)
                .chain(records.by_ref().take(left))
                .enumerate()
            {
                if r[..32] != key || remaining(r) != left - i {
                    break;
                }
                let v: Vec<_> = r[36..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|x| f32::from_le_bytes(*x))
                    .collect();
                if (v.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 0.001 {
                    vectors.push(v)
                }
            }
            if vectors.len() == left + 1 {
                map.insert(key, vectors);
            }
        }
    }
    map
}
fn record(k: &[u8; 32], windows: &[Vec<f32>]) -> Vec<u8> {
    let mut b: Vec<u8> = vec![];
    for (i, v) in windows.iter().enumerate() {
        b.extend_from_slice(k);
        b.extend(((windows.len() - i - 1) as u32).to_le_bytes());
        for x in v {
            b.extend(x.to_le_bytes())
        }
    }
    b
}
pub fn scores(root: &Path, query: &str, documents: &[String], related: bool) -> R<Vec<f32>> {
    score_snapshot(root, query, documents, related, false)
}

/// Only the cancellable desktop background job may wait for another writer.
/// Foreground lookups keep serving keyword matches during a rebuild.
pub(crate) fn index_scores(
    root: &Path,
    query: &str,
    documents: &[String],
    related: bool,
) -> R<Vec<f32>> {
    score_snapshot(root, query, documents, related, true)
}

fn score_snapshot(
    root: &Path,
    query: &str,
    documents: &[String],
    related: bool,
    background: bool,
) -> R<Vec<f32>> {
    permit(root)?;
    let _guard = acquire(&vault(root, "lock")?, background.then_some(root))?;
    permit(root)?;
    let path = vault(root, "vectors")?;
    let journal = vault(root, "journal")?;
    let mut engine = ENGINE.try_lock().map_err(|_| "Embedding worker busy")?;
    let current = stamps()?;
    if engine.as_ref().is_none_or(|e| e.stamp != current) {
        *engine = Some(Engine::load()?)
    }
    let engine = engine.as_mut().ok_or("Inference unavailable")?;
    let q = engine.embed(query, !related)?;
    let mut old = cache(&path);
    let resume = cache(&journal);
    if journal.exists() {
        let len = journal.metadata().map_err(err)?.len();
        if len
            != resume
                .values()
                .map(|w| (w.len() * RECORD) as u64)
                .sum::<u64>()
        {
            let valid: Vec<u8> = resume.iter().flat_map(|(k, w)| record(k, w)).collect();
            atomic(&journal, &valid)?
        }
    }
    old.extend(resume);
    let mut file = File::options()
        .append(true)
        .create(true)
        .open(&journal)
        .map_err(err)?;
    let mut used = std::collections::HashSet::new();
    let mut snapshot = vec![];
    let mut result = vec![];
    DONE.store(0, Relaxed);
    TOTAL.store(documents.len(), Relaxed);
    // File-backed consent checks must not dominate a warm cache scan.
    permit(root)?;
    let mut checked = std::time::Instant::now();
    let seed = XS.cache_seed();
    for (i, text) in documents.iter().enumerate() {
        if cancelled() {
            return Err("Cancelled".into());
        }
        if checked.elapsed() >= std::time::Duration::from_millis(100) {
            permit(root)?;
            checked = std::time::Instant::now();
        }
        let key: [u8; 32] = seed.clone().chain_update(text).finalize().into();
        let score = if let Some(v) = old.get(&key) {
            cosine(&q, v)
        } else {
            let windows = engine.embed(text, false)?;
            let s = cosine(&q, &windows);
            file.write_all(&record(&key, &windows)).map_err(err)?;
            old.insert(key, windows);
            s
        };
        if used.insert(key) {
            if let Some(v) = old.get(&key) {
                snapshot.extend(record(&key, v))
            }
        }
        result.push(score);
        DONE.store(i + 1, Relaxed)
    }
    drop(file);
    permit(root)?;
    if path.metadata().map_or(0, |m| m.len()) != snapshot.len() as u64
        || journal.metadata().map_err(err)?.len() != 0
    {
        atomic(&path, &snapshot)?
    }
    fs::remove_file(journal).map_err(err)?;
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xs_compatibility() {
        let original = Sha256::new()
            .chain_update(XS.revision)
            .chain_update("xs-int8-cls-l2-512-overlap32-v2");
        assert_eq!(XS.cache_seed().finalize(), original.finalize());
    }
    #[test]
    fn snapshot_rejects_partial_or_corrupt_windows() {
        let dir = std::env::temp_dir().join(format!("viro-xs-cache-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let p = dir.join("vectors");
        let mut v = vec![0.; XS.dimensions];
        v[0] = 1.;
        let bytes = record(&[2; 32], &[v.clone(), v]);
        fs::write(&p, &bytes).unwrap();
        assert_eq!(cache(&p)[&[2; 32]].len(), 2);
        fs::write(&p, &bytes[..bytes.len() - 1]).unwrap();
        assert!(cache(&p).is_empty());
        let mut broken = bytes;
        broken[36..40].copy_from_slice(&f32::NAN.to_le_bytes());
        fs::write(&p, broken).unwrap();
        assert!(cache(&p).is_empty());
        fs::remove_file(&p).unwrap();
        fs::remove_dir(dir).unwrap()
    }
    #[test]
    #[ignore = "requires locally installed XS and Windows ONNX Runtime"]
    fn real_xs() -> R<()> {
        let mut e = Engine::load()?;
        assert!(e.embed("", false).is_err());
        let q = e.embed("How to recover a lost password?", true)?;
        let a = e.embed("Reset credentials via account recovery", false)?;
        let b = e.embed("Banana fruit smoothie recipe", false)?;
        // Independent WordPiece lookup on tokenizer.json, Windows ORT 1.17 C API,
        // CLS and double-precision L2 normalization. Allow small INT8 kernel drift.
        for (v, expected) in [
            (
                &q[0],
                [
                    0.025431, -0.0160931, -0.0108112, 0.0587596, 0.011048, 0.0050535, -0.0483523,
                    -0.0544223,
                ],
            ),
            (
                &a[0],
                [
                    -0.01847, -0.008034, -0.0286116, 0.0036054, 0.0125553, -0.0185751, -0.1089324,
                    0.0169385,
                ],
            ),
        ] {
            assert_eq!(v.len(), 384);
            for (index, value) in [0, 1, 2, 3, 32, 111, 192, 383].into_iter().zip(expected) {
                assert!((v[index] - value).abs() < 0.005, "XS coordinate {index}");
            }
        }
        assert!((cosine(&q, &a) - 0.6807813).abs() < 0.01);
        assert!(cosine(&q, &a) > cosine(&q, &b));
        assert_eq!(e.embed(&"house ".repeat(600), false)?.len(), 2);
        Ok(())
    }
}
