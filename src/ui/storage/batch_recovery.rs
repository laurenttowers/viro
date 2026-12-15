//! The intent is untrusted. Validate the entire plan before the first write,
//! then recheck each note under the same guards as ordinary publication.
use super::*;
use std::borrow::Cow;

const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent<'a> {
    version: u32,
    files: Vec<PlannedWrite<'a>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlannedWrite<'a> {
    path: Cow<'a, str>,
    sha256: String,
    undo: Undo<'a>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Undo<'a> {
    Edit {
        original: Cow<'a, str>,
    },
    Move {
        original: Cow<'a, str>,
        to: Cow<'a, str>,
    },
    Create,
}

fn digest(raw: &str) -> String {
    format!("{:x}", Sha256::digest(raw.as_bytes()))
}

impl<'a> PlannedWrite<'a> {
    fn new(path: &'a str, next: &Snapshot, undo: Undo<'a>) -> Self {
        Self {
            path: path.into(),
            sha256: digest(&next.raw),
            undo,
        }
    }

    pub(super) fn edit(path: &'a str, base: &'a Snapshot, next: &Snapshot) -> Self {
        Self::new(
            path,
            next,
            Undo::Edit {
                original: base.raw.as_str().into(),
            },
        )
    }

    pub(super) fn movement(m: &'a BatchMove, next: &Snapshot) -> Self {
        Self::new(
            &m.from,
            next,
            Undo::Move {
                original: m.expected_base.raw.as_str().into(),
                to: m.to.as_str().into(),
            },
        )
    }

    pub(super) fn create(path: &'a str, next: &Snapshot) -> Self {
        Self::new(path, next, Undo::Create)
    }
}

impl<'a> Intent<'a> {
    pub(super) fn new(files: Vec<PlannedWrite<'a>>) -> Self {
        Self {
            version: VERSION,
            files,
        }
    }

    fn validate(&self) -> io::Result<()> {
        if self.version != VERSION {
            return Err(invalid(
                "Unsupported batch version. Review the files before discarding the record.",
            ));
        }
        let mut paths = BTreeSet::new();
        let mut check = |path: &str| {
            validate(path)?;
            if !paths.insert(path.to_lowercase()) {
                return Err(invalid("Duplicate batch path."));
            }
            Ok(())
        };
        for (i, file) in self.files.iter().enumerate() {
            check(&file.path)?;
            if let Undo::Move { to, .. } = &file.undo {
                check(to)?;
            }
            if (!matches!(file.undo, Undo::Edit { .. }) && i + 1 != self.files.len())
                || file.sha256.len() != 64
                || !file.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(invalid("Invalid batch record."));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::ui) struct Rollback {
    pub lines: Vec<String>,
    pub restored: Vec<String>,
    pub movement: Option<(String, String)>,
    pub retained: bool,
}

enum UndoStatus {
    Restored,
    Original,
    Changed,
}

impl Store {
    pub(in crate::ui) fn discard_intent(&self) -> io::Result<PathBuf> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
        let path = self.drafts.join(INTENT);
        check_entry(&fs::symlink_metadata(&path)?, false)?;
        // Legacy journals can be the only remaining copy of the original.
        let archive = temporary_path(&path).with_extension("batch.intent.discarded");
        publish_new(&path, &archive)?;
        Ok(archive)
    }

    fn remove_intent(&self) -> io::Result<()> {
        check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
        let path = self.drafts.join(INTENT);
        check_entry(&fs::symlink_metadata(&path)?, false)?;
        fs::remove_file(path)
    }

    pub(in crate::ui) fn rollback_batch(
        &self,
        protected: &BTreeSet<String>,
        mut progress: impl FnMut(usize, usize),
    ) -> io::Result<Rollback> {
        let _guard = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        check_entry(&fs::symlink_metadata(&self.drafts)?, true)?;
        let path = self.drafts.join(INTENT);
        check_entry(&fs::symlink_metadata(&path)?, false)?;
        let record: Intent<'_> = serde_json::from_reader(io::BufReader::new(File::open(path)?))
            .map_err(|_| invalid("Older or unreadable batch record. Review the files manually before choosing Discard record."))?;
        record.validate()?;
        let mut report = Rollback::default();
        let total = record.files.len();
        let mut keep_links = false;
        for (i, file) in record.files.into_iter().rev().enumerate() {
            progress(i, total);
            let name = file.path.to_string();
            let label = match &file.undo {
                Undo::Move { to, .. } => format!("{to} → {name}"),
                _ => name.clone(),
            };
            if keep_links {
                report
                    .lines
                    .push(format!("{label} · Kept · move was not rolled back"));
                continue;
            }
            let movement = matches!(file.undo, Undo::Move { .. });
            let result = self.undo_write(file, protected, &mut report);
            // The move is last in the plan and first during rollback. Only
            // restore dependent links after verifying the original location.
            if movement
                && report.movement.is_none()
                && !matches!(result, Ok(UndoStatus::Restored | UndoStatus::Original))
            {
                keep_links = true;
                report.retained = true;
            }
            let status = match result {
                Ok(UndoStatus::Restored) => {
                    report.restored.push(name);
                    "Restored"
                }
                Ok(UndoStatus::Original) => "Not applied or already restored",
                Ok(UndoStatus::Changed) => "Skipped · changed",
                Err(e)
                    if e.kind() == ErrorKind::NotFound
                        && !(movement && report.movement.is_some()) =>
                {
                    "Missing"
                }
                Err(e) => {
                    report.retained = true;
                    report
                        .lines
                        .push(format!("{label} · Could not restore · {e}"));
                    continue;
                }
            };
            report.lines.push(format!("{label} · {status}"));
        }
        if !report.retained {
            if let Err(e) = self.remove_intent() {
                report.retained = true;
                report
                    .lines
                    .push(format!("Could not remove the batch record. {e}"));
            }
        }
        Ok(report)
    }

    fn undo_write(
        &self,
        file: PlannedWrite<'_>,
        protected: &BTreeSet<String>,
        report: &mut Rollback,
    ) -> io::Result<UndoStatus> {
        let path = file.path.as_ref();
        let check = |name: &str| {
            if protected.contains(&name.to_lowercase()) {
                return Err(invalid("Resolve the open draft first."));
            }
            self.batch_target(name)
        };
        let target = check(path)?;
        // A crash can leave the rewritten source on either side of the move.
        let mut current = path;
        if let Undo::Move { to, .. } = &file.undo {
            let dest = check(to)?;
            if dest.path.try_exists()? {
                if target.path.try_exists()? {
                    return Ok(UndoStatus::Changed);
                }
                current = to;
            }
        }
        if matches!(file.undo, Undo::Create) {
            let backup = quarantine_path(&target.path, &file.sha256);
            if backup.try_exists()? {
                check_entry(&fs::symlink_metadata(&backup)?, false)?;
                if target.path.try_exists()? || !matches_digest(&backup, &file.sha256)? {
                    return Err(Error::other(format!(
                        "Review the preserved file at {}",
                        backup.display()
                    )));
                }
                fs::remove_file(backup)?;
                return Ok(UndoStatus::Restored);
            }
        }
        let disk = match self.load(current) {
            Ok(disk) => disk,
            Err(e) if e.kind() == ErrorKind::InvalidData => return Ok(UndoStatus::Changed),
            Err(e) => return Err(e),
        };
        if current == path
            && matches!(&file.undo,
            Undo::Edit { original } | Undo::Move { original, .. } if original == &disk.raw)
        {
            return Ok(UndoStatus::Original);
        }
        if !digest(&disk.raw).eq_ignore_ascii_case(&file.sha256) {
            return Ok(UndoStatus::Changed);
        }
        if current != path || matches!(file.undo, Undo::Create) {
            let (source, handle) = self.writable(current)?;
            Self::require_base(&source.path, &handle, &disk)?;
            if current == path {
                // Quarantine first. A concurrent rename must never cause an
                // unrelated file at the original path to be deleted.
                let backup = quarantine_path(&source.path, &file.sha256);
                publish_new(&source.path, &backup)?;
                return finish_quarantine(&source.path, &backup, &file.sha256);
            }
            publish_new(&source.path, &target.path)?;
            report.movement = Some((current.to_owned(), path.to_owned()));
        }
        let original = match file.undo {
            Undo::Edit { original } | Undo::Move { original, .. } => original,
            Undo::Create => unreachable!("creation handled above"),
        };
        if original != disk.raw {
            self.replace_locked(path, &disk, &Snapshot::decode(original.into_owned()))?;
        }
        Ok(UndoStatus::Restored)
    }
}

// Include the note name and expected content so a retry can locate only
// this creation's quarantine after a crash between rename and deletion.
fn quarantine_path(path: &Path, hash: &str) -> PathBuf {
    let mut key = Sha256::new();
    key.update(path.as_os_str().as_encoded_bytes());
    key.update(hash.to_ascii_lowercase());
    path.with_file_name(format!(".viro-rollback-{:x}.tmp", key.finalize()))
}

fn matches_digest(path: &Path, hash: &str) -> io::Result<bool> {
    Ok(format!("{:x}", Sha256::digest(fs::read(path)?)).eq_ignore_ascii_case(hash))
}

fn finish_quarantine(path: &Path, backup: &Path, hash: &str) -> io::Result<UndoStatus> {
    if !matches_digest(backup, hash).unwrap_or(false) {
        publish_new(backup, path).map_err(|e| {
            Error::other(format!(
                "Concurrent change preserved at {}. {e}",
                backup.display()
            ))
        })?;
        return Ok(UndoStatus::Changed);
    }
    fs::remove_file(backup)?;
    Ok(UndoStatus::Restored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;

    #[test]
    fn quarantined_creation_survives_a_race_and_is_cleaned_up_after_a_crash() {
        let f = Fixture::new();
        let root = f.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Store::at(&root, &f.0).unwrap();
        let path = store.root.join("New.md");
        let hash = digest("created");
        let backup = quarantine_path(&path, &hash);
        fs::write(&backup, "concurrent edit").unwrap();
        assert!(matches!(
            finish_quarantine(&path, &backup, &hash),
            Ok(UndoStatus::Changed)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "concurrent edit");
        fs::rename(&path, store.root.join("Other.md")).unwrap();

        let next = Snapshot::decode("created".into());
        let record = Intent::new(vec![PlannedWrite::create("New.md", &next)]);
        fs::write(
            store.drafts.join(INTENT),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        fs::write(&backup, "unrelated").unwrap();
        let rollback = || store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
        assert!(rollback().retained);
        assert_eq!(fs::read_to_string(&backup).unwrap(), "unrelated");
        fs::write(&backup, "created").unwrap();
        assert_eq!(rollback().restored, ["New.md"]);
        assert!(!backup.exists() && !path.exists());
        assert!(store.check_intent().is_ok());
    }
}
