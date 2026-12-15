use crate::layout::Saved;
use eframe::egui::Vec2;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(crate) struct Profile(String);
impl std::str::FromStr for Profile {
    type Err = &'static str;
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let s = raw.trim();
        if s.is_empty()
            || s.len() > 40
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err("use 1–40 letters, digits, dashes or underscores");
        }
        Ok(if s.eq_ignore_ascii_case("default") {
            Self::default()
        } else {
            Self(s.to_ascii_lowercase())
        })
    }
}
impl Profile {
    pub fn name(&self) -> &str {
        if self.0.is_empty() {
            "default"
        } else {
            &self.0
        }
    }
    fn file(&self, hash: u64) -> String {
        if self.0.is_empty() {
            format!("layout-{hash:016x}.bin")
        } else {
            format!("layout-{hash:016x}-{}.bin", self.0)
        }
    }
}
fn app_directory(vault: Option<&Path>) -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .canonicalize()
        .ok()?;
    let inside = |p: &Path| vault.is_some_and(|v| p.starts_with(v));
    if inside(&base) {
        return None;
    }
    let dir = base.join("viro");
    if vault.is_some() {
        fs::create_dir_all(&dir).ok()?;
    }
    let dir = dir.canonicalize().ok()?;
    if inside(&dir) {
        return None;
    }
    Some(dir)
}
pub(crate) fn plugins(root: &Path) -> Option<PathBuf> {
    Some(app_directory(Some(&root.canonicalize().ok()?))?.join("plugins"))
}
pub fn catalog(root: &Path) -> Option<PathBuf> {
    // An unavailable root may still use an existing catalog to recover. Never
    // create a storage directory if the vault identity is unknown.
    let vault = match root.canonicalize() {
        Ok(path) => Some(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    Some(app_directory(vault.as_deref())?.join("viro-vaults.json"))
}
/// The catalog location independent of any vault, used to pick the startup vault.
pub fn global_catalog() -> Option<PathBuf> {
    Some(app_directory(None)?.join("viro-vaults.json"))
}
/// Self-update preferences, shared by every vault.
pub fn updates() -> Option<PathBuf> {
    Some(app_directory(None)?.join("updates.json"))
}
fn location(root: &Path, profile: &Profile) -> Option<PathBuf> {
    let vault = root.canonicalize().ok()?;
    let dir = app_directory(Some(&vault))?;
    let hash = vault
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(1099511628211)
        });
    Some(dir.join(profile.file(hash)))
}
pub fn read(root: &Path, profile: &Profile) -> Option<Saved> {
    let path = location(root, profile)?;
    let mut f = std::io::BufReader::new(fs::File::open(path).ok()?);
    let mut map = Saved::new();
    let mut header = [0; 4];
    f.read_exact(&mut header).ok()?;
    if &header != b"ORG1" {
        return None;
    }
    loop {
        let mut len = [0; 2];
        if f.read_exact(&mut len).is_err() {
            break;
        }
        let mut name = vec![0; u16::from_le_bytes(len) as usize];
        f.read_exact(&mut name).ok()?;
        let mut value = [0; 9];
        f.read_exact(&mut value).ok()?;
        let p = Vec2::new(
            f32::from_le_bytes(value[..4].try_into().ok()?),
            f32::from_le_bytes(value[4..8].try_into().ok()?),
        );
        if p.is_finite() && p.length() < 1e7 {
            map.insert(String::from_utf8(name).ok()?, (p, value[8] != 0));
        }
    }
    Some(map)
}
// OS locks are released even if the previous process exited abnormally.
pub fn lease(root: &Path, profile: &Profile) -> std::io::Result<(fs::File, PathBuf)> {
    let path = workspace(root, profile)
        .ok_or_else(|| std::io::Error::other("Local layout unavailable"))?;
    acquire(path)
}
pub(crate) fn acquire(path: PathBuf) -> std::io::Result<(fs::File, PathBuf)> {
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(|e| {
        std::io::Error::other(format!(
            "Cannot acquire layout writer (another window may be open): {e}"
        ))
    })?;
    Ok((lock, path))
}

pub(crate) fn acquire_wait(
    path: PathBuf,
    timeout: std::time::Duration,
) -> std::io::Result<(fs::File, PathBuf)> {
    let lock_path = path.with_extension("lock");
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)?;
    let start = std::time::Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok((lock, path)),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < timeout => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    format!(
                        "Timed out waiting for OS lock {} (another window may be writing)",
                        lock_path.display()
                    ),
                ));
            }
            Err(fs::TryLockError::Error(e)) => return Err(e),
        }
    }
}

pub(crate) fn plugin_data_lock(dir: &Path) -> std::io::Result<PathBuf> {
    let canonical = dir.canonicalize()?;
    let hash = canonical
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(1099511628211)
        });
    let locks = {
        #[cfg(test)]
        {
            std::env::temp_dir().join("viro-test-locks")
        }
        #[cfg(not(test))]
        {
            let base = app_directory(None)
                .or_else(|| {
                    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                        .canonicalize()
                        .ok()?;
                    let viro = local.join("viro");
                    fs::create_dir_all(&viro).ok()?;
                    viro.canonicalize().ok()
                })
                .filter(|p| !p.starts_with(&canonical));
            match base {
                Some(b) => b.join("locks"),
                None => std::env::temp_dir().join("viro-locks"),
            }
        }
    };
    if locks.starts_with(&canonical) {
        return Err(std::io::Error::other(
            "Lock directory cannot reside inside plugin folder",
        ));
    }
    fs::create_dir_all(&locks)?;
    Ok(locks.join(format!("plugin-data-{hash:016x}.json")))
}

pub(crate) fn replace(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), n));
        match fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        // Only remove our own newly-created file. A cleanup failure cannot block retry.
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn save(root: &Path, profile: &Profile, map: Saved) -> std::io::Result<()> {
    let path =
        location(root, profile).ok_or_else(|| std::io::Error::other("Local layout unavailable"))?;
    replace(&path, |file| {
        let mut out = std::io::BufWriter::new(file);
        out.write_all(b"ORG1")?;
        for (name, (p, pin)) in map {
            if let Ok(n) = u16::try_from(name.len()) {
                out.write_all(&n.to_le_bytes())?;
                out.write_all(name.as_bytes())?;
                out.write_all(&p.x.to_le_bytes())?;
                out.write_all(&p.y.to_le_bytes())?;
                out.write_all(&[pin as u8])?
            }
        }
        out.flush()
    })
}
pub fn directory(root: &Path) -> std::io::Result<PathBuf> {
    location(root, &Profile::default())
        .and_then(|p| p.parent().map(Path::to_owned))
        .ok_or_else(|| std::io::Error::other("No safe local storage directory"))
}
pub fn workspace(root: &Path, profile: &Profile) -> Option<PathBuf> {
    Some(location(root, profile)?.with_extension("json"))
}
pub fn store(root: &Path, profile: &Profile, bytes: &[u8]) -> std::io::Result<()> {
    let path = workspace(root, profile)
        .ok_or_else(|| std::io::Error::other("Local layout unavailable"))?;
    replace(&path, |out| out.write_all(bytes))
}

#[test]
fn state_is_never_located_beneath_the_vault() {
    // Exercise only the path guard, without opening a vault file.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        assert!(location(Path::new(&local), &Profile::default()).is_none());
    }
    assert!(location(
        Path::new("tests/fixtures/does-not-exist"),
        &Profile::default()
    )
    .is_none());
}

#[test]
fn profiles_preserve_legacy_paths_and_never_accept_paths_as_names() {
    assert_eq!(
        "Default".parse::<Profile>().unwrap().file(1),
        "layout-0000000000000001.bin"
    );
    let p = "Study".parse::<Profile>().unwrap();
    assert_eq!(p.file(1), "layout-0000000000000001-study.bin");
    assert_ne!(p.file(1), p.file(2));
    for invalid in ["", "..", "D:", "a/b", "a\\b", "notes.json"] {
        assert!(invalid.parse::<Profile>().is_err());
    }
}
#[test]
fn single_writer_releases_after_session_closes() {
    let dir = crate::fixture::Fixture::new();
    let path = dir.0.join("session.json");
    let (first, _) = acquire(path.clone()).unwrap();
    assert!(acquire(path.clone()).is_err());
    drop(first);
    assert!(acquire(path).is_ok());
}
#[test]
fn failed_write_does_not_poison_the_next_attempt() {
    let dir = crate::fixture::Fixture::new();
    let file = dir.0.join("workspace.json");
    fs::write(&file, b"original").unwrap();
    let result = replace(&file, |out| {
        out.write_all(b"partial")?;
        Err(std::io::Error::other("simulated disk failure"))
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&file).unwrap(), b"original");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    replace(&file, |out| out.write_all(b"replacement")).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"replacement");
}
#[test]
fn acquire_wait_honors_timeout_and_releases_cleanly() {
    let dir = crate::fixture::Fixture::new();
    let path = dir.0.join("shared.json");
    let (held, _) = acquire(path.clone()).unwrap();
    let err = acquire_wait(path.clone(), std::time::Duration::from_millis(30)).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
    let waiter_path = path.clone();
    let handle = std::thread::spawn(move || {
        acquire_wait(waiter_path, std::time::Duration::from_secs(2)).is_ok()
    });
    std::thread::sleep(std::time::Duration::from_millis(40));
    drop(held);
    assert!(handle.join().unwrap());
    let lock_path = plugin_data_lock(&dir.0).unwrap();
    assert!(!lock_path.starts_with(&dir.0));
}
