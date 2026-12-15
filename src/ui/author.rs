//! One working copy per relative path, independent of tab and graph lifetimes.
mod diff;

use super::*;
use reader::{Preview, PreviewAction};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::Path,
    sync::{mpsc, Condvar, Mutex},
    time::{Duration, Instant},
};
use storage::{Snapshot, Store};

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    Read,
    Write,
    #[default]
    Split,
}

#[derive(Default)]
struct Create {
    copy_of: Option<(String, u64)>,
    name: String,
    text: String,
    focus: bool,
    error: String,
}

const WRITE_LANE_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteKind {
    Checkpoint,
    AutoSave,
    ExplicitSave,
}
impl WriteKind {
    fn saves(self) -> bool {
        !matches!(self, Self::Checkpoint)
    }
    fn is_explicit(self) -> bool {
        matches!(self, Self::ExplicitSave)
    }
}

enum Written {
    Journal,
    Saved(Snapshot),
}

struct WriteReply {
    revision: u64,
    kind: WriteKind,
    result: io::Result<Written>,
}

struct WriteOp {
    id: u64,
    path: String,
    revision: u64,
    kind: WriteKind,
    base: Arc<Snapshot>,
    text: String,
    store: Arc<Store>,
    ctx: Context,
    reply: mpsc::SyncSender<WriteReply>,
}

struct WriteQueue {
    capacity: usize,
    next_id: u64,
    closed: bool,
    #[cfg(test)]
    paused: bool,
    queue: VecDeque<WriteOp>,
}

struct WriteLane {
    state: Arc<(Mutex<WriteQueue>, Condvar)>,
}

struct WriteTicket {
    id: u64,
    revision: u64,
    kind: WriteKind,
    rx: mpsc::Receiver<WriteReply>,
    replaced: Option<u64>,
}

impl WriteLane {
    fn new(capacity: usize) -> Self {
        let state = Arc::new((
            Mutex::new(WriteQueue {
                capacity: capacity.max(1),
                next_id: 1,
                closed: false,
                #[cfg(test)]
                paused: false,
                queue: VecDeque::new(),
            }),
            Condvar::new(),
        ));
        let worker_state = state.clone();
        let _ = std::thread::Builder::new()
            .name("viro-author-io".into())
            .spawn(move || Self::worker_loop(worker_state));
        Self { state }
    }

    fn worker_loop(state: Arc<(Mutex<WriteQueue>, Condvar)>) {
        loop {
            let op = {
                let (lock, cv) = &*state;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if guard.closed {
                        return;
                    }
                    #[cfg(test)]
                    let blocked = guard.paused;
                    #[cfg(not(test))]
                    let blocked = false;
                    if !blocked && !guard.queue.is_empty() {
                        break;
                    }
                    guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
                guard.queue.pop_front()
            };
            let Some(op) = op else { continue };
            let WriteOp {
                path,
                revision,
                kind,
                base,
                text,
                store,
                ctx,
                reply,
                ..
            } = op;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if text == base.text {
                    store.clear(&path)?;
                } else {
                    store.checkpoint(&path, &base, &text)?;
                    if kind.saves() {
                        let saved = store.save(&path, &base, &text)?;
                        // The journal will also be recognized as committed on restart.
                        let _ = store.clear(&path);
                        return Ok(Written::Saved(saved));
                    }
                }
                Ok(Written::Journal)
            }))
            .unwrap_or_else(|_| Err(io::Error::other("Storage worker stopped. Retry saving.")));
            let _ = reply.send(WriteReply {
                revision,
                kind,
                result,
            });
            ctx.request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn submit(
        &self,
        path: String,
        revision: u64,
        kind: WriteKind,
        base: Arc<Snapshot>,
        text: String,
        store: Arc<Store>,
        ctx: Context,
    ) -> Option<WriteTicket> {
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.closed {
            return None;
        }
        let id = guard.next_id;
        guard.next_id = guard.next_id.wrapping_add(1).max(1);
        let (reply, rx) = mpsc::sync_channel(1);
        let op = WriteOp {
            id,
            path,
            revision,
            kind,
            base,
            text,
            store,
            ctx,
            reply,
        };
        // Coalesce only an unstarted trailing checkpoint for the same path.
        // Never coalesce or overwrite an explicit save (or autosave).
        let coalesce_pos = guard
            .queue
            .iter()
            .rposition(|existing| existing.path == op.path)
            .filter(|&pos| {
                let existing = &guard.queue[pos];
                existing.kind == WriteKind::Checkpoint && !existing.kind.is_explicit()
            });
        let mut replaced = None;
        if let Some(pos) = coalesce_pos {
            replaced = Some(guard.queue[pos].id);
            guard.queue[pos] = op;
        } else {
            if guard.queue.len() >= guard.capacity {
                return None;
            }
            guard.queue.push_back(op);
        }
        cv.notify_one();
        Some(WriteTicket {
            id,
            revision,
            kind,
            rx,
            replaced,
        })
    }

    #[cfg(test)]
    fn set_paused(&self, paused: bool) {
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.paused = paused;
        cv.notify_all();
    }

    #[cfg(test)]
    fn queued_len(&self) -> usize {
        let (lock, _) = &*self.state;
        lock.lock().unwrap_or_else(|e| e.into_inner()).queue.len()
    }
}

impl Drop for WriteLane {
    fn drop(&mut self) {
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.closed = true;
        guard.queue.clear();
        cv.notify_all();
    }
}

struct Pending {
    id: u64,
    revision: u64,
    kind: WriteKind,
    rx: mpsc::Receiver<WriteReply>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingJump {
    path: String,
    offset: usize,
    source: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HiddenDraft {
    path: String,
    status: &'static str,
    has_error: bool,
}

fn span_for_mark(text: &str, offset: usize) -> Option<std::ops::Range<usize>> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let rest = &text[offset..];
    let line_len = rest.find('\n').unwrap_or(rest.len());
    let line = &rest[..line_len];
    if line.is_empty() {
        return Some(offset..offset);
    }
    if let Some(stripped) = line.strip_prefix("[[") {
        if let Some(close) = stripped.find("]]") {
            return Some(offset..offset + 2 + close + 2);
        }
    }
    if line.starts_with('#') && line.trim_start_matches('#').starts_with(' ') {
        return Some(offset..offset + line_len);
    }
    let token_len = line
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(line_len, |(i, _)| i);
    Some(offset..offset + token_len)
}

#[derive(Default)]
struct DiskReview {
    // Confirmation always checks the opening revision, even after the diff updates.
    revision: u64,
    snapshot: Option<Snapshot>,
    comparison: diff::View,
    error: String,
    notice: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiscardOutcome {
    Discarded,
    ReviewAgain,
}

/// Distinguishes working copies, so a cache keyed by (id, revision) never
/// confuses a reopened note with the copy it replaced.
static NEXT_COPY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A finished save of a copy: the revision written and the snapshot now on
/// disk, or why the save failed.
type SaveReply = (u64, Result<Arc<Snapshot>, String>);

struct Copy {
    id: u64,
    base: Arc<Snapshot>,
    text: String,
    revision: u64,
    journal: u64,
    last_edit: Instant,
    unprotected_since: Option<Instant>,
    pending: VecDeque<Pending>,
    requested: bool,
    error: String,
    journal_error: String,
    mode: Mode,
    focus: bool,
    editor: editor::Editor,
    preview: Preview,
    ratio: f32,
    review: Option<DiskReview>,
    dirty: bool,
    /// Save replies not yet matched with board moves.
    replies: Vec<SaveReply>,
}
impl Copy {
    fn new(base: Snapshot) -> Self {
        Self {
            id: NEXT_COPY.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            text: base.text.clone(),
            base: Arc::new(base),
            revision: 0,
            journal: 0,
            last_edit: Instant::now(),
            unprotected_since: None,
            pending: VecDeque::new(),
            requested: false,
            error: String::new(),
            journal_error: String::new(),
            mode: Mode::Split,
            focus: true,
            editor: Default::default(),
            preview: Default::default(),
            ratio: 0.5,
            review: None,
            dirty: false,
            replies: Vec::new(),
        }
    }
    fn begin_review(&mut self, store: &Store, path: &str) {
        self.review = Some(match store.load(path) {
            Ok(snapshot) => DiskReview {
                revision: self.revision,
                snapshot: Some(snapshot),
                ..Default::default()
            },
            Err(e) => DiskReview {
                revision: self.revision,
                error: e.to_string(),
                ..Default::default()
            },
        });
    }
    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
    fn saving(&self) -> bool {
        self.pending.iter().any(|p| p.kind.saves())
    }
    fn latest_pending_revision(&self) -> Option<u64> {
        self.pending.back().map(|p| p.revision)
    }
    fn discard_reviewed(&mut self, store: &Store, path: &str) -> io::Result<DiscardOutcome> {
        if self.has_pending() {
            if let Some(review) = &mut self.review {
                review.notice =
                    "A draft backup or save is still in progress. Wait for it to finish, then review again."
                        .into();
            }
            return Ok(DiscardOutcome::ReviewAgain);
        }
        let current = match store.load(path) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                let message = e.to_string();
                self.error = message.clone();
                self.review = Some(DiskReview {
                    revision: self.revision,
                    error: message,
                    notice: "Could not read the current disk file. Your draft was kept.".into(),
                    ..Default::default()
                });
                return Err(e);
            }
        };
        let Some(reviewed) = &self.review else {
            self.review = Some(DiskReview {
                revision: self.revision,
                snapshot: Some(current),
                notice: "Review the current disk version and confirm again to discard.".into(),
                ..Default::default()
            });
            return Ok(DiscardOutcome::ReviewAgain);
        };
        let Some(reviewed_snapshot) = &reviewed.snapshot else {
            self.review = Some(DiskReview {
                revision: self.revision,
                snapshot: Some(current),
                notice:
                    "The disk version is now available. Review it and confirm again to discard."
                        .into(),
                ..Default::default()
            });
            return Ok(DiscardOutcome::ReviewAgain);
        };
        let draft_changed = reviewed.revision != self.revision;
        let disk_changed = reviewed_snapshot != &current;
        if draft_changed || disk_changed {
            let notice = match (disk_changed, draft_changed) {
                (true, true) => {
                    "Both the disk file and your draft changed. Review the updated disk version and confirm again to discard."
                }
                (true, false) if reviewed_snapshot.text == current.text => {
                    "The disk file's encoding or line endings changed. Review again and confirm to discard."
                }
                (true, false) => {
                    "The file on disk changed since comparison opened. Review the updated disk version and confirm again to discard."
                }
                (false, true) => {
                    "Your draft changed since comparison opened. Review again and confirm to discard."
                }
                (false, false) => unreachable!(),
            };
            self.review = Some(DiskReview {
                revision: self.revision,
                snapshot: Some(current),
                notice: notice.into(),
                ..Default::default()
            });
            return Ok(DiscardOutcome::ReviewAgain);
        }
        store.clear(path)?;
        *self = Copy::new(current);
        Ok(DiscardOutcome::Discarded)
    }
    fn changed(&mut self) {
        self.revision += 1;
        self.last_edit = Instant::now();
        self.unprotected_since.get_or_insert(self.last_edit);
        self.dirty = self.text != self.base.text;
        self.journal_error.clear();
    }
    fn poll(&mut self, ctx: &Context) -> bool {
        let mut saved = false;
        while let Some(front) = self.pending.front() {
            match front.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(16));
                    break;
                }
                Ok(reply) => {
                    self.pending.pop_front();
                    let saving = reply.kind.saves();
                    match reply.result {
                        Ok(Written::Journal) => {
                            self.journal = self.journal.max(reply.revision);
                        }
                        Ok(Written::Saved(next)) => {
                            self.base = Arc::new(next);
                            self.dirty = self.text != self.base.text;
                            self.journal = self.journal.max(reply.revision);
                            self.error.clear();
                            self.journal_error.clear();
                            self.review = None;
                            self.replies.push((reply.revision, Ok(self.base.clone())));
                            saved = true;
                        }
                        Err(e) if saving => {
                            self.error = if e.kind() == io::ErrorKind::PermissionDenied {
                                "Write access denied. Save a copy or restore access and retry."
                                    .into()
                            } else {
                                e.to_string()
                            };
                            self.replies.push((reply.revision, Err(self.error.clone())));
                        }
                        Err(e) => self.journal_error = e.to_string(),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    let dropped = self.pending.pop_front().unwrap();
                    let msg = "Storage worker stopped. Retry saving.".to_owned();
                    if dropped.kind.saves() {
                        self.replies.push((dropped.revision, Err(msg.clone())));
                        self.error = msg;
                    } else {
                        self.journal_error = msg;
                    }
                }
            }
        }
        saved
    }
    fn schedule(&mut self, ctx: &Context, store: &Arc<Store>, lane: &WriteLane, path: &str) {
        if !self.dirty {
            self.requested = false;
        }
        if self.saving() {
            return;
        }
        let elapsed = self.last_edit.elapsed();
        let covered = self.latest_pending_revision().unwrap_or(self.journal);
        let journal = self.revision != covered && self.journal_error.is_empty();
        let auto = self.dirty && self.error.is_empty() && !self.has_pending();
        let explicit = self.dirty && self.requested;
        let autosave = auto && elapsed >= Duration::from_secs(8);
        let kind = if explicit {
            WriteKind::ExplicitSave
        } else if autosave {
            WriteKind::AutoSave
        } else if journal {
            WriteKind::Checkpoint
        } else {
            if auto && elapsed < Duration::from_secs(8) {
                ctx.request_repaint_after(Duration::from_secs(8) - elapsed);
            }
            return;
        };
        let delay = if kind.saves() {
            Duration::ZERO
        } else {
            Duration::from_millis(450)
        };
        // Long, uninterrupted typing must also reach recovery storage.
        let due = !kind.saves()
            && self
                .unprotected_since
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(3));
        if !kind.saves() && !due && elapsed < delay {
            ctx.request_repaint_after(delay - elapsed);
            return;
        }
        let Some(ticket) = lane.submit(
            path.to_owned(),
            self.revision,
            kind,
            self.base.clone(),
            self.text.clone(),
            store.clone(),
            ctx.clone(),
        ) else {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        };
        if explicit {
            self.requested = false;
        }
        self.unprotected_since = None;
        if let Some(old_id) = ticket.replaced {
            self.pending.retain(|p| p.id != old_id);
        }
        self.pending.push_back(Pending {
            id: ticket.id,
            revision: ticket.revision,
            kind: ticket.kind,
            rx: ticket.rx,
        });
        ctx.request_repaint();
    }
}

#[derive(Default)]
pub(super) struct Desk {
    store: Option<Arc<Store>>,
    pub(super) batch_recovery: Option<super::batch::Recovery>,
    writes: Option<WriteLane>,
    docs: BTreeMap<String, Copy>,
    create: Option<Create>,
    pub(super) today_requested: bool,
    pending_jump: Option<PendingJump>,
    saved_watch_paths: Vec<String>,
    pub(super) cancel_switch: bool,
    warning: String,
    blocked: String,
    close_again: bool,
    /// Board moves awaiting their save, then the last few saved ones for undo.
    moves: VecDeque<BoardMove>,
    /// Messages for the user produced while ticking: (text, is_error).
    reports: Vec<(String, bool)>,
}

/// How many saved board moves stay undoable.
const BOARD_UNDO: usize = 8;

/// A Kanban move made through a note's draft, tracked until its save is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BoardMove {
    pub path: String,
    pub title: String,
    /// The lane property and the lane shown to the user.
    pub key: String,
    pub lane: String,
    /// Draft text before and after the move. Undo restores `before` only
    /// while the note still holds exactly `after`.
    pub before: String,
    pub after: String,
    /// This entry reverts an earlier move and is not undoable itself.
    pub undo: bool,
    /// The working copy and draft revision the move was made in. Only a save
    /// of that copy at this revision or later can confirm it.
    copy: u64,
    revision: u64,
    /// The lane field the move wrote, and the last draft revision checked
    /// to still hold it.
    field: frontmatter::LaneField,
    checked: u64,
    saved: bool,
}

impl BoardMove {
    pub(super) fn new(
        path: &str,
        title: &str,
        key: &str,
        lane: &str,
        before: String,
        after: String,
    ) -> Self {
        Self {
            path: path.to_owned(),
            title: title.to_owned(),
            key: key.to_owned(),
            lane: lane.to_owned(),
            before,
            after,
            undo: false,
            copy: 0,
            revision: 0,
            field: frontmatter::LaneField::Absent,
            checked: 0,
            saved: false,
        }
    }
    fn done(&self) -> String {
        if self.undo {
            format!("Moved {} back.", self.title)
        } else {
            format!("Moved {} to {}.", self.title, self.lane)
        }
    }
    fn failed(&self, why: &str) -> String {
        if self.undo {
            format!("{} wasn't moved back. {why}", self.title)
        } else {
            format!("{} wasn't moved to {}. {why}", self.title, self.lane)
        }
    }
}

/// What a frontmatter edit did to a note's draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditOutcome {
    /// The draft already held this text.
    Unchanged,
    /// The draft changed and waits with the note's other unsaved edits.
    Draft,
    /// The draft changed and a save was requested.
    Saving,
}
impl Desk {
    #[cfg(test)]
    pub(super) fn open_text(&self, path: &str) -> Option<&str> {
        self.docs.get(path).map(|doc| doc.text.as_str())
    }

    pub(super) fn batch_store(&self) -> Option<&Arc<Store>> {
        self.store.as_ref()
    }

    pub(super) fn protected_copies(&self) -> impl Iterator<Item = (&str, &str, u64)> {
        self.docs
            .iter()
            .filter(|(_, d)| {
                d.dirty
                    || d.has_pending()
                    || d.journal != d.revision
                    || !d.error.is_empty()
                    || !d.journal_error.is_empty()
                    || d.review.is_some()
            })
            .map(|(path, d)| (path.as_str(), d.text.as_str(), d.revision))
    }

    pub(super) fn reload_batch(&mut self, movement: Option<(&str, &str)>, paths: &[String]) {
        self.clear_jump();
        let Some(store) = &self.store else { return };
        for path in paths {
            let old = movement
                .filter(|(_, to)| path == to)
                .map_or(path.as_str(), |(from, _)| from);
            if let Some(mut doc) = self.docs.remove(old) {
                match store.load(path) {
                    Ok(snapshot) => {
                        let mode = doc.mode;
                        doc = Copy::new(snapshot);
                        doc.mode = mode;
                        doc.focus = false;
                    }
                    Err(e) => {
                        doc.error = format!("Could not reload {path}. Review before editing. {e}")
                    }
                }
                self.docs.insert(path.clone(), doc);
            }
        }
    }

    pub(super) fn open(root: &Path, writable: bool) -> Self {
        if !writable {
            return Self::default();
        }
        Self::from_open(Store::open(root))
    }
    pub(super) fn is_open(&self) -> bool {
        self.store.is_some()
    }
    pub(super) fn warning(&self) -> &str {
        &self.warning
    }
    pub(super) fn reopen(&mut self, root: &Path) {
        if self.store.is_some() {
            return;
        }
        *self = Self::open(root, true);
    }
    #[cfg(test)]
    pub(super) fn reopen_from(&mut self, opened: io::Result<Store>) {
        if self.store.is_some() {
            return;
        }
        *self = Self::from_open(opened);
    }
    pub(super) fn queue_jump(&mut self, path: String, offset: usize, source: Arc<str>) {
        self.pending_jump = Some(PendingJump {
            path,
            offset,
            source,
        });
    }
    pub(super) fn clear_jump(&mut self) {
        self.pending_jump = None;
    }
    fn take_jump(&mut self, path: &str) -> Option<PendingJump> {
        let matches = self.pending_jump.as_ref().is_some_and(|j| j.path == path);
        matches.then(|| self.pending_jump.take()).flatten()
    }
    fn hidden_drafts(&self, active: &Place, search_open: bool) -> Vec<HiddenDraft> {
        self.docs
            .iter()
            .filter(|(p, d)| {
                (d.dirty || !d.error.is_empty() || !d.journal_error.is_empty())
                    && (active.view != View::Note || p.as_str() != active.path || search_open)
            })
            .map(|(p, d)| {
                let (status, has_error) = if !d.journal_error.is_empty() {
                    ("Backup failed", true)
                } else if !d.error.is_empty() {
                    ("Check file", true)
                } else {
                    ("Unsaved", false)
                };
                HiddenDraft {
                    path: p.clone(),
                    status,
                    has_error,
                }
            })
            .collect()
    }
    fn from_open(opened: io::Result<Store>) -> Self {
        let mut desk = Self::default();
        let (store, recovered) = match opened.and_then(|s| s.recover().map(|r| (s, r))) {
            Ok(v) => v,
            Err(e) => {
                desk.warning = format!("Read-only · Cannot open note storage. {e}");
                return desk;
            }
        };
        for draft in recovered.drafts {
            if store.load(&draft.name).is_ok_and(|s| s.text == draft.text) {
                let _ = store.clear(&draft.name);
                continue;
            }
            let mut doc = Copy::new(draft.base);
            doc.text = draft.text;
            doc.changed();
            doc.journal = doc.revision;
            doc.error = "Recovered draft. Review the disk version before saving.".into();
            desk.docs.insert(draft.name, doc);
        }
        if !recovered.failed.is_empty() {
            let count = recovered.failed.len();
            let first = recovered.failed[0].path.display();
            desk.warning = if count == 1 {
                format!(
                    "1 unreadable recovery file was preserved; its note is blocked from editing ({first})."
                )
            } else {
                format!(
                    "{count} unreadable recovery files were preserved; affected notes are blocked from editing (first: {first})."
                )
            };
        }
        desk.batch_recovery = recovered.batch_warning.map(super::batch::Recovery::new);
        desk.store = Some(Arc::new(store));
        desk
    }
    pub(super) fn can_edit(&self, path: &str) -> bool {
        self.store
            .as_ref()
            .is_some_and(|store| store.blocked_reason(path).is_none())
    }
    pub(super) fn blocked_reason(&self, path: &str) -> Option<String> {
        self.store.as_ref()?.blocked_reason(path)
    }
    pub(super) fn release(&mut self) {
        self.writes = None;
        self.store = None;
    }
    pub(super) fn focused(&self, ctx: &Context) -> bool {
        self.docs.values().any(|d| d.editor.focused(ctx))
    }
    pub(super) fn completing(&self) -> bool {
        self.docs.values().any(|d| d.editor.completing())
    }
    pub(super) fn composing(&self) -> bool {
        self.docs.values().any(|d| d.editor.composing())
    }
    pub(super) fn modal(&self) -> bool {
        self.create.is_some()
            || !self.blocked.is_empty()
            || self
                .batch_recovery
                .as_ref()
                .is_some_and(super::batch::Recovery::visible)
    }
    pub(super) fn tick(
        &mut self,
        ctx: &Context,
        feed: &mut watch::Feed,
        root: &Path,
        tabs: &[Tab],
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let lane = self
            .writes
            .get_or_insert_with(|| WriteLane::new(WRITE_LANE_CAPACITY));
        for path in self.saved_watch_paths.drain(..) {
            if !feed.written(root.join(path)) {
                reader::invalidate_media(ctx);
                *feed = watch::start(root.to_owned(), ctx.clone());
            }
        }
        for (path, doc) in &mut self.docs {
            if doc.poll(ctx) && !feed.written(root.join(path)) {
                reader::invalidate_media(ctx);
                *feed = watch::start(root.to_owned(), ctx.clone());
            }
            doc.schedule(ctx, &store, lane, path);
        }
        self.track_moves();
        // Clean, closed documents no longer need an undo stack or a layout.
        self.docs.retain(|path, d| {
            d.dirty
                || d.has_pending()
                || d.journal != d.revision
                || !d.error.is_empty()
                || tabs.iter().any(|t| t.page.path == *path)
        });
        if self.close_again && self.docs.values().all(|d| !d.has_pending()) {
            self.close_again = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    pub(super) fn ready_to_leave(&mut self, ctx: &Context) -> bool {
        if !self.blocked.is_empty() {
            return false;
        }
        let Some(store) = self.store.clone() else {
            return true;
        };
        for (path, doc) in &mut self.docs {
            if doc.poll(ctx) {
                self.saved_watch_paths.push(path.clone());
            }
            if doc.requested && doc.dirty && !doc.saving() {
                let lane = self
                    .writes
                    .get_or_insert_with(|| WriteLane::new(WRITE_LANE_CAPACITY));
                doc.schedule(ctx, &store, lane, path);
            }
        }
        // Replies taken here still settle their board moves.
        self.track_moves();
        if self
            .docs
            .values()
            .any(|d| d.has_pending() || (d.requested && d.dirty))
        {
            self.close_again |= ctx.input(|i| i.viewport().close_requested());
            ctx.request_repaint_after(Duration::from_millis(20));
            return false;
        }
        for (path, d) in &mut self.docs {
            if d.journal == d.revision {
                continue;
            }
            let result = if d.dirty {
                store.checkpoint(path, &d.base, &d.text)
            } else {
                store.clear(path)
            };
            if let Err(e) = result {
                self.blocked = format!("Could not protect {path}. {e}");
                return false;
            }
            d.journal = d.revision;
        }
        true
    }
    pub(super) fn index_changed(&mut self, g: &Graph) {
        let Some(store) = &self.store else { return };
        for (path, doc) in &mut self.docs {
            if doc.saving() {
                continue;
            }
            if g.path_id(path)
                .filter(|&i| i < g.notes)
                .is_some_and(|i| g.nodes[i].info.source.as_ref() == doc.base.text)
            {
                continue;
            }
            match store.load(path) {
                Ok(s) if s == *doc.base => {}
                Ok(s) if !doc.dirty && !doc.has_pending() && doc.journal == doc.revision => {
                    let mode = doc.mode;
                    *doc = Copy::new(s);
                    doc.mode = mode;
                    doc.focus = false;
                }
                Ok(_) => {
                    doc.error = "Changed on disk. Save a copy or compare before reloading.".into()
                }
                Err(e) => doc.error = format!("File moved, deleted or unavailable. {e}"),
            }
        }
    }
    pub(super) fn dirty(&self, path: &str) -> bool {
        self.docs.get(path).is_some_and(|d| d.dirty)
    }
}

#[cfg(windows)]
fn local_daily_path() -> Option<String> {
    use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};
    let mut value = std::mem::MaybeUninit::<SYSTEMTIME>::uninit();
    // SAFETY: GetLocalTime fully initializes the caller-owned SYSTEMTIME synchronously.
    let now = unsafe {
        GetLocalTime(value.as_mut_ptr());
        value.assume_init()
    };
    Some(format!(
        "{:04}-{:02}-{:02}.md",
        now.wYear, now.wMonth, now.wDay
    ))
}

#[cfg(not(windows))]
fn local_daily_path() -> Option<String> {
    None
}

impl App {
    fn open_daily_path(&mut self, name: &str, index_ready: bool) {
        if self.author.modal() || self.pending_root.is_some() || self.catalog_exit.is_some() {
            return;
        }
        let draft = self
            .author
            .docs
            .keys()
            .find(|p| p.eq_ignore_ascii_case(name))
            .cloned();
        let indexed = self.g.path_id(name).filter(|&i| i < self.g.notes);
        if let Some(path) = draft.or_else(|| indexed.map(|i| self.g.nodes[i].path.clone())) {
            self.close_search();
            if let Some(j) = self
                .ws
                .tabs
                .iter()
                .position(|tab| tab.page.view == View::Note && tab.page.path == path)
            {
                self.focus_tab(j);
            } else if let Some(i) = indexed.filter(|&i| self.g.nodes[i].path == path) {
                self.open_note(i, None, 0);
            } else {
                self.visit(
                    Place {
                        view: View::Note,
                        path,
                        ..Default::default()
                    },
                    0,
                );
            }
        } else if !index_ready {
            self.platform
                .warning("Today's note isn't indexed. Finish or retry indexing first.");
        } else if let Some(reason) = self.author.blocked_reason(name) {
            self.platform.warning(&reason);
        } else {
            self.new_note(name);
        }
    }
}

impl App {
    pub(super) fn new_note(&mut self, name: &str) {
        if self.author.store.is_none() {
            self.platform.warning(
                "This window is read-only. Close the other writer or check local storage.",
            );
            return;
        }
        self.author.create = Some(Create {
            name: name.to_owned(),
            focus: true,
            ..Default::default()
        });
    }
    pub(super) fn edit_current(&mut self, split: bool) {
        let path = self.ws.current().page.path.clone();
        if self.ws.view() != View::Note {
            return;
        }
        if let Some(doc) = self.author.docs.get_mut(&path) {
            doc.mode = if split {
                Mode::Split
            } else if doc.mode == Mode::Read {
                Mode::Write
            } else {
                Mode::Read
            };
            doc.focus = doc.mode != Mode::Read;
            return;
        }
        self.begin(&path, if split { Mode::Split } else { Mode::Write });
    }
    fn begin(&mut self, path: &str, mode: Mode) {
        let Some(store) = &self.author.store else {
            self.platform
                .warning("Editing unavailable in this read-only window.");
            return;
        };
        if let Some(reason) = store.blocked_reason(path) {
            self.platform.warning(&reason);
            return;
        }
        match store.load(path) {
            Ok(s) => {
                let mut doc = Copy::new(s);
                doc.mode = mode;
                self.author.docs.insert(path.to_owned(), doc);
            }
            Err(e) => self
                .platform
                .notify(&format!("Could not open {path} · {e}"), true),
        }
    }
    pub(super) fn save_current(&mut self) {
        if let Some(doc) = self.author.docs.get_mut(&self.ws.current().page.path) {
            doc.requested = true;
        }
    }
    pub(super) fn author_dialogs(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.author.today_requested) {
            if let Some(name) = local_daily_path() {
                let ready =
                    self.worker.is_some() && !self.platform.rebuilding && self.error.is_empty();
                self.open_daily_path(&name, ready);
            } else {
                self.platform
                    .warning("Today's note requires the Windows local calendar.");
            }
        }
        if !self.author.blocked.is_empty() {
            ui_modal(
                ctx,
                "keep-draft".into(),
                "Keep this window open",
                418.,
                |ui| {
                    ui.label(&self.author.blocked);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui_button(ui, "Return to note", ButtonVariant::Primary).clicked() {
                                self.author.blocked.clear();
                                self.author.cancel_switch = true;
                            }
                        })
                    });
                },
            );
        }
        let Some(mut form) = self.author.create.take() else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        let copy = form.copy_of.is_some();
        let modal = ui_modal(
            ctx,
            "new-note".into(),
            if copy { "Save a copy" } else { "New note" },
            418.,
            |ui| {
                ui.label("Name or path inside this folder");
                let enter = !form.focus
                    && ui.input(|i| {
                        i.key_pressed(Key::Enter)
                            && !i.events.iter().any(|e| matches!(e, Event::Ime(_)))
                    });
                let response = ui_text_input(ui, &mut form.name, "Research/Field notes", None);
                if std::mem::take(&mut form.focus) {
                    response.request_focus();
                }
                if response.changed() {
                    form.error.clear()
                }
                if form.error.is_empty() {
                    ui.weak(if form.copy_of.is_some() {
                        "Keep the original file and move this draft to a new note."
                    } else {
                        "Use an existing folder. The .md extension is optional."
                    });
                } else {
                    ui.colored_label(tokens().warning, &form.error);
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        submit = ui_button(
                            ui,
                            if copy { "Save copy" } else { "Create note" },
                            ButtonVariant::Primary,
                        )
                        .clicked()
                            || enter;
                        cancel = ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked();
                    })
                });
            },
        );
        if modal.should_close() || cancel {
            return;
        }
        if submit {
            let mut path = form.name.replace('\\', "/");
            if !path.to_ascii_lowercase().ends_with(".md") {
                path.push_str(".md")
            }
            if form.name.trim().is_empty() || form.name.ends_with([' ', '.']) {
                form.error = "Choose a name without a trailing space or period.".into();
            } else if self
                .author
                .docs
                .keys()
                .any(|p| p.eq_ignore_ascii_case(&path))
            {
                form.error = "A working copy already uses that name. Choose another.".into();
            } else if let Some(store) = &self.author.store {
                match store.create(&path, &form.text) {
                    Ok(snapshot) => {
                        // Retire only the version actually published, including
                        // drafts whose original has been moved or deleted.
                        if let Some((old, revision)) = &form.copy_of {
                            if self.author.docs.get(old).is_some_and(|d| {
                                d.revision == *revision
                                    && !d.has_pending()
                                    && d.text == snapshot.text
                            }) && store.clear(old).is_ok()
                            {
                                self.author.docs.remove(old);
                            }
                        }
                        self.author.docs.insert(path.clone(), Copy::new(snapshot));
                        if !self.feed.written(self.root.join(&path)) {
                            self.invalidate_media(ctx);
                            self.feed = watch::start(self.root.clone(), ctx.clone());
                        }
                        self.close_search();
                        self.visit(
                            Place {
                                view: View::Note,
                                path,
                                ..Default::default()
                            },
                            1,
                        );
                        ctx.request_repaint();
                        return;
                    }
                    Err(e) => {
                        form.error = match e.kind() {
                            io::ErrorKind::AlreadyExists => "A note already uses that name.".into(),
                            io::ErrorKind::NotFound => {
                                "Choose an existing folder inside this space.".into()
                            }
                            _ => e.to_string(),
                        }
                    }
                }
            }
            form.focus = true;
        }
        self.author.create = Some(form);
    }
    pub(super) fn draft_strip(&mut self, ctx: &Context) {
        let hidden = self
            .author
            .hidden_drafts(&self.ws.current().page, self.ws.section == 1);
        if hidden.is_empty() && self.author.warning.is_empty() {
            return;
        }
        let mut open_path = None;
        TopBottomPanel::bottom("draft-strip")
            .frame(bottom_bar_frame())
            .show(ctx, |ui| {
                bottom_bar_fill(ui);
                ui.horizontal_wrapped(|ui| {
                    if !self.author.warning.is_empty() {
                        ui.colored_label(tokens().warning, &self.author.warning);
                    }
                    if hidden.len() == 1 {
                        let draft = &hidden[0];
                        ui.label("Unsaved note");
                        if draft.has_error {
                            badge(ui, draft.status, tokens().warning);
                        }
                        if ui.link(&draft.path).clicked() {
                            open_path = Some(draft.path.clone());
                        }
                    } else if hidden.len() > 1 {
                        let attention = hidden.iter().filter(|d| d.has_error).count();
                        let label = format!("Unsaved notes ({})", hidden.len());
                        ui_menu_button(ui, Some(Icon::File), &label, ButtonVariant::Ghost, |ui| {
                            ui.set_min_width(280.);
                            ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                                for draft in &hidden {
                                    ui.horizontal(|ui| {
                                        let clicked = ui_menu_item(
                                            ui,
                                            Some(if draft.has_error {
                                                Icon::Warning
                                            } else {
                                                Icon::File
                                            }),
                                            &draft.path,
                                            draft.status,
                                            false,
                                            true,
                                        )
                                        .clicked();
                                        if clicked {
                                            open_path = Some(draft.path.clone());
                                            ui.close();
                                        }
                                    });
                                }
                            });
                        });
                        if attention > 0 {
                            badge(ui, &format!("{attention} need review"), tokens().warning);
                        }
                    }
                });
            });
        platform::remember_bottom_inset(ctx);
        if let Some(path) = open_path {
            self.close_search();
            self.visit(
                Place {
                    view: View::Note,
                    path,
                    ..Default::default()
                },
                0,
            );
        }
    }
}

impl App {
    pub(super) fn note_desk(
        &mut self,
        ui: &mut Ui,
        path: &str,
        id: Option<usize>,
        other: bool,
    ) -> bool {
        let mut mode = self.author.docs.get(path).map_or(Mode::Read, |d| d.mode);
        if id.is_none() && self.author.docs.contains_key(path) && (other || mode == Mode::Read) {
            if other {
                ui.weak("This note is missing. Focus this pane to recover its draft.");
                return true;
            }
            mode = Mode::Write;
        }
        let blocked_reason = self.author.blocked_reason(path);
        let can_write = self.author.store.is_some() && blocked_reason.is_none();
        let mut save = false;
        let mut links = false;
        if !other && (!self.zen || mode != Mode::Read) {
            let bar = egui_frame(tokens().bg, 0)
                .inner_margin(Margin::symmetric(12, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let tools = |ui: &mut Ui| {
                        if can_write {
                            ui_segmented(
                                ui,
                                ("note-mode", path),
                                &mut mode,
                                &[
                                    (Mode::Read, "Read"),
                                    (Mode::Write, "Write"),
                                    (Mode::Split, "Split"),
                                ],
                            );
                        } else {
                            ui_button_sized(ui, "Read", ButtonVariant::Subtle, CONTROL_MD);
                        }
                        if id.is_some()
                            && ui_icon_text_button(
                                ui,
                                Icon::Graph,
                                "Connections",
                                ButtonVariant::Ghost,
                            )
                            .on_hover_text("Explore links · Ctrl+Alt+G")
                            .clicked()
                        {
                            links = true
                        }
                        if let Some(i) =
                            id.filter(|_| mode == Mode::Read && !self.author.dirty(path))
                        {
                            self.reading_tools(ui, i);
                        }
                        if let Some(d) = self.author.docs.get(path) {
                            let busy = d.saving();
                            let label = if busy {
                                "Saving…"
                            } else if !d.error.is_empty() {
                                "Check file"
                            } else if d.dirty {
                                "Unsaved"
                            } else {
                                "Saved"
                            };
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                save = ui_button_enabled(
                                    ui,
                                    d.dirty && !busy,
                                    "Save",
                                    ButtonVariant::Primary,
                                )
                                .on_hover_text("Save to disk · Ctrl+S")
                                .clicked();
                                badge(
                                    ui,
                                    label,
                                    if !d.error.is_empty() {
                                        tokens().warning
                                    } else if d.dirty {
                                        tokens().lavender
                                    } else {
                                        tokens().muted
                                    },
                                );
                            });
                        } else if let Some(reason) = &blocked_reason {
                            ui.scope(|ui| badge(ui, "Recovery blocked", tokens().warning))
                                .response
                                .on_hover_text(reason);
                        } else if !can_write {
                            ui.weak("Read-only");
                        }
                    };
                    if ui.available_width() < 590. {
                        ui.horizontal_wrapped(tools);
                    } else {
                        ui.horizontal(tools);
                    }
                });
            ui.painter().hline(
                bar.response.rect.x_range(),
                bar.response.rect.bottom(),
                Stroke::new(1_f32, tokens().subtle),
            );
        }
        if links {
            self.connections();
            return true;
        }
        if mode != Mode::Read && !self.author.docs.contains_key(path) {
            self.begin(path, mode)
        }
        let Some(mut d) = self.author.docs.remove(path) else {
            return false;
        };
        if !other && mode != d.mode {
            d.mode = mode;
            d.focus = mode != Mode::Read;
        }
        if save {
            d.requested = true;
            ui.ctx().request_repaint();
        }
        if !other && (!d.error.is_empty() || !d.journal_error.is_empty()) {
            squircle_panel(
                ui,
                tokens().panel,
                Stroke::new(1_f32, tokens().border),
                radius_md(),
                Margin::same(12),
                |ui| {
                    ui.set_width(ui.available_width());
                    if !d.error.is_empty() {
                        ui.colored_label(tokens().warning, &d.error);
                    }
                    if !d.journal_error.is_empty() {
                        ui.colored_label(
                            tokens().error,
                            format!("Draft backup failed · {}", d.journal_error),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui_button(ui, "Save a copy…", ButtonVariant::Secondary).clicked() {
                            self.author.create = Some(Create {
                                copy_of: Some((path.to_owned(), d.revision)),
                                name: format!("{} copy", &path[..path.len() - 3]),
                                text: d.text.clone(),
                                focus: true,
                                error: String::new(),
                            });
                        }
                        if ui_chip_button(ui, "Compare with disk", d.review.is_some()).clicked() {
                            if d.review.is_some() {
                                d.review = None;
                            } else if let Some(store) = &self.author.store {
                                d.begin_review(store, path);
                            }
                        }
                    });
                    let mut refresh = false;
                    let mut discard = false;
                    let pending = d.has_pending();
                    if let Some(review) = &mut d.review {
                        if !review.notice.is_empty() {
                            ui.colored_label(tokens().warning, &review.notice);
                        } else if review.revision != d.revision {
                            ui.colored_label(
                                tokens().warning,
                                "Your draft changed since comparison opened. Review again before discarding.",
                            );
                        }
                        if let Some(snapshot) = &review.snapshot {
                            ui.push_id(("disk_review", path), |ui| {
                                review
                                    .comparison
                                    .show(ui, snapshot, &d.base, &d.text, d.revision);
                            });
                        } else {
                            ui.colored_label(tokens().warning, &review.error);
                        }
                        ui.horizontal_wrapped(|ui| {
                            discard = ui_button_enabled(
                                ui,
                                !pending && review.snapshot.is_some(),
                                "Discard draft and reload disk version",
                                ButtonVariant::Danger,
                            )
                            .clicked();
                            if ui_button(ui, "Refresh disk version", ButtonVariant::Ghost).clicked()
                            {
                                refresh = true;
                            }
                        });
                    }
                    if refresh {
                        if let Some(store) = &self.author.store {
                            d.begin_review(store, path);
                        }
                    } else if discard {
                        if let Some(store) = &self.author.store {
                            if let Err(e) = d.discard_reviewed(store, path) {
                                d.error = e.to_string();
                            }
                        }
                    }
                },
            );
        }
        let rendered = if other || mode == Mode::Read {
            d.dirty
                || id.is_none()
                || id.is_some_and(|i| self.g.nodes[i].info.source.as_ref() != d.text)
        } else {
            true
        };
        let mut action = None;
        let mut create = None;
        // Write and the saved Read view bypass Preview::show entirely.
        if !rendered || mode == Mode::Write || id.is_none() {
            d.preview.leave_split();
        }
        if rendered {
            if !other && mode != Mode::Read {
                if let Some(jump) = self.author.take_jump(path) {
                    let applied = d.text.as_str() == jump.source.as_ref()
                        && span_for_mark(&d.text, jump.offset)
                            .is_some_and(|span| d.editor.select_match(&d.text, span));
                    if !applied {
                        self.reader.find_open = true;
                        self.platform.notify(
                            "Draft changed since indexing; use Find to locate this passage.",
                            false,
                        );
                    }
                }
            }
            if !other && self.reader.find_open {
                if mode == Mode::Read {
                    mode = Mode::Write;
                    d.mode = mode;
                }
                d.focus = false;
                if let Some(found) = self.reader.find_draft(ui, &d.text) {
                    d.editor.select_match(&d.text, found);
                }
            }
            let area = ui.available_rect_before_wrap().shrink2(vec2(12., 5.));
            let (source, preview) = if other || mode == Mode::Read {
                (None, Some(area))
            } else if mode == Mode::Write || id.is_none() {
                (Some(area), None)
            } else {
                let stacked = area.width() < 560.;
                let span = if stacked { area.height() } else { area.width() }.max(1.);
                let pos = if stacked { area.top() } else { area.left() } + span * d.ratio;
                let line = if stacked {
                    Rect::from_center_size(pos2(area.center().x, pos), vec2(area.width(), 10.))
                } else {
                    Rect::from_center_size(pos2(pos, area.center().y), vec2(10., area.height()))
                };
                let r = ui
                    .interact(line, ui.id().with("split-source"), Sense::drag())
                    .on_hover_cursor(if stacked {
                        CursorIcon::ResizeVertical
                    } else {
                        CursorIcon::ResizeHorizontal
                    });
                if r.dragged() {
                    let delta = r.drag_delta();
                    d.ratio = (d.ratio + if stacked { delta.y } else { delta.x } / span)
                        .clamp(0.29, 0.71);
                }
                if r.double_clicked() {
                    d.ratio = 0.5;
                }
                let stroke = Stroke::new(
                    1_f32,
                    if r.hovered() || r.dragged() {
                        tokens().accent
                    } else {
                        tokens().border
                    },
                );
                if stacked {
                    ui.painter().hline(area.x_range(), pos, stroke);
                    (
                        Some(area.with_max_y(pos - 6.)),
                        Some(area.with_min_y(pos + 6.)),
                    )
                } else {
                    ui.painter().vline(pos, area.y_range(), stroke);
                    (
                        Some(area.with_max_x(pos - 12.)),
                        Some(area.with_min_x(pos + 12.)),
                    )
                }
            };
            if let Some(rect) = source {
                let prefs = self.note_prefs(path);
                // Single-pane Write already has a 12 pt desk inset per side.
                let outer = if preview.is_none() { 24.0 } else { 0.0 };
                let measure = prefs.manuscript_width(rect.width() + outer);
                // TextEdit contributes a further 12 pt per edge.
                let frame = (measure + 24.0).min(rect.width()).max(0.0);
                let bounds = Rect::from_center_size(rect.center(), vec2(frame, rect.height()));
                let mut child = pane(ui, bounds, "markdown");
                child
                    .style_mut()
                    .text_styles
                    .insert(TextStyle::Monospace, FontId::monospace(prefs.size));
                let focus = d.focus && !self.author.modal() && !self.commands.is_open();
                let out = d.editor.show(&mut child, &mut d.text, &self.g, path, focus);
                if focus {
                    d.focus = false;
                    child.ctx().request_repaint();
                }
                if out.changed {
                    d.changed();
                    ui.ctx().request_repaint();
                }
                create = out.create;
            }
            if let (Some(rect), Some(i)) = (preview, id) {
                let mut child = pane(ui, rect, "live");
                let split = !other && mode == Mode::Split;
                if split {
                    child.horizontal_wrapped(|ui| {
                        if ui.available_width() >= 365. {
                            ui.label(
                                RichText::new("Live preview")
                                    .font(semibold(14.))
                                    .color(tokens().secondary),
                            );
                        }
                        if ui_button_sized(ui, "Show this passage", ButtonVariant::Secondary, CONTROL_SM)
                            .on_hover_text("Reveal the source caret in the preview. Right-click a passage to edit its source.")
                            .clicked()
                        {
                            d.preview.show_passage(d.revision, d.editor.caret_byte(&d.text));
                        }
                        if ui_chip_button(ui, "Follow source", d.preview.follow_source)
                            .on_hover_text("Reveal the next passage when the caret moves between blocks")
                            .clicked()
                        {
                            d.preview.follow_source = !d.preview.follow_source;
                        }
                    });
                    child.add_space(8.);
                }
                action = d.preview.show(
                    &mut child,
                    self,
                    i,
                    d.revision,
                    &d.text,
                    split.then_some(&d.editor),
                );
                if let Some(PreviewAction::JumpSource { revision, offset }) = action {
                    if split
                        && revision == d.revision
                        && !d.editor.composing()
                        && d.editor.select_match(&d.text, offset..offset)
                    {
                        d.focus = true;
                        ui.ctx().request_repaint();
                    }
                }
                if let Some(PreviewAction::Toggle(offset)) = action {
                    if !other && d.editor.toggle_task(&mut d.text, offset) {
                        d.focus = mode != Mode::Read;
                        d.changed();
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        self.author.docs.insert(path.to_owned(), d);
        if let Some(name) = create {
            self.new_note(&name);
        }
        if let Some(PreviewAction::Open(i, m, k)) = action {
            self.open_note(i, m, k);
        }
        rendered
    }
    pub(super) fn first_note(&mut self, ui: &mut Ui) {
        let t = tokens();
        let space = self
            .root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Current folder".to_owned());
        let busy = self.platform.rebuilding || (self.worker.is_none() && self.error.is_empty());
        let retry = !busy && !self.error.is_empty();
        let create = !busy && !retry && self.author.store.is_some();
        let (title, detail) = if busy {
            (
                "Reading your notes",
                "Viro is checking this folder for Markdown files.",
            )
        } else if retry {
            (
                "Check the index",
                "Some notes may not be visible yet. Try indexing again.",
            )
        } else if create {
            (
                "Start a note",
                "Your notes are Markdown files in this folder.",
            )
        } else {
            (
                "This window is read-only",
                "Open a folder with Markdown files to read them here.",
            )
        };
        let height = ui.available_height().min(ui.clip_rect().height());
        let top = if self.ws.view() == View::Home {
            SPACE_MD
        } else {
            ((height - 272.) * 0.38).clamp(SPACE_SM, 128.)
        };
        ScrollArea::vertical()
            .id_salt("viro-first-note")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add_space(top);
                ui.vertical_centered(|ui| {
                    brand(ui, 64.);
                    ui.add_space(SPACE_SM);
                    ui.add(
                        Label::new(
                            RichText::new(space.as_str())
                                .font(semibold(13.))
                                .color(t.secondary),
                        )
                        .truncate(),
                    )
                    .on_hover_text(space.as_str());
                    ui.add_space(SPACE_XS);
                    ui.label(RichText::new(title).font(semibold(24.)).color(t.text));
                    ui.add(
                        Label::new(RichText::new(detail).size(14.).color(if retry {
                            t.warning
                        } else {
                            t.secondary
                        }))
                        .wrap(),
                    );
                    ui.add_space(SPACE_LG);
                    if create {
                        if ui_button_sized(ui, "New note", ButtonVariant::Primary, CONTROL_LG)
                            .on_hover_text(self.ws.keys.hint(Action::NewNote))
                            .clicked()
                        {
                            self.new_note("");
                        }
                    } else if retry
                        && ui_button_sized(ui, "Retry indexing", ButtonVariant::Primary, CONTROL_LG)
                            .clicked()
                    {
                        self.execute(Action::Rebuild, ui.ctx());
                    }
                    if create || retry {
                        ui.add_space(SPACE_XS);
                    }
                    let variant = if busy || create || retry {
                        ButtonVariant::Ghost
                    } else {
                        ButtonVariant::Primary
                    };
                    if ui_icon_text_button(ui, Icon::FolderOpen, "Open folder", variant).clicked() {
                        self.pick_vault(ui.ctx());
                    }
                    ui.add_space(SPACE_LG);
                });
            });
    }
}
fn pane(ui: &mut Ui, rect: Rect, key: &str) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(key)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}
impl App {
    pub(super) fn toggle_read_task(&mut self, i: usize, offset: usize) {
        let path = self.g.nodes[i].path.clone();
        if !self.author.docs.contains_key(&path) {
            self.begin(&path, Mode::Read);
        }
        if let Some(doc) = self.author.docs.get_mut(&path) {
            if doc.text == self.g.nodes[i].info.source.as_ref()
                && doc.editor.toggle_task(&mut doc.text, offset)
            {
                doc.changed();
                doc.focus = false;
            }
        }
    }
}
impl Desk {
    /// The working draft for `path`, when one is open.
    pub(super) fn draft_text(&self, path: &str) -> Option<&str> {
        self.docs.get(path).map(|d| d.text.as_str())
    }
    /// Changes whenever the working draft for `path` changes or is replaced.
    pub(super) fn draft_version(&self, path: &str) -> Option<(u64, u64)> {
        self.docs.get(path).map(|d| (d.id, d.revision))
    }
    /// Matches tracked board moves with the save replies of their own copy
    /// and reports each outcome once. A move is done only when a save at its
    /// revision or later wrote its value and the draft still holds it; it is
    /// undoable only while that save and the draft hold exactly its text.
    fn track_moves(&mut self) {
        self.supersede_moves();
        let mut replies: std::collections::HashMap<String, Vec<SaveReply>> = Default::default();
        for (path, d) in &mut self.docs {
            if !d.replies.is_empty() {
                replies.insert(path.clone(), std::mem::take(&mut d.replies));
            }
        }
        let (docs, reports) = (&self.docs, &mut self.reports);
        self.moves.retain_mut(|m| {
            if m.saved {
                return true;
            }
            let Some(d) = docs.get(&m.path).filter(|d| d.id == m.copy) else {
                let why = "Its draft was closed or reloaded before saving.";
                reports.push((m.failed(why), true));
                return false;
            };
            let reply = replies
                .get(&m.path)
                .and_then(|r| r.iter().find(|(revision, _)| *revision >= m.revision));
            match reply {
                Some((_, Err(e))) => {
                    reports.push((m.failed(e), true));
                    false
                }
                Some((_, Ok(saved))) => {
                    let lane = |text: &str| frontmatter::inspect(text).lane_field(&m.key);
                    if lane(&saved.text) != m.field || lane(&d.text) != m.field {
                        // A later edit of the field superseded the move.
                        return false;
                    }
                    reports.push((m.done(), false));
                    m.saved = true;
                    !m.undo && saved.text == m.after && d.text == m.after
                }
                // Nothing is left to save it: the draft matches the disk again.
                None => d.dirty || d.has_pending(),
            }
        });
        while self.moves.iter().filter(|m| m.saved).count() > BOARD_UNDO {
            if let Some(i) = self.moves.iter().position(|m| m.saved) {
                self.moves.remove(i);
            }
        }
    }
    /// Drops waiting board moves whose field a later revision of their draft
    /// changed: a newer edit superseded them, so no later save, even one
    /// that happens to hold the same value again, may confirm them.
    fn supersede_moves(&mut self) {
        let docs = &self.docs;
        self.moves.retain_mut(|m| {
            let Some(d) = docs
                .get(&m.path)
                .filter(|d| !m.saved && d.id == m.copy && d.revision != m.checked)
            else {
                return true;
            };
            m.checked = d.revision;
            frontmatter::inspect(&d.text).lane_field(&m.key) == m.field
        });
    }
    /// Follows a move made in the current draft of its note to its save.
    pub(super) fn track_move(&mut self, mut m: BoardMove) {
        if let Some(d) = self.docs.get(&m.path) {
            m.copy = d.id;
            m.revision = d.revision;
            m.checked = d.revision;
            m.field = frontmatter::inspect(&m.after).lane_field(&m.key);
            // One save confirms at most one move of a field: a newer move of
            // the same field in the same draft replaces any still waiting.
            self.moves
                .retain(|o| o.saved || o.copy != m.copy || o.key != m.key);
            self.moves.push_back(m);
        }
    }
    /// The most recent saved board move that can still be undone.
    pub(super) fn last_move(&self) -> Option<&BoardMove> {
        self.moves.iter().rev().find(|m| m.saved && !m.undo)
    }
    fn take_last_move(&mut self) -> Option<BoardMove> {
        let i = self.moves.iter().rposition(|m| m.saved && !m.undo)?;
        self.moves.remove(i)
    }
    /// Lets autosave run as if the last edit were long ago.
    #[cfg(test)]
    pub(super) fn backdate(&mut self, path: &str) {
        if let Some(d) = self.docs.get_mut(path) {
            d.last_edit = d
                .last_edit
                .checked_sub(Duration::from_secs(9))
                .unwrap_or(d.last_edit);
        }
    }
    /// Whether the draft of `path` still has unsaved or unwritten work.
    #[cfg(test)]
    pub(super) fn busy(&self, path: &str) -> bool {
        self.docs
            .get(path)
            .is_some_and(|d| d.dirty || d.requested || d.has_pending())
    }
    #[cfg(test)]
    pub(super) fn take_reports(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.reports)
    }
    #[cfg(test)]
    pub(super) fn create_text(&self) -> Option<&str> {
        self.create.as_ref().map(|c| c.text.as_str())
    }
}
impl App {
    /// Opens the New note dialog with prepared text. Nothing is written
    /// until the user confirms the dialog.
    pub(super) fn new_note_with_text(&mut self, name: &str, text: String) {
        self.new_note(name);
        if let Some(form) = &mut self.author.create {
            form.text = text;
        }
    }
    /// Applies a frontmatter edit to the note's draft as one undoable step, so
    /// checkpoints, autosave and conflict checks work as for typing. With
    /// `save_if_clean`, a draft that had no other unsaved edits is saved now,
    /// and a draft with a known save problem is refused.
    pub(super) fn edit_frontmatter(
        &mut self,
        path: &str,
        save_if_clean: bool,
        edit: impl FnOnce(&str) -> Result<String, &'static str>,
    ) -> Result<EditOutcome, String> {
        if self.author.store.is_none() {
            return Err("This window is read-only.".into());
        }
        if let Some(reason) = self.author.blocked_reason(path) {
            return Err(reason);
        }
        if !self.author.docs.contains_key(path) {
            self.begin(path, Mode::Read);
            if let Some(doc) = self.author.docs.get_mut(path) {
                doc.focus = false;
            }
        }
        let Some(doc) = self.author.docs.get_mut(path) else {
            return Err(format!("Could not open {path}."));
        };
        if doc.editor.composing() {
            return Err("Finish typing in the editor first.".into());
        }
        if save_if_clean && !doc.error.is_empty() {
            return Err(format!("Resolve its save problem first. {}", doc.error));
        }
        let next = edit(&doc.text).map_err(str::to_owned)?;
        let was_clean = !doc.dirty && doc.error.is_empty();
        if !doc.editor.replace_text(&mut doc.text, next) {
            return Ok(EditOutcome::Unchanged);
        }
        doc.changed();
        doc.focus = false;
        let outcome = if save_if_clean && was_clean {
            doc.requested = true;
            EditOutcome::Saving
        } else {
            EditOutcome::Draft
        };
        // A waiting move of a field this edit changed no longer applies.
        self.author.supersede_moves();
        Ok(outcome)
    }
    /// Reports and clears what ticking the desk produced.
    pub(super) fn tick_author(&mut self, ctx: &Context) {
        self.author
            .tick(ctx, &mut self.feed, &self.root, &self.ws.tabs);
        for (message, error) in std::mem::take(&mut self.author.reports) {
            if error {
                self.platform.warning(&message);
            } else {
                self.platform.notify(&message, false);
            }
        }
    }
    /// Reverts the last saved board move, only while the note still holds
    /// exactly what that move saved.
    pub(super) fn undo_board_move(&mut self) {
        let Some(m) = self.author.take_last_move() else {
            return;
        };
        let (before, after) = (m.before.clone(), m.after.clone());
        let result = self.edit_frontmatter(&m.path, true, |src| {
            if src == after {
                Ok(before)
            } else {
                Err("The note changed after the move, so it was left as it is.")
            }
        });
        match result {
            Ok(outcome @ (EditOutcome::Saving | EditOutcome::Draft)) => {
                self.platform.notify(
                    &if outcome == EditOutcome::Saving {
                        format!("Moving {} back…", m.title)
                    } else {
                        format!("Moved {} back in its unsaved draft.", m.title)
                    },
                    false,
                );
                self.author.track_move(BoardMove {
                    before: m.after,
                    after: m.before,
                    undo: true,
                    saved: false,
                    ..m
                });
            }
            Ok(EditOutcome::Unchanged) => self
                .platform
                .notify(&format!("{} is already back.", m.title), false),
            Err(e) => self
                .platform
                .warning(&format!("Can't undo moving {}. {e}", m.title)),
        }
    }
}
impl App {
    pub(super) fn start_split(&mut self) {
        self.edit_current(true);
        if let Some(d) = self.author.docs.get_mut(&self.ws.current().page.path) {
            d.focus = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;
    use std::fs;

    pub(super) fn store() -> (Fixture, Arc<Store>) {
        let dir = Fixture::new();
        let root = dir.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Arc::new(Store::at(&root, &dir.0).unwrap());
        (dir, store)
    }

    #[test]
    fn batch_reloads_open_referrers_and_preserves_unreadable_copies() {
        let (dir, store) = store();
        let mut desk = Desk {
            store: Some(store.clone()),
            ..Default::default()
        };
        let path = "Ref.md";
        let snapshot = store.create(path, "[[Old]]").unwrap();
        desk.docs.insert(path.into(), Copy::new(snapshot));
        fs::write(dir.0.join("space").join(path), "[[New]]").unwrap();
        desk.reload_batch(Some(("Old.md", "New.md")), &[path.into()]);
        assert_eq!(desk.docs[path].text, "[[New]]");
        assert_eq!(*desk.docs[path].base, store.load(path).unwrap());
        fs::remove_file(dir.0.join("space").join(path)).unwrap();
        desk.reload_batch(None, &[path.into()]);
        assert_eq!(desk.docs[path].text, "[[New]]");
        assert!(!desk.docs[path].error.is_empty());
    }

    #[test]
    fn daily_note_prepares_once_and_never_creates_before_confirmation() {
        let (dir, store) = store();
        let root = dir.0.join("space");
        let ctx = Context::default();
        let mut app = App::new(root.clone(), &ctx);
        app.author = Desk {
            store: Some(store.clone()),
            ..Default::default()
        };
        let path = "2028-02-29.md";
        app.open_daily_path(path, false);
        assert!(app.author.create.is_none());
        app.open_daily_path(path, true);
        assert_eq!(app.author.create.as_ref().unwrap().name, path);
        app.open_daily_path("2028-03-01.md", true);
        assert_eq!(app.author.create.take().unwrap().name, path);
        assert!(!root.join(path).exists());
        let snapshot = store.create(path, "draft base").unwrap();
        let mut doc = Copy::new(snapshot);
        doc.text.push_str(" unsaved");
        doc.changed();
        app.author.docs.insert(path.into(), doc);
        app.open_daily_path(path, false);
        assert_eq!(app.ws.current().page.path, path);
        let tabs = app.ws.tabs.len();
        app.open_daily_path(path, true);
        assert_eq!(app.ws.tabs.len(), tabs);
        assert!(app.author.create.is_none());
        assert_eq!(app.author.docs[path].text, "draft base unsaved");
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "draft base");
    }

    #[test]
    fn daily_note_in_read_only_space_opens_indexed_note_but_never_offers_creation() {
        let (dir, _store) = store();
        let ctx = Context::default();
        let mut app = App::new(dir.0.join("space"), &ctx);
        app.author = Desk::default();
        let path = "2028-02-29.md";
        let files: crate::parse::Files = [(
            path.into(),
            crate::parse::File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan("# Leap day")),
            },
        )]
        .into_iter()
        .collect();
        app.g = Arc::new(Graph::build(&files));
        app.open_daily_path(path, true);
        assert_eq!(app.ws.current().page.path, path);
        app.open_daily_path("2028-03-01.md", true);
        assert!(app.author.create.is_none());
        assert_eq!(app.ws.current().page.path, path);
    }

    fn finish(doc: &mut Copy, ctx: &Context) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while doc.has_pending() {
            doc.poll(ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn later_typing_survives_save_completion_and_navigation() {
        let (_fixture, store) = store();
        let lane = WriteLane::new(WRITE_LANE_CAPACITY);
        let ctx = Context::default();
        let path = "Albedo.md";
        let mut doc = Copy::new(store.create(path, "# Field").unwrap());
        doc.text.push_str("\nFirst");
        doc.changed();
        doc.requested = true;
        doc.schedule(&ctx, &store, &lane, path);
        doc.text.push_str("\nSecond");
        doc.changed();
        finish(&mut doc, &ctx);
        assert!(doc.dirty);
        assert_eq!(doc.base.text, "# Field\nFirst");
        assert_eq!(store.load(path).unwrap(), *doc.base);
        let mut desk = Desk {
            store: Some(store.clone()),
            ..Default::default()
        };
        desk.docs.insert(path.into(), doc);
        assert!(desk.ready_to_leave(&ctx));
        assert_eq!(
            store.recover().unwrap().drafts[0].text,
            "# Field\nFirst\nSecond"
        );
        let doc = desk.docs.get_mut(path).unwrap();
        doc.last_edit = Instant::now() - Duration::from_secs(9);
        doc.schedule(&ctx, &store, &lane, path);
        finish(doc, &ctx);
        assert!(!doc.dirty);
        assert!(store.recover().unwrap().drafts.is_empty());
        assert_eq!(store.load(path).unwrap().text, doc.text);
    }

    #[test]
    fn continuous_input_gets_a_checkpoint_without_autosaving() {
        let (_fixture, store) = store();
        let lane = WriteLane::new(WRITE_LANE_CAPACITY);
        let ctx = Context::default();
        let path = "Series.md";
        let mut doc = Copy::new(store.create(path, "old").unwrap());
        doc.text.push_str(" observations");
        doc.changed();
        doc.unprotected_since = Some(Instant::now() - Duration::from_secs(4));
        doc.changed();
        doc.schedule(&ctx, &store, &lane, path);
        finish(&mut doc, &ctx);
        assert_eq!(store.recover().unwrap().drafts[0].text, doc.text);
        assert_eq!(store.load(path).unwrap().text, "old");
    }

    #[test]
    fn conflicting_autosave_does_not_repeat_or_destroy_the_draft() {
        let (fixture, store) = store();
        let lane = WriteLane::new(WRITE_LANE_CAPACITY);
        let path = "Notes.md";
        let ctx = Context::default();
        let mut doc = Copy::new(store.create(path, "one").unwrap());
        doc.text = "two".into();
        doc.changed();
        fs::write(fixture.0.join("space").join(path), "external").unwrap();
        doc.last_edit = Instant::now() - Duration::from_secs(10);
        doc.schedule(&ctx, &store, &lane, path);
        finish(&mut doc, &ctx);
        assert!(doc.dirty && !doc.error.is_empty());
        assert_eq!(store.load(path).unwrap().text, "external");
        assert_eq!(store.recover().unwrap().drafts[0].text, "two");
        doc.schedule(&ctx, &store, &lane, path);
        finish(&mut doc, &ctx);
        doc.schedule(&ctx, &store, &lane, path);
        assert!(!doc.has_pending());
    }

    #[test]
    fn saved_edit_rebuilds_tasks_backlinks_and_search() {
        let (fixture, store) = store();
        let root = fixture.0.join("space");
        let mut files = crate::parse::Files::new();
        store.create("Origin.md", "# Origin").unwrap();
        let base = store
            .create("Sample.md", "#research\n- [ ] Trace a line")
            .unwrap();
        crate::parse::refresh_index(&root, &mut files, &[], false).unwrap();
        let matches = |g: &Graph| {
            search::color_matches(g, "tag:research task-todo:trace")
                .unwrap()
                .into_iter()
                .any(|x| x)
        };
        assert!(matches(&Graph::build(&files)));
        store
            .save(
                "Sample.md",
                &base,
                "#research\n- [x] Trace a line\n[[Origin]]",
            )
            .unwrap();
        crate::parse::refresh_index(&root, &mut files, &[root.join("Sample.md")], false).unwrap();
        let g = Graph::build(&files);
        assert!(!matches(&g));
        assert_eq!(g.nodes[0].incoming, vec![1]);
        assert_eq!(g.nodes[1].outgoing, vec![0]);
    }

    #[test]
    fn discard_requires_reconfirmation_when_disk_bytes_change() {
        let (fixture, store) = store();
        let path = "Notes.md";
        let disk_path = fixture.0.join("space").join(path);
        let base = store.create(path, "v1\r\n").unwrap();
        let mut doc = Copy::new(base.clone());
        doc.text = "my draft".into();
        doc.changed();
        store.checkpoint(path, &base, &doc.text).unwrap();
        doc.journal = doc.revision;

        fs::write(&disk_path, "v2\r\n").unwrap();
        doc.begin_review(&store, path);
        assert_eq!(
            doc.review
                .as_ref()
                .and_then(|r| r.snapshot.as_ref())
                .map(|s| s.text.as_str()),
            Some("v2\n")
        );

        // Disk content changes after comparison opened: discard must keep draft and journal.
        fs::write(&disk_path, "v3\r\n").unwrap();
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::ReviewAgain
        );
        assert!(doc.dirty);
        assert_eq!(doc.text, "my draft");
        assert_eq!(store.recover().unwrap().drafts[0].text, "my draft");
        let review = doc.review.as_ref().unwrap();
        assert_eq!(review.snapshot.as_ref().unwrap().text, "v3\n");
        assert!(!review.notice.is_empty());

        // Disk line endings change (same normalized text, different raw bytes): still require reconfirmation.
        fs::write(&disk_path, "v3\n").unwrap();
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::ReviewAgain
        );
        assert!(doc.dirty);
        assert_eq!(doc.text, "my draft");
        assert_eq!(store.recover().unwrap().drafts[0].text, "my draft");

        // Confirming again with matching disk bytes and draft revision clears journal and reloads.
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::Discarded
        );
        assert!(!doc.dirty);
        assert_eq!(doc.text, "v3\n");
        assert!(doc.review.is_none());
        assert_eq!(*doc.base, store.load(path).unwrap());
        assert!(store.recover().unwrap().drafts.is_empty());
    }

    #[test]
    fn discard_guards_against_draft_edits_missing_file_and_pending_writes() {
        let (fixture, store) = store();
        let path = "Draft.md";
        let disk_path = fixture.0.join("space").join(path);
        let base = store.create(path, "disk1").unwrap();
        let mut doc = Copy::new(base.clone());
        doc.text = "draft1".into();
        doc.changed();
        store.checkpoint(path, &base, &doc.text).unwrap();
        doc.journal = doc.revision;

        // Draft edited after opening review -> must reconfirm.
        doc.begin_review(&store, path);
        doc.text = "draft2".into();
        doc.changed();
        store.checkpoint(path, &base, &doc.text).unwrap();
        doc.journal = doc.revision;
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::ReviewAgain
        );
        assert_eq!(doc.text, "draft2");
        assert_eq!(store.recover().unwrap().drafts[0].text, "draft2");
        assert_eq!(doc.review.as_ref().unwrap().revision, doc.revision);

        // Disk file disappears before confirmation -> error, draft and journal stay intact.
        fs::remove_file(&disk_path).unwrap();
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(doc.text, "draft2");
        assert_eq!(store.recover().unwrap().drafts[0].text, "draft2");
        assert!(doc.review.as_ref().unwrap().snapshot.is_none());

        // Disk file reappears -> must review the restored file before discarding.
        fs::write(&disk_path, "disk2").unwrap();
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::ReviewAgain
        );
        assert_eq!(doc.text, "draft2");
        assert_eq!(store.recover().unwrap().drafts[0].text, "draft2");

        // In-flight write blocks discard without clearing the journal.
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        doc.pending.push_back(Pending {
            id: 99,
            revision: doc.revision,
            kind: WriteKind::Checkpoint,
            rx: reply_rx,
        });
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::ReviewAgain
        );
        assert_eq!(doc.text, "draft2");
        assert_eq!(store.recover().unwrap().drafts[0].text, "draft2");
        let _ = reply_tx.send(WriteReply {
            revision: doc.revision,
            kind: WriteKind::Checkpoint,
            result: Ok(Written::Journal),
        });
        finish(&mut doc, &Context::default());

        // Once idle and matching reviewed disk + revision, discard succeeds.
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::Discarded
        );
        assert_eq!(doc.text, "disk2");
        assert!(!doc.dirty);
        assert!(store.recover().unwrap().drafts.is_empty());
    }

    #[test]
    fn desk_recovery_isolates_bad_journal_and_preserves_good_drafts() {
        let fixture = Fixture::new();
        let root = fixture.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Store::at(&root, &fixture.0).unwrap();
        let good = store.create("Good.md", "good disk").unwrap();
        let broken = store.create("Broken.md", "broken disk").unwrap();
        store.create("Other.md", "other disk").unwrap();
        store.checkpoint("Good.md", &good, "good draft").unwrap();
        store
            .checkpoint("Broken.md", &broken, "broken draft")
            .unwrap();
        let bad_journal = fs::read_dir(&fixture.0)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "space"))
            .unwrap();
        let broken_file = fs::read_dir(&bad_journal)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| {
                fs::read_to_string(p)
                    .ok()
                    .is_some_and(|s| s.contains("\"Broken.md\""))
            })
            .unwrap();
        fs::write(&broken_file, "{truncated").unwrap();
        drop(store);

        let desk = Desk::from_open(Store::at(&root, &fixture.0));
        assert!(desk.store.is_some());
        assert!(!desk.warning.is_empty());
        assert_eq!(desk.docs["Good.md"].text, "good draft");
        assert!(!desk.docs.contains_key("Broken.md"));
        assert!(!desk.can_edit("Broken.md"));
        assert!(desk.blocked_reason("Broken.md").is_some());
        assert!(desk.can_edit("Good.md"));
        assert!(desk.can_edit("Other.md"));
        assert_eq!(fs::read_to_string(&broken_file).unwrap(), "{truncated");
    }

    #[test]
    fn desk_falls_back_to_read_only_when_journal_directory_enumeration_fails() {
        let fixture = Fixture::new();
        let root = fixture.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Store::at(&root, &fixture.0).unwrap();
        let drafts_dir = fs::read_dir(&fixture.0)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "space"))
            .unwrap();
        fs::remove_dir(&drafts_dir).unwrap();

        let desk = Desk::from_open(Ok(store));
        assert!(desk.store.is_none());
        assert!(desk.warning.starts_with("Read-only"));
    }

    #[test]
    fn write_lane_coalesces_unstarted_checkpoints_preserves_explicit_saves_and_bounds_queue() {
        let (_fixture, store) = store();
        let ctx = Context::default();
        let base_a = Arc::new(store.create("A.md", "a0").unwrap());
        let base_b = Arc::new(store.create("B.md", "b0").unwrap());
        let base_c = Arc::new(store.create("C.md", "c0").unwrap());

        let lane = WriteLane::new(2);
        lane.set_paused(true);

        // Two unstarted checkpoints for A.md coalesce into a single queued op.
        let t1 = lane
            .submit(
                "A.md".into(),
                1,
                WriteKind::Checkpoint,
                base_a.clone(),
                "a1".into(),
                store.clone(),
                ctx.clone(),
            )
            .unwrap();
        assert!(t1.replaced.is_none());
        let t2 = lane
            .submit(
                "A.md".into(),
                2,
                WriteKind::Checkpoint,
                base_a.clone(),
                "a2".into(),
                store.clone(),
                ctx.clone(),
            )
            .unwrap();
        assert_eq!(t2.replaced, Some(t1.id));
        assert_eq!(lane.queued_len(), 1);

        // An unstarted explicit save is NEVER coalesced by a subsequent checkpoint.
        let save_b = lane
            .submit(
                "B.md".into(),
                1,
                WriteKind::ExplicitSave,
                base_b.clone(),
                "b1".into(),
                store.clone(),
                ctx.clone(),
            )
            .unwrap();
        assert!(save_b.replaced.is_none());
        assert_eq!(lane.queued_len(), 2);

        // Queue is bounded at capacity 2: a third distinct path is rejected cleanly.
        assert!(lane
            .submit(
                "C.md".into(),
                1,
                WriteKind::Checkpoint,
                base_c,
                "c1".into(),
                store.clone(),
                ctx.clone(),
            )
            .is_none());

        lane.set_paused(false);
        let r_a = t2.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(r_a.revision, 2);
        assert!(matches!(r_a.result, Ok(Written::Journal)));
        let r_b = save_b.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(r_b.revision, 1);
        assert!(matches!(r_b.result, Ok(Written::Saved(_))));

        assert_eq!(store.recover().unwrap().drafts[0].text, "a2");
        assert_eq!(store.load("B.md").unwrap().text, "b1");
    }

    #[test]
    fn ready_to_leave_waits_for_pending_write_and_protects_latest_revision() {
        let (_fixture, store) = store();
        let ctx = Context::default();
        let path = "Exit.md";
        let base = store.create(path, "v0").unwrap();
        let lane = WriteLane::new(WRITE_LANE_CAPACITY);
        lane.set_paused(true);

        let mut doc = Copy::new(base);
        doc.text = "v1".into();
        doc.changed();
        doc.last_edit = Instant::now() - Duration::from_secs(1);
        doc.schedule(&ctx, &store, &lane, path);
        assert!(doc.has_pending());

        // User makes another edit while rev 1 is still pending.
        doc.text = "v2".into();
        doc.changed();

        let mut desk = Desk {
            store: Some(store.clone()),
            writes: Some(lane),
            ..Default::default()
        };
        desk.docs.insert(path.into(), doc);

        // Must refuse to leave while rev 1 is still pending.
        assert!(!desk.ready_to_leave(&ctx));
        desk.writes.as_ref().unwrap().set_paused(false);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !desk.ready_to_leave(&ctx) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        // Latest revision (v2) is durably checkpointed before leaving.
        assert_eq!(store.recover().unwrap().drafts[0].text, "v2");
    }

    #[test]
    fn hidden_drafts_lists_all_dirty_and_errored_drafts_in_stable_order() {
        let (_fixture, store) = store();
        let mut desk = Desk {
            store: Some(store.clone()),
            ..Default::default()
        };
        for (name, edit, err, jerr) in [
            ("Zeta.md", "z1", "", ""),
            ("Alpha.md", "a1", "Changed on disk.", ""),
            ("Middle.md", "m1", "", "disk full"),
        ] {
            let base = store.create(name, "base").unwrap();
            let mut doc = Copy::new(base);
            doc.text = edit.into();
            doc.changed();
            doc.error = err.into();
            doc.journal_error = jerr.into();
            desk.docs.insert(name.into(), doc);
        }

        // Viewing Graph shows all 3 hidden drafts in sorted path order with status.
        let graph_place = Place {
            view: View::Graph,
            ..Default::default()
        };
        let all = desk.hidden_drafts(&graph_place, false);
        assert_eq!(
            all,
            vec![
                HiddenDraft {
                    path: "Alpha.md".into(),
                    status: "Check file",
                    has_error: true,
                },
                HiddenDraft {
                    path: "Middle.md".into(),
                    status: "Backup failed",
                    has_error: true,
                },
                HiddenDraft {
                    path: "Zeta.md".into(),
                    status: "Unsaved",
                    has_error: false,
                },
            ]
        );

        // Viewing Alpha.md hides Alpha.md from the strip, still listing Middle.md and Zeta.md.
        let alpha_place = Place {
            view: View::Note,
            path: "Alpha.md".into(),
            ..Default::default()
        };
        let others = desk.hidden_drafts(&alpha_place, false);
        assert_eq!(
            others.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(),
            vec!["Middle.md", "Zeta.md"]
        );

        // Opening search covers the active note, so all 3 drafts are listed again.
        assert_eq!(desk.hidden_drafts(&alpha_place, true).len(), 3);
    }

    #[test]
    fn split_passage_menu_focuses_exact_utf8_source_anchor() {
        use eframe::egui::Event as InputEvent;
        let (dir, store) = store();
        let ctx = Context::default();
        let mut app = App::new(dir.0.join("space"), &ctx);
        let path = "Note.md";
        let body = "# Énergie 🦀\n\nTarget passage";
        let base = store.create(path, body).unwrap();
        let files = [(
            path.into(),
            crate::parse::File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan(body)),
            },
        )]
        .into_iter()
        .collect();
        app.g = Arc::new(Graph::build(&files));
        app.author.store = Some(store);
        app.author.docs.insert(path.into(), Copy::new(base));
        let draw = |app: &mut App, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        app.note_desk(ui, path, Some(0), false);
                    });
                },
            )
        };
        let position = |frame: &FullOutput, label: &str| {
            frame.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
        };
        let click = |app: &mut App, pos, button| {
            for pressed in [true, false] {
                draw(
                    app,
                    vec![
                        InputEvent::PointerMoved(pos),
                        InputEvent::PointerButton {
                            pos,
                            button,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let start = Instant::now();
        let target = loop {
            let frame = draw(&mut app, vec![]);
            if let Some(pos) = position(&frame, "Target passage") {
                assert!(position(&frame, "Show this passage").is_some());
                assert!(position(&frame, "Follow source").is_some());
                break pos;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "preview did not settle"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        click(&mut app, target, PointerButton::Secondary);
        let menu = position(&draw(&mut app, vec![]), "Edit source here").unwrap();
        click(&mut app, menu, PointerButton::Primary);
        draw(&mut app, vec![]);
        let d = app.author.docs.get_mut(path).unwrap();
        assert!(d.editor.focused(&ctx));
        assert_eq!(d.text, body);
        let offset = body.find("Target").unwrap();
        assert_eq!(d.editor.caret_byte(body), offset);
        let invalid = body.find('🦀').unwrap() + 1;
        assert!(!d.editor.select_match(body, invalid..invalid));
        assert_eq!(d.editor.caret_byte(body), offset);
    }

    #[test]
    fn open_note_mark_jumps_in_write_and_split_and_falls_back_to_find_when_draft_diverged() {
        let fixture = Fixture::new();
        let root = fixture.0.join("space");
        fs::create_dir(&root).unwrap();
        let store = Store::at(&root, &fixture.0).unwrap();
        let body = "# Intro\n\nSee [[Target]] in paragraph.\n";
        let base = store.create("Note.md", body).unwrap();
        let target_offset = body.find("[[Target]]").unwrap();

        let ctx = Context::default();
        let mut app = App::new(root.clone(), &ctx);
        let files: crate::parse::Files = [(
            "Note.md".into(),
            crate::parse::File {
                stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                data: Some(crate::parse::scan(&base.text)),
            },
        )]
        .into_iter()
        .collect();
        app.g = Arc::new(Graph::build(&files));
        app.author.reopen_from(Ok(store));

        // Open note in Write mode with a backlink/search offset -> exact match selected.
        app.open_note(0, Some(target_offset), 0);
        app.edit_current(false);
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                app.note_desk(ui, "Note.md", Some(0), false);
            });
        });
        assert!(!app.reader.find_open);
        assert!(app.author.pending_jump.is_none());

        // Now diverge the draft and jump again with an offset -> must NOT clobber edits; opens Find.
        {
            let doc = app.author.docs.get_mut("Note.md").unwrap();
            doc.text = "Edited draft completely\n".into();
            doc.changed();
        }
        app.open_note(0, Some(target_offset), 0);
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                app.note_desk(ui, "Note.md", Some(0), false);
            });
        });
        assert!(app.reader.find_open);
        assert_eq!(app.author.docs["Note.md"].text, "Edited draft completely\n");
    }

    #[test]
    fn frontmatter_edit_uses_draft_undo_and_saves_original_line_endings() {
        let (dir, store) = store();
        let root = dir.0.join("space");
        let path = "Card.md";
        let raw = "\u{feff}---\r\n# keep\r\nstatus: todo\r\nlist:\r\n  - a\r\n---\r\nbody\r\n";
        store.create(path, raw).unwrap();
        let ctx = Context::default();
        let mut app = App::new(root.clone(), &ctx);
        app.author = Desk {
            store: Some(store.clone()),
            ..Default::default()
        };
        let set = |v: &'static str| {
            move |src: &str| crate::ui::frontmatter::replace_scalar(src, "status", v)
        };

        // Complex YAML stays untouched and opens no dirty draft.
        let err = app
            .edit_frontmatter(path, false, |src| {
                crate::ui::frontmatter::replace_scalar(src, "list", "x")
            })
            .unwrap_err();
        assert!(err.contains("source"), "{err}");
        assert!(!app.author.dirty(path));

        // A property edit is one undoable draft step; disk is untouched.
        assert_eq!(
            app.edit_frontmatter(path, false, set("done")),
            Ok(EditOutcome::Draft)
        );
        let edited = "---\n# keep\nstatus: done\nlist:\n  - a\n---\nbody\n";
        let doc = app.author.docs.get_mut(path).unwrap();
        assert_eq!(doc.text, edited);
        assert!(doc.dirty && !doc.requested && !doc.focus);
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), raw);
        assert!(doc.editor.undo(&mut doc.text));
        assert_eq!(doc.text, store.load(path).unwrap().text);
        doc.changed();
        assert!(!doc.dirty);

        // From a clean draft, a save request goes through the normal write lane.
        assert_eq!(
            app.edit_frontmatter(path, true, set("done")),
            Ok(EditOutcome::Saving)
        );
        let lane = WriteLane::new(WRITE_LANE_CAPACITY);
        let doc = app.author.docs.get_mut(path).unwrap();
        assert!(doc.requested);
        doc.schedule(&ctx, &store, &lane, path);
        finish(doc, &ctx);
        assert!(!doc.dirty);
        assert_eq!(
            fs::read_to_string(root.join(path)).unwrap(),
            raw.replace("status: todo", "status: done")
        );

        // Later edits on a draft with other unsaved changes are not saved at
        // once; they wait for that draft's normal save.
        doc.text.push_str("more\n");
        doc.changed();
        assert_eq!(
            app.edit_frontmatter(path, true, set("later")),
            Ok(EditOutcome::Draft)
        );
        assert!(!app.author.docs[path].requested);

        // Read-only windows refuse without creating a draft.
        app.author = Desk::default();
        assert!(app.edit_frontmatter(path, false, set("x")).is_err());
        assert!(app.author.draft_text(path).is_none());
    }
}
