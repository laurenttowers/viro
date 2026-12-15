use crate::{graph::Graph, parse};
use eframe::egui::Context;
use notify::{EventKind, RecursiveMode, Watcher};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Update {
    pub graph: Option<Arc<Graph>>,
    pub error: String,
    pub media_changed: bool,
}
#[derive(Default)]
pub struct Feed {
    edits: Option<mpsc::SyncSender<notify::Result<notify::Event>>>,
    latest: Arc<Mutex<Option<Update>>>,
    stopped: Arc<AtomicBool>,
}
impl Drop for Feed {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed)
    }
}
impl Feed {
    pub fn take(&self) -> Option<Update> {
        self.latest.lock().unwrap().take()
    }
    /// Delivers an index update as the watcher would.
    #[cfg(test)]
    pub fn publish(&self, update: Update) {
        *self.latest.lock().unwrap() = Some(update);
    }
    pub fn written(&self, path: PathBuf) -> bool {
        self.edits.as_ref().is_some_and(|tx| {
            tx.try_send(Ok(notify::Event::new(EventKind::Other).add_path(path)))
                .is_ok()
        })
    }
}
const QUIET: Duration = Duration::from_millis(180);
const MAX_BATCH: Duration = Duration::from_secs(2);

#[derive(Default, Debug)]
struct WatchDebt {
    verify: bool,
    paths: HashSet<PathBuf>,
}
impl WatchDebt {
    fn record_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.paths.extend(paths);
    }
    fn request_verify(&mut self) {
        self.verify = true;
    }
    fn snapshot(&self) -> (Vec<PathBuf>, bool) {
        (self.paths.iter().cloned().collect(), self.verify)
    }
    fn finish_pass(&mut self, attempted_paths: &[PathBuf], result: Result<&parse::Refresh, &str>) {
        match result {
            Ok(report) if report.complete => {
                if report.verified {
                    self.verify = false;
                    self.paths.clear();
                } else if !self.verify {
                    for path in attempted_paths {
                        self.paths.remove(path);
                    }
                }
            }
            _ => {
                self.verify = true;
                self.paths.extend(attempted_paths.iter().cloned());
            }
        }
    }
}

pub fn start(root: PathBuf, ctx: Context) -> Feed {
    let (tx, rx) = mpsc::sync_channel(512);
    let feed = Feed {
        edits: Some(tx.clone()),
        latest: Default::default(),
        stopped: Default::default(),
    };
    let latest = feed.latest.clone();
    let stop = feed.stopped.clone();
    std::thread::spawn(move || {
        let overflow = Arc::new(AtomicBool::new(false));
        let lost = overflow.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if matches!(tx.try_send(event), Err(mpsc::TrySendError::Full(_))) {
                    lost.store(true, Ordering::Relaxed)
                }
            });
        let registered = watcher
            .as_mut()
            .is_ok_and(|w| w.watch(&root, RecursiveMode::Recursive).is_ok());
        let mut files = parse::Files::new();
        let mut debt = WatchDebt::default();
        let mut first = true;
        let mut backoff = QUIET;
        let mut healthy = registered;
        while !stop.load(Ordering::Relaxed) {
            let mut update = Update::default();
            let mut partial = false;
            let (attempted_paths, attempted_verify) = debt.snapshot();
            let pass = parse::refresh_index_cancellable(
                &root,
                &mut files,
                &attempted_paths,
                attempted_verify,
                &stop,
            );
            match &pass {
                Ok(report) => {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if first || report.changed > 0 {
                        update.graph = Some(Arc::new(Graph::build(&files)));
                        first = false;
                    }
                    update.media_changed = report.media_changed;
                    if let Some(w) = report.warnings.first() {
                        partial = true;
                        update.error =
                            format!("Incomplete index ({} warnings): {w}", report.warnings.len())
                    }
                }
                Err(e) => update.error = e.clone(),
            }
            if stop.load(Ordering::Relaxed) {
                return;
            }
            debt.finish_pass(&attempted_paths, pass.as_ref().map_err(String::as_str));
            // A failed pass retries quickly. Warnings (an unreadable file or
            // folder) are usually lasting, so those retry slowly; a change to
            // the file still triggers a pass at once.
            let retry = !update.error.is_empty() && !partial;
            if !healthy {
                if !update.error.is_empty() {
                    update.error.push_str(" · ");
                }
                update.error.push_str("Watch unavailable. Retry indexing.");
            }
            {
                let mut slot = latest.lock().unwrap();
                if let Some(previous) = slot.take() {
                    update.graph = update.graph.or(previous.graph);
                    update.media_changed |= previous.media_changed;
                }
                *slot = Some(update);
            }
            ctx.request_repaint();
            if !registered {
                return;
            }
            let start = Instant::now();
            let mut deadline = None;
            let mut paths = HashSet::new();
            loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if overflow.swap(false, Ordering::Relaxed) {
                    debt.request_verify();
                    break;
                }
                if deadline.is_some_and(|d| Instant::now() >= d)
                    || ((retry || partial) && start.elapsed() >= backoff)
                {
                    break;
                }
                match rx.recv_timeout(QUIET) {
                    Ok(Ok(event)) => {
                        if event.need_rescan() {
                            debt.request_verify();
                            break;
                        }
                        if matches!(event.kind, EventKind::Access(_)) {
                            continue;
                        }
                        for path in event.paths {
                            if path
                                .strip_prefix(&root)
                                .ok()
                                .and_then(|p| p.parent())
                                .is_some_and(|parent| {
                                    parent
                                        .components()
                                        .any(|c| parse::excluded_directory(c.as_os_str()))
                                })
                            {
                                continue;
                            }
                            paths.insert(path);
                            deadline.get_or_insert_with(|| Instant::now() + MAX_BATCH);
                        }
                        // A large batch (a git checkout) is flushed early; the
                        // paths are marked changed, so timestamps suffice.
                        if paths.len() >= 4096 {
                            break;
                        }
                    }
                    Ok(Err(_)) => {
                        healthy = false;
                        debt.request_verify();
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(_) if !paths.is_empty() => break,
                    Err(_) => {}
                }
            }
            backoff = if (retry || partial) && paths.is_empty() {
                let cap = if retry { 30 } else { 600 };
                (backoff * 2).min(Duration::from_secs(cap))
            } else {
                QUIET
            };
            debt.record_paths(paths);
        }
    });
    feed
}
#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
