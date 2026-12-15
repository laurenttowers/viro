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
    pub(super) fn digest(&self) -> [u8; 32] {
        Sha256::digest(self.raw.as_bytes()).into()
    }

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
            let same = |(a, b): &(&&str, &&str)| {
                a.strip_suffix("\r\n")
                    .map_or(**a == **b, |s| Some(s) == b.strip_suffix('\n'))
            };
            let prefix = lines.iter().zip(edited.iter()).take_while(same).count();
            let suffix = lines
                .iter()
                .rev()
                .zip(edited.iter().rev())
                .take(lines.len().min(edited.len()) - prefix)
                .take_while(same)
                .count();
            // With as many lines as before, the changed lines were edited in
            // place, so each keeps the ending of the line it replaced.
            let in_place = lines.len() == edited.len();
            let first = lines[0].ends_with("\r\n");
            // Multiple edits can move a line within the middle of the file.
            // Use the content as an anchor when it has an unambiguous ending.
            let mut endings = std::collections::HashMap::new();
            if lines.len() != edited.len()
                && lines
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
                let tail = i >= edited.len() - suffix;
                let old = if tail {
                    lines.len() - (edited.len() - i)
                } else {
                    i
                };
                let by_position = || {
                    lines
                        .get(old)
                        .filter(|s| s.ends_with('\n'))
                        .map_or(first, |s| s.ends_with("\r\n"))
                };
                let crlf = if i < prefix || tail || in_place {
                    by_position()
                } else {
                    endings
                        .get(body)
                        .copied()
                        .flatten()
                        .unwrap_or_else(by_position)
                };
                raw.push_str(body);
                raw.push_str(if crlf { "\r\n" } else { "\n" });
            }
        }
        Self { raw, text }
    }

    /// Splice ordered, disjoint byte ranges of the normalized UTF-8 text.
    /// Only new bytes use the replacement's line endings. Walk CRLFs once.
    pub(super) fn splice(&self, edits: &[SpanEdit]) -> io::Result<Self> {
        let body = self.raw.trim_start_matches('\u{feff}');
        let mut breaks = body.match_indices("\r\n").peekable();
        let mut extra = 0;
        let mut raw_offset = |offset| {
            while breaks.peek().is_some_and(|(i, _)| *i < offset + extra) {
                breaks.next();
                extra += 1;
            }
            self.raw.len() - body.len() + offset + extra
        };
        let mut raw = String::with_capacity(self.raw.len());
        let (mut previous, mut cursor) = (0, 0);
        for edit in edits {
            if edit.span.start < previous || self.text.get(edit.span.clone()).is_none() {
                return Err(invalid("Invalid or overlapping batch edit."));
            }
            raw.push_str(&self.raw[cursor..raw_offset(edit.span.start)]);
            raw.push_str(&edit.replacement);
            cursor = raw_offset(edit.span.end);
            previous = edit.span.end;
        }
        raw.push_str(&self.raw[cursor..]);
        Ok(Self::decode(raw))
    }
}

#[derive(Clone)]
pub(super) struct SpanEdit {
    pub span: std::ops::Range<usize>,
    pub replacement: String,
}

pub(super) struct BatchEdit {
    pub path: String,
    /// None requires absence. A single create may be the final publication
    /// instead of a move, so rollback never needs to delete a user file.
    pub expected_base: Option<Snapshot>,
    pub edits: Vec<SpanEdit>,
}

pub(super) struct BatchMove {
    pub from: String,
    pub to: String,
    pub expected_base: Snapshot,
    pub edits: Vec<SpanEdit>,
}

#[derive(Debug)]
#[must_use]
pub(super) enum BatchOutcome {
    Committed {
        applied: Vec<String>,
        warning: Option<String>,
    },
    Aborted {
        conflicts: Vec<(String, String)>,
    },
    Failed {
        error: (String, String),
        restored: Vec<String>,
        still_modified: Vec<(String, String)>,
        warning: Option<String>,
    },
}

mod batch_recovery;
pub(super) use batch_recovery::Rollback;
use batch_recovery::{Intent, PlannedWrite};

const INTENT: &str = "batch.intent";
// A second JSON value makes even older single-record readers reject rollback.
const COMMITTED: &[u8] = b"\n{\"committed\":true}\n";

pub(super) struct BatchWarning {
    pub message: String,
    pub committed: bool,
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
    pub batch_warning: Option<BatchWarning>,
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

    pub(super) fn destination(&self, name: &str) -> io::Result<String> {
        let target = self.target(name)?;
        // target holds the checked ancestors against replacement on Windows.
        let parent = target
            .path
            .parent()
            .ok_or_else(|| invalid("Missing folder."))?
            .canonicalize()?;
        let dir = parent
            .strip_prefix(&self.root)
            .ok()
            .and_then(Path::to_str)
            .ok_or_else(|| invalid("Invalid destination folder."))?;
        let file = name.rsplit('/').next().unwrap_or(name);
        let canonical = if dir.is_empty() {
            file.to_owned()
        } else {
            format!("{}/{file}", dir.replace('\\', "/"))
        };
        self.vacant(&canonical)?;
        Ok(canonical)
    }

    pub(super) fn batch_base(&self, name: &str) -> io::Result<Snapshot> {
        let target = self.batch_target(name)?;
        if fs::symlink_metadata(&target.path)?.permissions().readonly() {
            return Err(invalid("The note is read-only."));
        }
        self.load(name)
    }

    /// Never replace an unresolved earlier intent.
    pub(super) fn check_intent(&self) -> io::Result<()> {
        check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
        let path = self.drafts.join(INTENT);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
            Ok(_) => Err(Error::other(format!(
                "A batch may have been interrupted. Resolve the record at {} to enable batches.",
                path.display()
            ))),
        }
    }

    pub(super) fn batch_warning(&self) -> Option<BatchWarning> {
        use io::{Seek, SeekFrom};
        let error = self.check_intent().err()?;
        let path = self.drafts.join(INTENT);
        let committed = || -> io::Result<bool> {
            check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
            check_entry(&fs::symlink_metadata(&path)?, false)?;
            let mut file = File::open(&path)?;
            let mut tail = [0; COMMITTED.len()];
            file.seek(SeekFrom::End(-(tail.len() as i64)))?;
            file.read_exact(&mut tail)?;
            Ok(tail == COMMITTED)
        };
        let committed = committed().unwrap_or(false);
        Some(BatchWarning {
            message: if committed {
                format!(
                    "The batch completed. Discard its leftover record at {} to enable batches.",
                    path.display()
                )
            } else {
                error.to_string()
            },
            committed,
        })
    }

    /// O(total file bytes) memory and journal space. Run on a worker. Calls
    /// progress(completed, total, next_path) under the writer lock before each
    /// publication. The callback must not reenter the store.
    pub(super) fn apply_batch(
        &self,
        edits: &[BatchEdit],
        movement: Option<&BatchMove>,
        mut progress: impl FnMut(usize, usize, &str),
    ) -> BatchOutcome {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let abort = |path: &str, e: Error| BatchOutcome::Aborted {
            conflicts: vec![(path.to_owned(), e.to_string())],
        };
        if let Err(e) = self.check_intent() {
            return abort(INTENT, e);
        }
        let mut conflicts = Vec::new();
        let mut names = BTreeSet::new();
        let mut writes = Vec::new();
        let mut create = None;
        let sources = edits
            .iter()
            .map(|e| (e.path.as_str(), e.expected_base.as_ref(), &e.edits))
            .chain(movement.map(|m| (m.from.as_str(), Some(&m.expected_base), &m.edits)));
        for (name, base, spans) in sources {
            let mut check = || -> io::Result<()> {
                if !names.insert(name.to_lowercase()) {
                    return Err(invalid("Duplicate batch path."));
                }
                if let Some(base) = base {
                    self.batch_target(name)?;
                    let (target, current) = self.writable(name)?;
                    Self::require_base(&target.path, &current, base)?;
                    if !spans.is_empty() {
                        writes.push((name, base, base.splice(spans)?));
                    }
                } else {
                    if movement.is_some() || create.is_some() {
                        return Err(invalid("Only one move or create is allowed per batch."));
                    }
                    self.vacant(name)?;
                    create = Some((name, Snapshot::decode(String::new()).splice(spans)?));
                }
                Ok(())
            };
            if let Err(e) = check() {
                conflicts.push((name.into(), e.to_string()));
            }
        }
        if let Some(m) = movement {
            match self.destination(&m.to) {
                Ok(path) if path == m.to => {}
                Ok(_) => {
                    conflicts.push((m.to.clone(), "Destination folder casing changed.".into()))
                }
                Err(e) => conflicts.push((m.to.clone(), e.to_string())),
            }
        }
        if !conflicts.is_empty() {
            return BatchOutcome::Aborted { conflicts };
        }

        let intent = self.drafts.join(INTENT);
        let journal = || -> io::Result<File> {
            let mut files: Vec<_> = writes
                .iter()
                .filter(|(path, _, _)| movement.is_none_or(|m| m.from != *path))
                .map(|(path, base, next)| PlannedWrite::edit(path, base, next))
                .collect();
            if let Some((path, next)) = &create {
                files.push(PlannedWrite::create(path, next));
            }
            if let Some(m) = movement {
                let next = writes
                    .last()
                    .filter(|(path, _, _)| *path == m.from)
                    .map_or(&m.expected_base, |(_, _, next)| next);
                files.push(PlannedWrite::movement(m, next));
            }
            let record = Intent::new(files);
            stage_with(
                &intent,
                |file| {
                    let mut writer = io::BufWriter::new(file);
                    serde_json::to_writer(&mut writer, &record)?;
                    writer.flush()?;
                    // Retain the original file and EOF position even if cleanup
                    // later fails because another process denies deletion.
                    writer.get_ref().try_clone()
                },
                |tmp| publish_new(tmp, &intent),
            )
        };
        let mut journal = match journal() {
            Ok(file) => file,
            Err(e) => return abort(INTENT, e),
        };

        let total = writes.len() + usize::from(movement.is_some() || create.is_some());
        let mut completed = 0;
        let mut publish = || -> Result<(), (String, String)> {
            for (path, base, next) in &writes {
                progress(completed, total, path);
                self.replace_locked(path, base, next)
                    .map_err(|e| (path.to_string(), e.to_string()))?;
                completed += 1;
            }
            if let Some(m) = movement {
                progress(completed, total, &m.to);
                let current = writes
                    .last()
                    .filter(|(name, _, _)| *name == m.from)
                    .map_or(&m.expected_base, |(_, _, next)| next);
                let publish_move = || -> io::Result<()> {
                    let dest = self.vacant(&m.to)?;
                    let (source, handle) = self.writable(&m.from)?;
                    Self::require_base(&source.path, &handle, current)?;
                    publish_new(&source.path, &dest.path)
                };
                publish_move().map_err(|e| (m.to.clone(), e.to_string()))?;
            } else if let Some((name, next)) = &create {
                progress(completed, total, name);
                self.vacant(name)
                    .and_then(|target| {
                        stage(&target.path, &next.raw, |tmp| {
                            publish_new(tmp, &target.path)
                        })
                    })
                    .map_err(|e| (name.to_string(), e.to_string()))?;
            }
            Ok(())
        };
        let cleanup = || {
            fs::remove_file(&intent).err().map(|e| {
                format!(
                    "Could not remove the batch record at {}. {e}",
                    intent.display()
                )
            })
        };
        if let Err(error) = publish() {
            let mut restored = Vec::new();
            let mut still_modified = Vec::new();
            // ReplaceFileW can succeed but fail backup verification after
            // an external rename. Leave the disputed file and record intact.
            if let Some((path, _, next)) = writes.get(completed) {
                if self.load(path).is_ok_and(|disk| disk == *next) {
                    still_modified.push((
                        path.to_string(),
                        "Publication could not be verified.".into(),
                    ));
                }
            }
            for (path, original, written) in writes[..completed].iter().rev() {
                // Restore exact bytes only if our version is still current.
                match self.replace_locked(path, written, original) {
                    Ok(()) => restored.push(path.to_string()),
                    Err(e) => still_modified.push((path.to_string(), e.to_string())),
                }
            }
            let warning = if still_modified.is_empty() {
                cleanup()
            } else {
                Some(format!(
                    "Review the retained batch record at {}.",
                    intent.display()
                ))
            };
            return BatchOutcome::Failed {
                error,
                restored,
                still_modified,
                warning,
            };
        }
        let mut applied: Vec<_> = edits
            .iter()
            .filter(|e| e.expected_base.is_none() || !e.edits.is_empty())
            .map(|e| e.path.clone())
            .collect();
        applied.extend(movement.map(|m| m.to.clone()));
        let warning = cleanup().map(|mut warning| {
            if let Err(e) = journal
                .write_all(COMMITTED)
                .and_then(|_| journal.sync_all())
            {
                warning.push_str(&format!(
                    " Could not mark the batch complete. Do not roll it back. {e}"
                ));
            }
            warning
        });
        BatchOutcome::Committed { applied, warning }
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
        Ok(Recovery {
            drafts,
            failed,
            batch_warning: self.batch_warning(),
        })
    }
}

fn stage(path: &Path, raw: &str, publish: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    stage_with(path, |file| file.write_all(raw.as_bytes()), publish)
}

fn temporary_path(path: &Path) -> PathBuf {
    use std::hash::{BuildHasher, RandomState};
    path.with_file_name(format!(
        ".viro-{:016x}.tmp",
        RandomState::new().hash_one(path)
    ))
}

fn stage_with<T>(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<T>,
    publish: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<T> {
    let tmp = temporary_path(path);
    let mut file = File::create_new(&tmp)?;
    let written = write(&mut file).and_then(|value| file.sync_all().map(|_| value));
    drop(file);
    let result = written.and_then(|value| publish(&tmp).map(|_| value));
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

    fn span(span: std::ops::Range<usize>, replacement: &str) -> SpanEdit {
        SpanEdit {
            span,
            replacement: replacement.into(),
        }
    }

    fn batch(store: &Store) -> (BatchEdit, BatchMove) {
        let edit = BatchEdit {
            path: "Ref.md".into(),
            expected_base: Some(store.create("Ref.md", "\u{feff}[[Old]]\r\nbody\n").unwrap()),
            edits: vec![span(2..5, "New")],
        };
        let movement = BatchMove {
            from: "Old.md".into(),
            to: "New.md".into(),
            expected_base: store.create("Old.md", "\u{feff}a\nb\r\n").unwrap(),
            edits: vec![span(0..1, "abc"), span(2..3, "def")],
        };
        (edit, movement)
    }

    #[test]
    fn batch_preserves_each_files_bytes_and_supports_edits_without_a_move() {
        let (_f, store) = setup();
        let (edit, movement) = batch(&store);
        let mut progress = Vec::new();
        let result = store.apply_batch(&[edit], Some(&movement), |done, total, _| {
            progress.push((done, total))
        });
        let BatchOutcome::Committed { applied, warning } = result else {
            panic!("{result:?}")
        };
        assert!(warning.is_none());
        assert_eq!(applied, ["Ref.md", "New.md"]);
        assert_eq!(progress, [(0, 3), (1, 3), (2, 3)]);
        assert!(!store.root.join("Old.md").exists());
        let base = store.load("Ref.md").unwrap();
        assert_eq!(base.raw, "\u{feff}[[New]]\r\nbody\n");
        assert_eq!(store.load("New.md").unwrap().raw, "\u{feff}abc\ndef\r\n");
        let edit = BatchEdit {
            path: "Ref.md".into(),
            edits: vec![span(0..base.text.len(), "other\n")],
            expected_base: Some(base),
        };
        let untouched = BatchEdit {
            path: "Unchanged.md".into(),
            expected_base: Some(store.create("Unchanged.md", "check only").unwrap()),
            edits: Vec::new(),
        };
        let result = store.apply_batch(&[edit, untouched], None, |_, _, _| {});
        assert!(matches!(result, BatchOutcome::Committed { applied, .. } if applied == ["Ref.md"]));
        assert_eq!(store.load("Ref.md").unwrap().raw, "\u{feff}other\n");
        assert!(!store.drafts.join(INTENT).exists());
    }

    #[test]
    fn splice_preserves_mixed_breaks_rejects_overlaps_and_invalid_utf8_offsets() {
        let base = Snapshot::decode("\u{feff}é\r\nb\nc\r\n".into());
        assert_eq!(base.edited("é\nc\nc\n").raw, "\u{feff}é\r\nc\nc\r\n");
        let next = base
            .splice(&[span(0..2, "c"), span(3..4, "c"), span(5..6, "é\nz")])
            .unwrap();
        assert_eq!(next.raw, "\u{feff}c\r\nc\né\nz\r\n");
        assert!(base.splice(&[span(1..2, "")]).is_err());
        assert!(base.splice(&[span(0..3, ""), span(2..3, "")]).is_err());
        assert!(base.splice(&[span(3..100, "")]).is_err());
    }

    #[test]
    fn create_requires_absence_even_at_publication() {
        let (_f, store) = setup();
        let (edit, _) = batch(&store);
        let create = BatchEdit {
            path: "New.md".into(),
            expected_base: None,
            edits: vec![span(0..0, "new")],
        };
        let edits = [edit, create];
        let result = store.apply_batch(&edits, None, |_, _, path| {
            if path == "New.md" {
                fs::write(store.root.join(path), "external").unwrap();
            }
        });
        assert!(matches!(result, BatchOutcome::Failed { restored, .. } if restored == ["Ref.md"]));
        assert_eq!(store.load("New.md").unwrap().raw, "external");
        assert!(matches!(
            store.apply_batch(&edits, None, |_, _, _| {}),
            BatchOutcome::Aborted { .. }
        ));
        let mut edits = edits;
        edits[1].path = "Fresh.md".into();
        assert!(matches!(
            store.apply_batch(&edits, None, |_, _, _| {}),
            BatchOutcome::Committed { .. }
        ));
        assert_eq!(store.load("Fresh.md").unwrap().raw, "new");
    }

    #[test]
    fn batch_rejects_stale_bytes_recovery_and_unsafe_or_occupied_destinations() {
        let (_f, store) = setup();
        let (edit, mut movement) = batch(&store);
        store.create("Taken.md", "untouched").unwrap();
        let conflict = |m: &BatchMove| {
            let result = store.apply_batch(std::slice::from_ref(&edit), Some(m), |_, _, _| {});
            let BatchOutcome::Aborted { conflicts } = result else {
                panic!("{result:?}")
            };
            conflicts[0].0.clone()
        };
        for to in [
            "Taken.md",
            "con.md",
            ".hidden/x.md",
            "../x.md",
            "missing/x.md",
        ] {
            movement.to = to.into();
            assert_eq!(conflict(&movement), to);
        }
        assert_eq!(store.load("Taken.md").unwrap().text, "untouched");
        movement.to = "New.md".into();
        let base = edit.expected_base.as_ref().unwrap();
        store.checkpoint("Ref.md", base, "draft").unwrap();
        assert_eq!(conflict(&movement), "Ref.md");
        store.clear("Ref.md").unwrap();
        fs::write(store.root.join("Old.md"), "a\nb\n").unwrap();
        assert_eq!(conflict(&movement), "Old.md");
        assert_eq!(&store.load("Ref.md").unwrap(), base);
        assert!(!store.root.join("New.md").exists());
    }

    #[test]
    fn interrupted_batch_is_reported_on_reopen_and_cannot_be_overwritten() {
        let (f, store) = setup();
        let (edit, movement) = batch(&store);
        let root = store.root.clone();
        let interrupted = std::panic::catch_unwind(|| {
            let _ = store.apply_batch(&[edit], Some(&movement), |done, _, _| {
                if done == 1 {
                    panic!("simulate interruption");
                }
            });
        });
        assert!(interrupted.is_err());
        drop(store);
        let store = Store::at(&root, &f.0).unwrap();
        let recovery = store.recover().unwrap();
        assert!(recovery.batch_warning.unwrap().message.contains(INTENT));
        let path = store.drafts.join(INTENT);
        let record = fs::read_to_string(&path).unwrap();
        let journal: serde_json::Value = serde_json::from_str(&record).unwrap();
        assert_eq!(journal["version"], 2);
        assert_eq!(
            journal["files"][0]["undo"]["Edit"]["original"],
            "\u{feff}[[Old]]\r\nbody\n"
        );
        assert!(!record.contains("[[New]]"));
        assert_eq!(
            journal["files"][0]["sha256"],
            format!(
                "{:x}",
                Sha256::digest(store.load("Ref.md").unwrap().raw.as_bytes())
            )
        );
        assert_eq!(journal["files"][1]["undo"]["Move"]["to"], "New.md");
        assert!(matches!(
            store.apply_batch(&[], Some(&movement), |_, _, _| {}),
            BatchOutcome::Aborted { .. }
        ));
        assert_eq!(fs::read_to_string(path).unwrap(), record);
        let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
        assert_eq!(report.restored, ["Ref.md"]);
        assert_eq!(
            store.load("Ref.md").unwrap().raw,
            "\u{feff}[[Old]]\r\nbody\n"
        );
        assert!(matches!(
            store.apply_batch(&[], Some(&movement), |_, _, _| {}),
            BatchOutcome::Committed { .. }
        ));
    }

    #[test]
    fn recovery_handles_both_sides_of_move_preserving_external_changes_and_missing_notes() {
        for moved in [false, true] {
            let (_f, store) = setup();
            let (edit, movement) = batch(&store);
            let other = BatchEdit {
                path: "Gone.md".into(),
                expected_base: Some(store.create("Gone.md", "a").unwrap()),
                edits: vec![span(0..1, "b")],
            };
            assert!(std::panic::catch_unwind(|| {
                let _ = store.apply_batch(&[edit, other], Some(&movement), |_, _, path| {
                    assert_ne!(path, "New.md", "simulate interruption before rename");
                });
            })
            .is_err());
            if moved {
                fs::rename(store.root.join("Old.md"), store.root.join("New.md")).unwrap();
            }
            // Same normalized text as the batch but an external EOL change.
            let changed = "\u{feff}[[New]]\nbody\n";
            fs::write(store.root.join("Ref.md"), changed).unwrap();
            fs::remove_file(store.root.join("Gone.md")).unwrap();
            let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
            assert_eq!(report.restored, ["Old.md"]);
            assert_eq!(report.movement.is_some(), moved);
            assert_eq!(report.lines.len(), 3);
            assert!(report.lines[1].contains("Missing"));
            assert!(report.lines[2].contains("Skipped"));
            assert_eq!(store.load("Ref.md").unwrap().raw, changed);
            assert_eq!(store.load("Old.md").unwrap(), movement.expected_base);
            assert!(!store.root.join("Gone.md").exists());
            assert!(!store.root.join("New.md").exists());
            assert!(store.check_intent().is_ok());
        }
    }

    #[test]
    fn untouched_move_without_source_edits_does_not_request_a_reload() {
        let (_f, store) = setup();
        let (_, mut movement) = batch(&store);
        movement.edits.clear();
        assert!(std::panic::catch_unwind(|| {
            let _ = store.apply_batch(&[], Some(&movement), |_, _, _| panic!("before move"));
        })
        .is_err());
        let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
        assert_eq!(report.lines.len(), 1);
        assert!(report.lines[0].contains("Not applied"));
        assert!(report.restored.is_empty() && report.movement.is_none());
        assert!(!report.retained);
        assert_eq!(store.load("Old.md").unwrap(), movement.expected_base);
    }

    #[test]
    fn skipped_move_keeps_rewritten_links_and_the_record_for_retry() {
        for reason in ["changed", "occupied", "protected", "missing"] {
            let (_f, store) = setup();
            let (edit, movement) = batch(&store);
            assert!(std::panic::catch_unwind(|| {
                let _ = store.apply_batch(&[edit], Some(&movement), |_, _, path| {
                    assert_ne!(path, "New.md");
                });
            })
            .is_err());
            let mut protected = BTreeSet::new();
            fs::rename(store.root.join("Old.md"), store.root.join("New.md")).unwrap();
            match reason {
                "changed" => fs::write(store.root.join("New.md"), "autosaved").unwrap(),
                "occupied" => fs::write(store.root.join("Old.md"), "unrelated").unwrap(),
                "missing" => fs::remove_file(store.root.join("New.md")).unwrap(),
                _ => {
                    protected.insert("new.md".into());
                }
            }
            let report = store.rollback_batch(&protected, |_, _| {}).unwrap();
            assert!(report.restored.is_empty(), "{reason}");
            assert!(report.retained && store.check_intent().is_err());
            assert!(report.lines[1].contains("Kept"));
            assert!(store.load("Ref.md").unwrap().text.contains("[[New]]"));
        }
    }

    #[test]
    fn retry_after_move_back_respects_open_copies_and_uppercase_hashes() {
        let (_f, store) = setup();
        let (edit, movement) = batch(&store);
        assert!(std::panic::catch_unwind(|| {
            let _ = store.apply_batch(&[edit], Some(&movement), |_, _, path| {
                assert_ne!(path, "New.md");
            });
        })
        .is_err());
        fs::rename(store.root.join("Old.md"), store.root.join("New.md")).unwrap();
        assert!(std::panic::catch_unwind(|| {
            let _ = store.rollback_batch(&BTreeSet::new(), |i, _| assert_eq!(i, 0));
        })
        .is_err());
        assert_eq!(store.load("Old.md").unwrap(), movement.expected_base);
        assert!(!store.root.join("New.md").exists());
        let report = store
            .rollback_batch(&BTreeSet::from(["ref.md".into()]), |_, _| {})
            .unwrap();
        assert!(report.retained && report.restored.is_empty());
        assert!(report.lines[0].contains("Not applied"));
        assert!(report.lines[1].contains("open draft"));
        assert!(store.load("Ref.md").unwrap().text.contains("[[New]]"));
        let path = store.drafts.join(INTENT);
        let mut journal: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let hash = &mut journal["files"][0]["sha256"];
        *hash = hash.as_str().unwrap().to_ascii_uppercase().into();
        fs::write(path, journal.to_string()).unwrap();
        let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
        assert_eq!(report.restored, ["Ref.md"]);
        assert!(!report.retained);
        assert!(store.load("Ref.md").unwrap().text.contains("[[Old]]"));
    }

    #[test]
    fn recovery_never_overwrites_a_reused_source_or_unresolved_draft() {
        let (_f, store) = setup();
        let (edit, mut movement) = batch(&store);
        movement.edits.clear();
        assert!(std::panic::catch_unwind(|| {
            let _ = store.apply_batch(&[edit], Some(&movement), |_, _, path| {
                assert_ne!(path, "New.md");
            });
        })
        .is_err());
        fs::rename(store.root.join("Old.md"), store.root.join("New.md")).unwrap();
        store.create("Old.md", "external").unwrap();
        let base = store.load("Ref.md").unwrap();
        store.checkpoint("Ref.md", &base, "draft").unwrap();
        let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
        assert!(report.retained && report.restored.is_empty());
        assert_eq!(store.load("Old.md").unwrap().raw, "external");
        assert_eq!(store.load("New.md").unwrap(), movement.expected_base);
        assert_eq!(store.load("Ref.md").unwrap(), base);
        assert!(store.check_intent().is_err());
        store.clear("Ref.md").unwrap();
        // The unrelated file still occupies the source. Resolve it before retry.
        let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
        assert!(report.retained && report.restored.is_empty());
        fs::rename(store.root.join("Old.md"), store.root.join("Unrelated.md")).unwrap();
        assert_eq!(
            store
                .rollback_batch(&BTreeSet::new(), |_, _| {})
                .unwrap()
                .restored,
            ["Old.md", "Ref.md"]
        );
    }

    #[test]
    fn create_recovery_only_removes_matching_bytes() {
        for text in ["new", "changed"] {
            let (_f, store) = setup();
            let create = BatchEdit {
                path: "New.md".into(),
                expected_base: None,
                edits: vec![span(0..0, "new")],
            };
            assert!(std::panic::catch_unwind(|| {
                let _ = store.apply_batch(&[create], None, |_, _, _| panic!("interrupted"));
            })
            .is_err());
            store.create("New.md", text).unwrap();
            let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
            assert!(!report.retained);
            assert_eq!(store.root.join("New.md").exists(), text == "changed");
        }
    }

    #[test]
    fn old_and_invalid_records_require_discard_and_cannot_drive_writes() {
        let (_f, store) = setup();
        let (edit, movement) = batch(&store);
        let path = store.drafts.join(INTENT);
        for record in [
            r#"{"files":[{"path":"Ref.md","original":"old","replacement":"current"}],"movement":null}"#,
            r#"{"version":3,"files":[]}"#,
            r#"{"version":2,"files":[{"path":"../other.md","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","undo":"Create"}]}"#,
        ] {
            fs::write(&path, record).unwrap();
            assert!(store.recover().unwrap().batch_warning.is_some());
            assert!(store.rollback_batch(&BTreeSet::new(), |_, _| {}).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), record);
            let archive = store.discard_intent().unwrap();
            assert_eq!(fs::read_to_string(archive).unwrap(), record);
            assert_eq!(
                &store.load("Ref.md").unwrap(),
                edit.expected_base.as_ref().unwrap()
            );
        }
        assert!(matches!(
            store.apply_batch(&[edit], Some(&movement), |_, _, _| {}),
            BatchOutcome::Committed { .. }
        ));
    }

    #[test]
    fn batch_rolls_back_late_collision_and_never_undoes_an_external_edit() {
        for conflict in [false, true] {
            let (_f, store) = setup();
            let (edit, movement) = batch(&store);
            let result = store.apply_batch(
                std::slice::from_ref(&edit),
                Some(&movement),
                |_, _, path| {
                    if path == "New.md" {
                        assert_eq!(store.load("Old.md").unwrap().raw, "\u{feff}abc\ndef\r\n");
                        fs::write(store.root.join(path), "winner").unwrap();
                        if conflict {
                            fs::write(store.root.join("Ref.md"), "external").unwrap();
                        }
                    }
                },
            );
            let BatchOutcome::Failed {
                error,
                restored,
                still_modified,
                warning,
            } = result
            else {
                panic!("{result:?}")
            };
            assert_eq!(error.0, "New.md");
            assert_eq!(restored[0], "Old.md");
            assert_eq!(still_modified.len(), usize::from(conflict));
            assert_eq!(warning.is_some(), conflict);
            assert_eq!(store.drafts.join(INTENT).exists(), conflict);
            if conflict {
                assert_eq!(still_modified[0].0, "Ref.md");
            }
            assert_eq!(
                store.load("Ref.md").unwrap().raw,
                if conflict {
                    "external"
                } else {
                    &edit.expected_base.as_ref().unwrap().raw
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
    /// A frontmatter edit made on the normalized draft must save exactly the
    /// bytes of one splice made directly on the raw file.
    #[test]
    fn scalar_edit_saves_as_a_single_raw_splice() {
        use crate::ui::frontmatter::replace_scalar;
        for raw in [
            "\u{feff}---\r\nstatus: todo\r\n---\r\nstatus: done\nbody",
            "---\r\nstatus: todo\n---\r\nstatus: done\r\nstatus: done\nbody\n",
            "---\nstatus: todo\r\nnote: status: done\n---\nstatus: done\r\n",
            "\u{feff}---\r\nstatus: todo\r\n---",
            "---\r\nstatus:\t todo\t\r\n---\r\n\tstatus: done\n",
            "---\r\nstatus: todo\r\n---\r\nstatus: done\n\nstatus: done\r\n\r\n",
            "---\nstatus:   \t  \r\n---\nstatus: done\n",
        ] {
            let base = Snapshot::decode(raw.into());
            let draft = replace_scalar(&base.text, "status", "done").unwrap();
            let expected = replace_scalar(raw, "status", "done").unwrap();
            assert_eq!(base.edited(&draft).raw, expected, "{raw:?}");
        }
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
