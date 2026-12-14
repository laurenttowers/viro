//! Interactive author's storage. Only the GUI holding the workspace lease opens a Store.
use crate::cache;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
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

pub(super) struct BatchEdit {
    pub path: String,
    pub expected_base: Snapshot,
    pub new_text: String,
}

pub(super) struct BatchMove {
    pub from: String,
    pub to: String,
    pub expected_base: Snapshot,
    pub new_text: Option<String>,
}

#[derive(Default, Debug)]
pub(super) struct BatchOutcome {
    /// Committed paths (destination for a move). On failure see rollback_errors.
    pub applied: Vec<String>,
    pub skipped: Vec<(String, String)>,
    pub failed: Vec<(String, String)>,
    pub rolled_back: bool,
    pub rollback_errors: Vec<String>,
}

pub(super) struct Draft {
    pub name: String,
    pub base: Snapshot,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FailedDraft {
    pub path: PathBuf,
    pub claimed_name: Option<String>,
    pub error: String,
}

#[derive(Default)]
pub(super) struct Recovery {
    pub drafts: Vec<Draft>,
    pub failed: Vec<FailedDraft>,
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
    blocked: Mutex<BTreeMap<OsString, String>>,
}

fn draft_file_name(name: &str) -> String {
    format!("{:x}.json", Sha256::digest(name.as_bytes()))
}

fn journal_key(path: &Path) -> OsString {
    let name = path.file_name().unwrap_or(path.as_os_str());
    #[cfg(windows)]
    {
        name.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        name.to_os_string()
    }
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, message.to_owned())
}

pub(super) fn validate(name: &str) -> io::Result<()> {
    let parts: Vec<&str> = name.split('/').collect();
    let last = parts.len().saturating_sub(1);
    for (idx, part) in parts.iter().copied().enumerate() {
        let is_dir = idx < last;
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
        // Share parse::excluded_directory for folders; allow dot-prefixed
        // Markdown files with a non-empty stem (e.g. `.draft.md`) so authoring
        // matches indexing, while still rejecting bare `.md` / `..md`.
        let hidden_dir = is_dir && crate::parse::excluded_directory(std::ffi::OsStr::new(part));
        let bad_file_stem =
            !is_dir && part.len() >= 3 && part.to_ascii_lowercase().ends_with(".md") && {
                let stem = &part[..part.len() - 3];
                stem.is_empty() || stem.chars().all(|c| c == '.' || c == ' ')
            };
        if reserved
            || part.is_empty()
            || hidden_dir
            || bad_file_stem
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

fn check_entry(meta: &fs::Metadata, dir: bool) -> io::Result<()> {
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

fn check_visible_entry(meta: &fs::Metadata, dir: bool) -> io::Result<()> {
    check_entry(meta, dir)?;
    if crate::parse::is_hidden_metadata(meta) {
        return Err(invalid(if dir {
            "Cannot edit inside a hidden folder."
        } else {
            "Cannot edit a hidden file."
        }));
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
        check_entry(&fs::symlink_metadata(&root)?, true)?;
        let local = local.canonicalize()?;
        if local.starts_with(&root) {
            return Err(invalid("Recovery storage must be outside the space."));
        }
        let key = Sha256::digest(root.as_os_str().to_ascii_lowercase().as_encoded_bytes());
        let drafts = local.join(format!("drafts-{key:x}"));
        let (lease, _) = cache::acquire(drafts.clone())?;
        match fs::create_dir(&drafts) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                check_entry(&fs::symlink_metadata(&drafts)?, true)?
            }
            other => other?,
        }
        Ok(Self {
            root,
            drafts,
            _lease: lease,
            writes: Mutex::new(()),
            blocked: Mutex::new(BTreeMap::new()),
        })
    }

    fn target(&self, name: &str) -> io::Result<Target> {
        validate(name)?;
        let mut path = self.root.clone();
        #[cfg(windows)]
        let mut directories = Vec::new();
        for (depth, part) in name.split('/').enumerate() {
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::*;
                let file = OpenOptions::new()
                    .access_mode(FILE_READ_ATTRIBUTES)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&path)?;
                let meta = file.metadata()?;
                if depth == 0 {
                    check_entry(&meta, true)?;
                } else {
                    check_visible_entry(&meta, true)?;
                }
                directories.push(file);
            }
            #[cfg(not(windows))]
            {
                let meta = fs::symlink_metadata(&path)?;
                if depth == 0 {
                    check_entry(&meta, true)?;
                } else {
                    check_visible_entry(&meta, true)?;
                }
            }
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
        check_visible_entry(&fs::symlink_metadata(&target.path)?, false)?;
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

    pub fn blocked_reason(&self, name: &str) -> Option<String> {
        validate(name).ok()?;
        let key = OsString::from(draft_file_name(name));
        let blocked = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        blocked.get(&key).cloned()
    }

    fn check_unblocked(&self, name: &str) -> io::Result<()> {
        validate(name)?;
        let key = OsString::from(draft_file_name(name));
        let blocked = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(reason) = blocked.get(&key) {
            return Err(Error::new(ErrorKind::InvalidData, reason.clone()));
        }
        Ok(())
    }

    pub fn create(&self, name: &str, text: &str) -> io::Result<Snapshot> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        self.check_unblocked(name)?;
        let target = self.target(name)?;
        let snapshot = Snapshot::decode(text.to_owned());
        stage(&target.path, &snapshot.raw, |tmp| {
            publish_new(tmp, &target.path)
        })?;
        Ok(snapshot)
    }

    pub fn save(&self, name: &str, base: &Snapshot, text: &str) -> io::Result<Snapshot> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let next = base.edited(text);
        self.replace_locked(name, base, &next)?;
        Ok(next)
    }

    fn writable(&self, name: &str) -> io::Result<(Target, File)> {
        self.check_unblocked(name)?;
        let target = self.target(name)?;
        let path = &target.path;
        check_visible_entry(&fs::symlink_metadata(path)?, false)?;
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
        let current = options.open(path)?;
        let current_meta = current.metadata()?;
        check_visible_entry(&current_meta, false)?;
        if current_meta.permissions().readonly() {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "The note is read-only.",
            ));
        }
        Ok((target, current))
    }

    fn require_base(path: &Path, mut current: &File, base: &Snapshot) -> io::Result<()> {
        let mut bytes = Vec::new();
        current.read_to_end(&mut bytes)?;
        if bytes != base.raw.as_bytes() || fs::read(path)? != bytes {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "The file changed on disk. Review both versions before saving.",
            ));
        }
        Ok(())
    }

    fn replace_locked(&self, name: &str, base: &Snapshot, next: &Snapshot) -> io::Result<()> {
        let (target, current) = self.writable(name)?;
        let path = &target.path;
        stage(path, &next.raw, |tmp| {
            Self::require_base(path, &current, base)?;
            replace_note(path, tmp, base.raw.as_bytes())
        })
    }

    fn batch_target(&self, name: &str) -> io::Result<Target> {
        self.check_unblocked(name)?;
        if self.draft_path(name)?.try_exists()? {
            return Err(invalid("Resolve the saved recovery draft first."));
        }
        self.target(name)
    }

    fn vacant(&self, name: &str) -> io::Result<Target> {
        let target = self.batch_target(name).map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                invalid("Choose an existing visible destination folder.")
            } else {
                e
            }
        })?;
        match fs::symlink_metadata(&target.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(target),
            Err(e) => Err(e),
            Ok(_) => Err(Error::new(
                ErrorKind::AlreadyExists,
                "Destination already exists.",
            )),
        }
    }

    pub(super) fn check_destination(&self, name: &str) -> io::Result<()> {
        self.vacant(name).map(drop)
    }

    pub(super) fn batch_base(&self, name: &str) -> io::Result<Snapshot> {
        self.batch_target(name)?;
        self.writable(name)?;
        self.load(name)
    }

    /// Fail the entire batch on any conflict. The optional move is the final
    /// publication, so a failed edit never strands a note under a new name.
    pub(super) fn apply_batch(
        &self,
        edits: &[BatchEdit],
        movement: Option<&BatchMove>,
    ) -> BatchOutcome {
        self.batch_locked(edits, movement, |_| {})
    }

    fn batch_locked(
        &self,
        edits: &[BatchEdit],
        movement: Option<&BatchMove>,
        before: impl Fn(&str),
    ) -> BatchOutcome {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let mut result = BatchOutcome::default();
        let mut names = BTreeSet::new();
        let sources = edits
            .iter()
            .map(|e| (e.path.as_str(), &e.expected_base, Some(e.new_text.as_str())))
            .chain(movement.map(|m| (m.from.as_str(), &m.expected_base, m.new_text.as_deref())));
        for (name, base, _) in sources.clone() {
            let check = || -> io::Result<()> {
                self.batch_target(name)?;
                let (target, current) = self.writable(name)?;
                Self::require_base(&target.path, &current, base)
            };
            if !names.insert(name.to_lowercase()) {
                result
                    .skipped
                    .push((name.into(), "Duplicate batch path.".into()));
            } else if let Err(e) = check() {
                result.skipped.push((name.into(), e.to_string()));
            }
        }
        if let Some(m) = movement {
            if let Err(e) = self.check_destination(&m.to) {
                result.skipped.push((m.to.clone(), e.to_string()));
            }
        }
        if !result.skipped.is_empty() {
            return result;
        }

        let mut undo = Vec::new();
        for (path, base, text) in sources {
            let Some(text) = text else { continue };
            before(path);
            let next = base.edited(text);
            if let Err(e) = self.replace_locked(path, base, &next) {
                result.failed.push((path.into(), e.to_string()));
                break;
            }
            undo.push((path, base, next));
        }
        if result.failed.is_empty() {
            if let Some(m) = movement {
                before(&m.to);
                let current = undo
                    .last()
                    .filter(|(name, _, _)| *name == m.from)
                    .map_or(&m.expected_base, |(_, _, next)| next);
                let publish = || -> io::Result<()> {
                    let dest = self.vacant(&m.to)?;
                    let (source, handle) = self.writable(&m.from)?;
                    Self::require_base(&source.path, &handle, current)?;
                    publish_new(&source.path, &dest.path)
                };
                if let Err(e) = publish() {
                    result.failed.push((m.to.clone(), e.to_string()));
                }
            }
        }
        if result.failed.is_empty() {
            result.applied.extend(edits.iter().map(|e| e.path.clone()));
            result.applied.extend(movement.map(|m| m.to.clone()));
        } else if !undo.is_empty() {
            for (path, original, written) in undo.into_iter().rev() {
                // Restore exact bytes only if our version is still current.
                if let Err(e) = self.replace_locked(path, &written, original) {
                    result.rollback_errors.push(format!("{path}: {e}"));
                }
            }
            result.rolled_back = result.rollback_errors.is_empty();
        }
        result
    }

    fn draft_path(&self, name: &str) -> io::Result<PathBuf> {
        validate(name)?;
        check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
        Ok(self.drafts.join(draft_file_name(name)))
    }

    pub fn checkpoint(&self, name: &str, base: &Snapshot, text: &str) -> io::Result<()> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        self.check_unblocked(name)?;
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
        self.check_unblocked(name)?;
        match fs::remove_file(self.draft_path(name)?) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    fn read_record(&self, path: &Path) -> Result<Draft, FailedDraft> {
        let fail = |claimed_name: Option<String>, error: String| FailedDraft {
            path: path.to_path_buf(),
            claimed_name,
            error,
        };
        let meta = fs::symlink_metadata(path).map_err(|e| fail(None, e.to_string()))?;
        check_entry(&meta, false).map_err(|e| fail(None, e.to_string()))?;
        let bytes = fs::read(path).map_err(|e| fail(None, e.to_string()))?;
        let record: Record<'_> = serde_json::from_slice(&bytes).map_err(|_| {
            fail(
                None,
                format!("Unreadable recovery file: {}", path.display()),
            )
        })?;
        if let Err(e) = validate(&record.name) {
            return Err(fail(None, e.to_string()));
        }
        let expected = self.drafts.join(draft_file_name(&record.name));
        if journal_key(&expected) != journal_key(path) {
            return Err(fail(
                Some(record.name.into_owned()),
                format!("Unexpected recovery filename: {}", path.display()),
            ));
        }
        Ok(Draft {
            name: record.name.into_owned(),
            base: Snapshot::decode(record.base.into_owned()),
            text: record.text.into_owned(),
        })
    }

    pub fn recover(&self) -> io::Result<Recovery> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let mut drafts = Vec::new();
        let mut failed = Vec::new();
        let mut recovered_keys = BTreeSet::new();
        let mut blocked = BTreeMap::new();
        check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
        for entry in fs::read_dir(&self.drafts)? {
            let path = entry?.path();
            if path
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            match self.read_record(&path) {
                Ok(draft) => {
                    recovered_keys.insert(journal_key(&path));
                    drafts.push(draft);
                }
                Err(record) => {
                    let reason = format!(
                        "Recovery file was preserved and this note is blocked from editing. {}",
                        record.error
                    );
                    blocked.insert(journal_key(&record.path), reason);
                    failed.push(record);
                }
            }
        }
        for record in &failed {
            if let Some(name) = &record.claimed_name {
                let key = OsString::from(draft_file_name(name));
                if !recovered_keys.contains(&key) {
                    blocked.entry(key).or_insert_with(|| {
                        format!(
                            "Recovery file was preserved and this note is blocked from editing. {}",
                            record.error
                        )
                    });
                }
            }
        }
        drafts.sort_by(|a, b| a.name.cmp(&b.name));
        failed.sort_by(|a, b| a.path.cmp(&b.path));
        *self.blocked.lock().unwrap_or_else(|e| e.into_inner()) = blocked;
        Ok(Recovery { drafts, failed })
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
    if let Err(e) = fs::remove_file(tmp) {
        return Err(Error::new(
            e.kind(),
            format!(
                "Published {}, but could not remove {}: {e}",
                path.display(),
                tmp.display()
            ),
        ));
    }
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

    fn batch(store: &Store) -> (BatchEdit, BatchMove) {
        let edit = BatchEdit {
            path: "Ref.md".into(),
            expected_base: store.create("Ref.md", "\u{feff}[[Old]]\r\nbody\n").unwrap(),
            new_text: "[[New]]\nbody\n".into(),
        };
        let movement = BatchMove {
            from: "Old.md".into(),
            to: "New.md".into(),
            expected_base: store.create("Old.md", "\u{feff}a\nb\r\n").unwrap(),
            new_text: Some("abc\ndef\n".into()),
        };
        (edit, movement)
    }

    #[test]
    fn batch_preserves_each_files_bytes_and_supports_edits_without_a_move() {
        let (_f, store) = setup();
        let (edit, movement) = batch(&store);
        let result = store.apply_batch(&[edit], Some(&movement));
        assert_eq!(result.applied, ["Ref.md", "New.md"], "{result:?}");
        assert!(!store.root.join("Old.md").exists());
        let base = store.load("Ref.md").unwrap();
        assert_eq!(base.raw, "\u{feff}[[New]]\r\nbody\n");
        assert_eq!(store.load("New.md").unwrap().raw, "\u{feff}abc\ndef\r\n");
        let edit = BatchEdit {
            path: "Ref.md".into(),
            expected_base: base,
            new_text: "other\n".into(),
        };
        assert_eq!(store.apply_batch(&[edit], None).applied, ["Ref.md"]);
    }

    #[test]
    fn batch_rejects_stale_bytes_recovery_and_unsafe_or_occupied_destinations() {
        let (_f, store) = setup();
        let (edit, mut movement) = batch(&store);
        store.create("Taken.md", "untouched").unwrap();
        let apply = |m: &BatchMove| store.apply_batch(std::slice::from_ref(&edit), Some(m));
        for to in [
            "Taken.md",
            "con.md",
            ".hidden/x.md",
            "../x.md",
            "missing/x.md",
        ] {
            movement.to = to.into();
            assert_eq!(apply(&movement).skipped[0].0, to);
        }
        assert_eq!(store.load("Taken.md").unwrap().text, "untouched");
        movement.to = "New.md".into();
        store
            .checkpoint("Ref.md", &edit.expected_base, "draft")
            .unwrap();
        assert_eq!(apply(&movement).skipped[0].0, "Ref.md");
        store.clear("Ref.md").unwrap();
        fs::write(store.root.join("Old.md"), "a\nb\n").unwrap();
        assert_eq!(apply(&movement).skipped[0].0, "Old.md");
        assert_eq!(store.load("Ref.md").unwrap(), edit.expected_base);
        assert!(!store.root.join("New.md").exists());
    }

    #[test]
    fn batch_rolls_back_late_collision_and_never_undoes_an_external_edit() {
        for conflict in [false, true] {
            let (_f, store) = setup();
            let (edit, movement) = batch(&store);
            let result = store.batch_locked(std::slice::from_ref(&edit), Some(&movement), |path| {
                if path == "New.md" {
                    fs::write(store.root.join(path), "winner").unwrap();
                    if conflict {
                        fs::write(store.root.join("Ref.md"), "external").unwrap();
                    }
                }
            });
            assert!(result.applied.is_empty());
            assert_eq!(result.failed[0].0, "New.md");
            assert_eq!(result.rolled_back, !conflict);
            assert_eq!(result.rollback_errors.len(), usize::from(conflict));
            assert_eq!(
                store.load("Ref.md").unwrap().raw,
                if conflict {
                    "external"
                } else {
                    &edit.expected_base.raw
                }
            );
            assert_eq!(store.load("Old.md").unwrap(), movement.expected_base);
            assert_eq!(store.load("New.md").unwrap().text, "winner");
        }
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
        let recovered = store.recover().unwrap();
        assert!(recovered.failed.is_empty());
        let drafts = recovered.drafts;
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].name, name);
        assert_eq!(drafts[0].base, base);
        assert_eq!(drafts[0].text, "mine");
        store.clear(name).unwrap();
        store.clear(name).unwrap();
        let recovered = store.recover().unwrap();
        assert!(recovered.drafts.is_empty() && recovered.failed.is_empty());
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

    #[test]
    fn corrupt_journal_is_preserved_and_blocks_only_its_identity() {
        let (fixture, store) = setup();
        let root = store.root.clone();
        let good_base = store.create("good.md", "good disk").unwrap();
        let bad_base = store.create("bad.md", "bad disk").unwrap();
        let other_base = store.create("other.md", "other disk").unwrap();
        store
            .checkpoint("good.md", &good_base, "good draft")
            .unwrap();
        store.checkpoint("bad.md", &bad_base, "bad draft").unwrap();
        let bad_journal = store.draft_path("bad.md").unwrap();
        fs::write(&bad_journal, "{corrupt").unwrap();
        drop(store);

        let store = Store::at(&root, &fixture.0).unwrap();
        let recovered = store.recover().unwrap();
        assert_eq!(recovered.drafts.len(), 1);
        assert_eq!(recovered.drafts[0].name, "good.md");
        assert_eq!(recovered.drafts[0].text, "good draft");
        assert_eq!(recovered.failed.len(), 1);
        assert_eq!(recovered.failed[0].path, bad_journal);
        assert_eq!(fs::read_to_string(&bad_journal).unwrap(), "{corrupt");

        assert!(store.blocked_reason("bad.md").is_some());
        assert!(store.blocked_reason("good.md").is_none());
        assert!(store.blocked_reason("other.md").is_none());

        assert_eq!(
            store
                .checkpoint("bad.md", &bad_base, "overwrite")
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            store.clear("bad.md").unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            store
                .save("bad.md", &bad_base, "overwrite")
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            store.create("bad.md", "recreate").unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(fs::read_to_string(&bad_journal).unwrap(), "{corrupt");
        assert_eq!(store.load("bad.md").unwrap(), bad_base);

        // Unrelated notes remain writable and recoverable.
        store.save("good.md", &good_base, "good draft").unwrap();
        store.clear("good.md").unwrap();
        store
            .save("other.md", &other_base, "other updated")
            .unwrap();
        assert_eq!(store.load("other.md").unwrap().text, "other updated");
    }

    #[test]
    fn mismatched_journal_preserves_file_without_hiding_valid_drafts() {
        let (fixture, store) = setup();
        let root = store.root.clone();
        let good_base = store.create("good.md", "good disk").unwrap();
        store.create("slot.md", "slot disk").unwrap();
        store.create("claimed.md", "claimed disk").unwrap();
        store.create("other.md", "other disk").unwrap();
        store
            .checkpoint("good.md", &good_base, "good draft")
            .unwrap();

        let slot_journal = store.draft_path("slot.md").unwrap();
        fs::write(
            &slot_journal,
            r#"{"name":"claimed.md","base":"claimed disk","text":"misplaced"}"#,
        )
        .unwrap();
        let stray_journal = store.drafts.join("stray.json");
        fs::write(
            &stray_journal,
            r#"{"name":"good.md","base":"good disk","text":"stray"}"#,
        )
        .unwrap();
        drop(store);

        let store = Store::at(&root, &fixture.0).unwrap();
        let recovered = store.recover().unwrap();
        assert_eq!(recovered.drafts.len(), 1);
        assert_eq!(recovered.drafts[0].name, "good.md");
        assert_eq!(recovered.drafts[0].text, "good draft");
        assert_eq!(recovered.failed.len(), 2);

        assert!(store.blocked_reason("good.md").is_none());
        assert!(store.blocked_reason("other.md").is_none());
        assert!(store.blocked_reason("slot.md").is_some());
        assert!(store.blocked_reason("claimed.md").is_some());
        assert!(slot_journal.exists());
        assert!(stray_journal.exists());
    }

    #[test]
    fn missing_drafts_directory_fails_recovery_enumeration() {
        let (_fixture, store) = setup();
        fs::remove_dir(&store.drafts).unwrap();
        assert!(store.recover().is_err());
    }

    #[test]
    fn hidden_path_policy_matches_indexing_and_authoring() {
        let (_fixture, store) = setup();
        // Dot-prefixed Markdown files with non-empty stems are indexed and editable.
        let dot_base = store.create(".draft.md", "initial").unwrap();
        let mut files = crate::parse::Files::new();
        crate::parse::refresh_index(&store.root, &mut files, &[], false).unwrap();
        assert!(files.contains_key(".draft.md"));
        let saved = store.save(".draft.md", &dot_base, "updated").unwrap();
        assert_eq!(store.load(".draft.md").unwrap(), saved);

        // Dot-prefixed directories and bare `.md` remain rejected by both indexing and authoring.
        assert_eq!(
            store.create(".hidden/note.md", "").unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            store.create(".md", "").unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            store.create("..md", "").unwrap_err().kind(),
            ErrorKind::InvalidInput
        );

        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::{
                SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN,
            };
            let hidden_dir = store.root.join("secret");
            fs::create_dir(&hidden_dir).unwrap();
            let hidden_dir_note = hidden_dir.join("inside.md");
            fs::write(&hidden_dir_note, "hidden dir note").unwrap();
            let hidden_file = store.root.join("cloaked.md");
            fs::write(&hidden_file, "hidden file note").unwrap();

            for target in [&hidden_dir, &hidden_file] {
                let w = wide(target);
                let ok = unsafe { SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
                assert_ne!(ok, 0);
            }

            let mut indexed = crate::parse::Files::new();
            crate::parse::refresh_index(&store.root, &mut indexed, &[], false).unwrap();
            assert!(!indexed.contains_key("secret/inside.md"));
            assert!(!indexed.contains_key("cloaked.md"));
            assert!(indexed.contains_key(".draft.md"));

            assert_eq!(
                store.load("secret/inside.md").unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
            assert_eq!(
                store.create("secret/new.md", "x").unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
            assert_eq!(
                store.load("cloaked.md").unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
    }
}
