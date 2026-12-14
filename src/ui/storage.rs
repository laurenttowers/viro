//! Interactive author's storage. Only the GUI holding the workspace lease opens a Store.
use crate::cache;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Error, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub text: String,
    raw: String,
}

impl Snapshot {
    fn decode(raw: String) -> Self {
        let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        Self { text, raw }
    }

    fn edited(&self, text: &str) -> Self {
        let text = text.replace("\r\n", "\n");
        let original = self.raw.trim_start_matches('\u{feff}');
        let mut raw = self.raw[..self.raw.len() - original.len()].to_owned();
        if !original.contains("\r\n") {
            raw.push_str(&text);
        } else {
            // Keep line endings on both sides of an insertion/deletion, and
            // preserve the original break by position for edited lines.
            let lines: Vec<_> = original.split_inclusive('\n').collect();
            let edited: Vec<_> = text.split_inclusive('\n').collect();
            let suffix = lines
                .iter()
                .rev()
                .zip(edited.iter().rev())
                .take_while(|(a, b)| {
                    a.strip_suffix("\r\n")
                        .map_or(**a == **b, |s| Some(s) == b.strip_suffix('\n'))
                })
                .count();
            let first = lines[0].ends_with("\r\n");
            // Multiple edits can move a line within the middle of the file.
            // Use the content as an anchor when it has an unambiguous ending.
            let mut endings = std::collections::HashMap::new();
            if lines
                .iter()
                .any(|s| s.ends_with('\n') && !s.ends_with("\r\n"))
            {
                for line in &lines {
                    if let Some(body) = line.strip_suffix('\n') {
                        let crlf = body.ends_with('\r');
                        endings
                            .entry(body.strip_suffix('\r').unwrap_or(body))
                            .and_modify(|value| {
                                if *value != Some(crlf) {
                                    *value = None;
                                }
                            })
                            .or_insert(Some(crlf));
                    }
                }
            }
            for (i, line) in edited.iter().enumerate() {
                let Some(body) = line.strip_suffix('\n') else {
                    raw.push_str(line);
                    continue;
                };
                let old = if i >= edited.len() - suffix {
                    lines.len() - (edited.len() - i)
                } else {
                    i
                };
                let crlf = endings.get(body).copied().flatten().unwrap_or_else(|| {
                    lines
                        .get(old)
                        .filter(|s| s.ends_with('\n'))
                        .map_or(first, |s| s.ends_with("\r\n"))
                });
                raw.push_str(body);
                raw.push_str(if crlf { "\r\n" } else { "\n" });
            }
        }
        Self { raw, text }
    }
}

pub(super) struct Draft {
    pub name: String,
    pub base: Snapshot,
    pub text: String,
}

#[derive(Serialize, Deserialize)]
struct Record<'a> {
    name: std::borrow::Cow<'a, str>,
    base: std::borrow::Cow<'a, str>,
    text: std::borrow::Cow<'a, str>,
}

pub(super) struct Store {
    root: PathBuf,
    drafts: PathBuf,
    _lease: File,
    writes: Mutex<()>,
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, message.to_owned())
}

fn validate(name: &str) -> io::Result<()> {
    for part in name.split('/') {
        let device = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let reserved = matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n));
        if reserved
            || part.is_empty()
            || part.starts_with('.')
            || part.ends_with(['.', ' '])
            || part
                .chars()
                .any(|c| c.is_control() || "<>:\"\\|?*".contains(c))
            || part.encode_utf16().count() > 255
        {
            return Err(invalid(
                "Choose a visible, valid Windows filename and folder.",
            ));
        }
    }
    if !name.to_ascii_lowercase().ends_with(".md") {
        return Err(invalid("Use a Markdown filename ending in .md."));
    }
    Ok(())
}

fn check_entry(meta: fs::Metadata, dir: bool) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid("Cannot edit through a junction or reparse point."));
        }
    }
    if (dir && !meta.is_dir()) || (!dir && !meta.is_file()) {
        return Err(invalid("Expected an ordinary file or directory."));
    }
    Ok(())
}

struct Target {
    path: PathBuf,
    // Hold ancestors without delete sharing so they cannot be swapped for
    // junctions between validation and publication on Windows.
    #[cfg(windows)]
    _directories: Vec<File>,
}

impl Store {
    pub fn open(root: &Path) -> io::Result<Self> {
        Self::at(root, &cache::directory(root)?)
    }

    pub(super) fn at(root: &Path, local: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        check_entry(fs::symlink_metadata(&root)?, true)?;
        let local = local.canonicalize()?;
        if local.starts_with(&root) {
            return Err(invalid("Recovery storage must be outside the space."));
        }
        let key = Sha256::digest(root.as_os_str().to_ascii_lowercase().as_encoded_bytes());
        let drafts = local.join(format!("drafts-{key:x}"));
        let (lease, _) = cache::acquire(drafts.clone())?;
        match fs::create_dir(&drafts) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                check_entry(fs::symlink_metadata(&drafts)?, true)?
            }
            other => other?,
        }
        Ok(Self {
            root,
            drafts,
            _lease: lease,
            writes: Mutex::new(()),
        })
    }

    fn target(&self, name: &str) -> io::Result<Target> {
        validate(name)?;
        let mut path = self.root.clone();
        #[cfg(windows)]
        let mut directories = Vec::new();
        for part in name.split('/') {
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::*;
                let file = OpenOptions::new()
                    .access_mode(FILE_READ_ATTRIBUTES)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&path)?;
                check_entry(file.metadata()?, true)?;
                directories.push(file);
            }
            #[cfg(not(windows))]
            check_entry(fs::symlink_metadata(&path)?, true)?;
            path.push(part);
        }
        Ok(Target {
            path,
            #[cfg(windows)]
            _directories: directories,
        })
    }

    pub fn load(&self, name: &str) -> io::Result<Snapshot> {
        let target = self.target(name)?;
        check_entry(fs::symlink_metadata(&target.path)?, false)?;
        let raw = fs::read_to_string(&target.path).map_err(|e| {
            if e.kind() == ErrorKind::InvalidData {
                Error::new(
                    ErrorKind::InvalidData,
                    "This note uses a legacy encoding. Save a UTF-8 copy to edit it.",
                )
            } else {
                e
            }
        })?;
        Ok(Snapshot::decode(raw))
    }

    pub fn create(&self, name: &str, text: &str) -> io::Result<Snapshot> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let target = self.target(name)?;
        let snapshot = Snapshot::decode(text.to_owned());
        stage(&target.path, &snapshot.raw, |tmp| {
            publish_new(tmp, &target.path)
        })?;
        Ok(snapshot)
    }

    pub fn save(&self, name: &str, base: &Snapshot, text: &str) -> io::Result<Snapshot> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let target = self.target(name)?;
        let path = &target.path;
        check_entry(fs::symlink_metadata(path)?, false)?;
        // Check actual write access too: rename rights on a parent directory
        // alone must never let an author bypass a read-only note.
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::*;
            options
                .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let mut current = options.open(path)?;
        check_entry(current.metadata()?, false)?;
        if current.metadata()?.permissions().readonly() {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "The note is read-only.",
            ));
        }
        let next = base.edited(text);
        stage(path, &next.raw, |tmp| {
            let mut bytes = Vec::new();
            current.read_to_end(&mut bytes)?;
            if bytes != base.raw.as_bytes() || fs::read(path)? != bytes {
                return Err(Error::new(
                    ErrorKind::AlreadyExists,
                    "The file changed on disk. Review both versions before saving.",
                ));
            }
            replace_note(path, tmp, &bytes)
        })?;
        Ok(next)
    }

    fn draft_path(&self, name: &str) -> io::Result<PathBuf> {
        validate(name)?;
        check_entry(fs::symlink_metadata(&self.drafts)?, true)?;
        Ok(self
            .drafts
            .join(format!("{:x}.json", Sha256::digest(name.as_bytes()))))
    }

    pub fn checkpoint(&self, name: &str, base: &Snapshot, text: &str) -> io::Result<()> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.draft_path(name)?;
        let data = Record {
            name: name.into(),
            base: base.raw.as_str().into(),
            text: text.into(),
        };
        cache::replace(&path, |out| {
            let mut writer = io::BufWriter::new(out);
            serde_json::to_writer(&mut writer, &data)?;
            writer.flush()
        })
    }

    pub fn clear(&self, name: &str) -> io::Result<()> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        match fs::remove_file(self.draft_path(name)?) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub fn recover(&self) -> io::Result<Vec<Draft>> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let mut drafts = Vec::new();
        check_entry(fs::symlink_metadata(&self.drafts)?, true)?;
        for entry in fs::read_dir(&self.drafts)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            check_entry(fs::symlink_metadata(&path)?, false)?;
            let record: Record<'_> = serde_json::from_slice(&fs::read(&path)?).map_err(|_| {
                Error::new(
                    ErrorKind::InvalidData,
                    format!("Unreadable recovery file: {}", path.display()),
                )
            })?;
            if self.draft_path(&record.name)? != path {
                return Err(invalid("Unexpected recovery filename."));
            }
            drafts.push(Draft {
                name: record.name.into_owned(),
                base: Snapshot::decode(record.base.into_owned()),
                text: record.text.into_owned(),
            });
        }
        drafts.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(drafts)
    }
}

fn stage(path: &Path, raw: &str, publish: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    use std::hash::{BuildHasher, RandomState};
    let tmp = path.with_file_name(format!(
        ".viro-{:016x}.tmp",
        RandomState::new().hash_one(path)
    ));
    let mut file = File::create_new(&tmp)?;
    let written = file.write_all(raw.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| publish(&tmp));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(windows)]
fn publish_new(tmp: &Path, path: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
    let (from, to) = (wide(tmp), wide(path));
    // SAFETY: both buffers remain live and NUL-terminated through the call.
    // Omitting MOVEFILE_REPLACE_EXISTING gives atomic no-overwrite semantics.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(not(windows))]
// A link publishes a complete file, and fails atomically on a name collision.
fn publish_new(tmp: &Path, path: &Path) -> io::Result<()> {
    fs::hard_link(tmp, path)?;
    let _ = fs::remove_file(tmp);
    Ok(())
}

#[cfg(not(windows))]
fn replace_note(path: &Path, tmp: &Path, _: &[u8]) -> io::Result<()> {
    fs::set_permissions(tmp, fs::metadata(path)?.permissions())?;
    fs::rename(tmp, path)
}

#[cfg(windows)]
fn replace_note(path: &Path, tmp: &Path, expected: &[u8]) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let backup = tmp.with_extension("bak");
    if backup.try_exists()? {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            "Backup path already in use.",
        ));
    }
    let (old, new, bak) = (wide(path), wide(tmp), wide(&backup));
    // SAFETY: all three paths are validated, NUL-terminated, and owned for
    // the duration of this synchronous call. Require ACL preservation.
    let ok = unsafe {
        ReplaceFileW(
            old.as_ptr(),
            new.as_ptr(),
            bak.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if ok == 0 {
        let error = Error::last_os_error();
        // ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 can leave the original at
        // the backup path. Restore without overwriting a concurrent create.
        if backup.exists() {
            if !path.exists() && publish_new(&backup, path).is_ok() {
                return Err(error);
            }
            return Err(Error::new(
                error.kind(),
                format!("{error}. Previous file preserved at {}", backup.display()),
            ));
        }
        return Err(error);
    }
    // Editors can rename a different file over the open handle even with
    // write sharing denied. Never discard the displaced version in that race.
    if fs::read(&backup).as_deref().ok() != Some(expected) {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            format!(
                "Concurrent replacement. Disk version preserved at {}",
                backup.display()
            ),
        ));
    }
    let _ = fs::remove_file(backup);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    fn setup() -> (Fixture, Store) {
        let f = Fixture::new();
        let root = f.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Store::at(&root, &f.0).unwrap();
        (f, store)
    }

    #[test]
    fn round_trip_preserves_bom_mixed_breaks_unicode_and_final_newline() {
        let (_fixture, store) = setup();
        let name = "研究/Árbol.md";
        fs::create_dir(store.root.join("研究")).unwrap();
        let source = "\u{feff}# Árbol\r\ncafé\n💡\r\n";
        let base = store.create(name, source).unwrap();
        assert_eq!(base.text, "# Árbol\ncafé\n💡\n");
        store.save(name, &base, &base.text).unwrap();
        assert_eq!(fs::read_to_string(store.root.join(name)).unwrap(), source);
        let next = store.save(name, &base, "# Árbol\n茶\n💡\nend").unwrap();
        assert_eq!(next.raw, "\u{feff}# Árbol\r\n茶\n💡\r\nend");
        assert_eq!(store.load(name).unwrap(), next);
        assert_eq!(fs::read_dir(store.root.join("研究")).unwrap().count(), 1);
    }

    #[test]
    fn separated_edits_keep_mixed_endings_and_opaque_markdown() {
        let base =
            Snapshot::decode("\u{feff}---\r\na: b\n---\r\n<!-- keep  -->\n# Old\r\nbody".into());
        let changed = base.edited("---\na: b\n---\nextra\n<!-- keep  -->\n# Old\nbody!");
        assert_eq!(
            changed.raw,
            "\u{feff}---\r\na: b\n---\r\nextra\n<!-- keep  -->\n# Old\r\nbody!"
        );
    }
    #[test]
    fn competing_writer_and_external_change_leave_draft_recoverable() {
        let (fixture, store) = setup();
        let root = store.root.clone();
        assert!(Store::at(&root, &fixture.0).is_err());
        let name = "draft.md";
        let base = store.create(name, "\u{feff}disk\r\n").unwrap();
        store.checkpoint(name, &base, "older").unwrap();
        store.checkpoint(name, &base, "mine").unwrap();
        fs::write(store.drafts.join("interrupted.tmp"), "{").unwrap();
        fs::write(root.join(name), "\u{feff}disk\n").unwrap();
        let err = store.save(name, &base, "mine").unwrap_err();
        assert_eq!(err.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read_to_string(root.join(name)).unwrap(),
            "\u{feff}disk\n"
        );
        fs::rename(root.join(name), root.join("renamed.md")).unwrap();
        assert_eq!(
            store.save(name, &base, "mine").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert!(!root.join(name).exists());
        drop(store);
        let store = Store::at(&root, &fixture.0).unwrap();
        let drafts = store.recover().unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].name, name);
        assert_eq!(drafts[0].base, base);
        assert_eq!(drafts[0].text, "mine");
        store.clear(name).unwrap();
        store.clear(name).unwrap();
        assert!(store.recover().unwrap().is_empty());
    }

    #[test]
    fn creation_and_concurrent_saves_cannot_clobber_one_another() {
        let (_fixture, store) = setup();
        let name = "a.md";
        let base = store.create(name, "initial").unwrap();
        assert_eq!(
            store.create(name, "overwrite").unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        let results = std::thread::scope(|scope| {
            let first = scope.spawn(|| store.save(name, &base, "first"));
            let second = scope.spawn(|| store.save(name, &base, "second"));
            [first.join().unwrap(), second.join().unwrap()]
        });
        let [a, b] = results;
        let (winner, loser) = if a.is_ok() { (a, b) } else { (b, a) };
        assert_eq!(winner.unwrap(), store.load(name).unwrap());
        assert_eq!(loser.unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_dir(&store.root).unwrap().count(), 1);
    }

    #[test]
    fn invalid_paths_and_invalid_utf8_are_refused() {
        let (_fixture, store) = setup();
        for name in [
            "../out.md",
            "C:/a.md",
            "/a.md",
            "a\\b.md",
            "a.md:fork.md",
            "a//b.md",
            "aux.md",
            "COM¹.txt.md",
            "Lpt1 .md",
            "CONIN$.md",
            "?.md",
            "bad. /a.md",
            ".hidden/a.md",
            ".md",
            "a.MDX",
        ] {
            assert_eq!(
                store.create(name, "").unwrap_err().kind(),
                ErrorKind::InvalidInput,
                "{name}"
            );
        }
        let path = store.root.join("legacy.md");
        for (bytes, expected) in [
            (vec![0xff, 0xfe, b'A', 0], "A"),
            (vec![0x93, b'A', 0x94], "“A”"),
        ] {
            fs::write(&path, &bytes).unwrap();
            let mut files = crate::parse::Files::new();
            crate::parse::refresh_index(&store.root, &mut files, &[], false).unwrap();
            assert_eq!(
                files["legacy.md"].data.as_ref().unwrap().0.source.as_ref(),
                expected
            );
            assert_eq!(
                store.load("legacy.md").unwrap_err().kind(),
                ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::write(store.root.join("empty-bom.md"), [0xff, 0xfe]).unwrap();
        assert_eq!(
            store.load("empty-bom.md").unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn read_only_and_interrupted_publication_preserve_the_original() {
        let (_fixture, store) = setup();
        let name = "protected.md";
        let base = store.create(name, "old").unwrap();
        let path = store.root.join(name);
        let old = fs::metadata(&path).unwrap().permissions();
        let mut denied = old.clone();
        denied.set_readonly(true);
        fs::set_permissions(&path, denied).unwrap();
        let result = store.save(name, &base, "new");
        fs::set_permissions(&path, old).unwrap();
        assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert!(stage(&path, "new", |_| Err(Error::other("interrupted"))).is_err());
        assert_eq!(store.load(name).unwrap(), base);
        assert_eq!(fs::read_dir(&store.root).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn race_during_replacement_retains_displaced_disk_version() {
        let (_fixture, store) = setup();
        let path = store.root.join("race.md");
        fs::write(&path, "concurrent edit").unwrap();
        let result = stage(&path, "mine", |tmp| replace_note(&path, tmp, b"base"));
        assert_eq!(result.unwrap_err().kind(), ErrorKind::AlreadyExists);
        let backup = fs::read_dir(&store.root)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "bak"))
            .unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), "concurrent edit");
        assert_eq!(fs::read_to_string(path).unwrap(), "mine");
    }
}
