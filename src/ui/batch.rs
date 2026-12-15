//! One writer job per application. Only the completion callback re-enters the UI.
use super::*;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicUsize, Ordering},
    thread::JoinHandle,
    time::Duration,
};
use storage::{Rollback, Store};

type Finish = Box<dyn FnOnce(&mut App, &Context) + Send>;

pub(super) struct Job {
    label: &'static str,
    progress: Arc<Progress>,
    worker: JoinHandle<Finish>,
}

#[derive(Default)]
pub(super) struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
}

impl Progress {
    pub(super) fn set(&self, done: usize, total: usize) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
    }
}

pub(super) struct Recovery {
    warning: Option<storage::BatchWarning>,
    pub(super) details: Vec<String>,
    lines: Vec<String>,
    confirm: bool,
    hidden: bool,
}

impl Recovery {
    pub(super) fn visible(&self) -> bool {
        !self.hidden
    }

    pub(super) fn new(warning: storage::BatchWarning) -> Self {
        Self {
            warning: Some(warning),
            details: Vec::new(),
            lines: Vec::new(),
            confirm: false,
            hidden: false,
        }
    }
}

impl App {
    /// Every batch command checks recovery before opening its review.
    pub(super) fn request_batch_entry(&mut self) -> bool {
        if let Some(recovery) = &mut self.author.batch_recovery {
            recovery.hidden = false;
            return false;
        }
        self.batch.is_none()
    }

    pub(super) fn start_batch<T: Send + 'static>(
        &mut self,
        ctx: &Context,
        label: &'static str,
        work: impl FnOnce(&Store, &Progress) -> T + Send + 'static,
        finish: fn(&mut App, &Context, T),
    ) -> Result<(), String> {
        if self.batch.is_some() || ctx.input(|i| i.viewport().close_requested()) {
            return Err("A batch is running or the window is closing.".into());
        }
        let store = self
            .author
            .batch_store()
            .cloned()
            .ok_or("This space is read-only.")?;
        let progress = Arc::new(Progress::default());
        let counter = progress.clone();
        let worker = std::thread::Builder::new()
            .name("viro-batch".into())
            .spawn(move || -> Finish {
                let result = work(&store, &counter);
                Box::new(move |app, ctx| finish(app, ctx, result))
            })
            .map_err(|e| format!("Could not start {label}. {e}"))?;
        self.batch = Some(Job {
            label,
            progress,
            worker,
        });
        ctx.request_repaint();
        Ok(())
    }

    pub(super) fn batch_frame(&mut self, ctx: &Context) -> bool {
        let Some(job) = &self.batch else { return false };
        if job.worker.is_finished() {
            self.finish_batch(ctx);
            return false;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let label = job.label;
        let done = job.progress.done.load(Ordering::Relaxed);
        let total = job.progress.total.load(Ordering::Relaxed);
        let _scope = self.apply_appearance(ctx);
        chrome::ground(ctx);
        ui_modal(ctx, Id::new("batch-progress"), label, 440., |ui| {
            if total == 0 {
                ui.label("Checking files…");
            } else {
                ui.label(format!("{done} of {total} steps complete"));
                ui.add(ProgressBar::new(done as f32 / total as f32).animate(true));
            }
        });
        chrome::outline(ctx);
        ctx.request_repaint_after(Duration::from_millis(50));
        true
    }

    pub(super) fn finish_batch(&mut self, ctx: &Context) {
        let Some(job) = self.batch.take() else { return };
        let result = job.worker.join();
        // Establish recovery first so any job can attach its per-file errors
        // to the dialog that will actually be shown.
        if let Some(warning) = self.author.batch_store().and_then(|s| s.batch_warning()) {
            let recovery = self
                .author
                .batch_recovery
                .get_or_insert_with(|| Recovery::new(warning));
            recovery.hidden = false;
            recovery.confirm = false;
        }
        match result {
            Ok(finish) => finish(self, ctx),
            Err(_) => {
                self.feed = watch::start(self.root.clone(), ctx.clone());
                self.platform
                    .warning("Batch worker stopped. Review disk changes before retrying.");
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn recovery_dialog(&mut self, ctx: &Context) {
        let Some(mut recovery) = self.author.batch_recovery.take() else {
            return;
        };
        if recovery.hidden {
            self.author.batch_recovery = Some(recovery);
            return;
        }
        let mut discard = false;
        let mut rollback = false;
        let mut close = false;
        let modal = ui_modal(
            ctx,
            Id::new("batch-recovery"),
            "Batch recovery",
            540.,
            |ui| {
                ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 230.).clamp(80., 340.))
                    .show(ui, |ui| {
                        if let Some(warning) = &recovery.warning {
                            ui.colored_label(tokens().warning, &warning.message);
                        }
                        for line in recovery.details.iter().chain(&recovery.lines) {
                            ui.label(line);
                        }
                    });
                if recovery.warning.is_none() {
                    close = ui_button(ui, "Done", ButtonVariant::Primary).clicked();
                } else if recovery.confirm {
                    ui.label("Archive this record and leave the files unchanged? Automatic rollback will no longer be available.");
                    ui.horizontal_wrapped(|ui| {
                        if ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked() {
                            recovery.confirm = false;
                        }
                        discard = ui_button(ui, "Confirm discard", ButtonVariant::Danger).clicked();
                    });
                } else {
                    let committed = recovery.warning.as_ref().is_some_and(|w| w.committed);
                    if !committed {
                        ui.label("Roll back only files that still match the batch. Changed and missing files will be skipped.");
                    }
                    ui.label("Choose Later to review again on the next batch or restart.");
                    ui.horizontal_wrapped(|ui| {
                        close = ui_button(ui, "Later", ButtonVariant::Ghost).clicked();
                        recovery.confirm =
                            ui_button(ui, "Discard record", ButtonVariant::Danger).clicked();
                        if !committed {
                            rollback = ui_button(ui, "Roll back", ButtonVariant::Primary).clicked();
                        }
                    });
                }
            },
        );
        if close || modal.should_close() {
            if recovery.warning.is_none() {
                return;
            }
            recovery.confirm = false;
            recovery.hidden = true;
        } else if rollback || discard {
            recovery.confirm = false;
            let protected: BTreeSet<_> = self
                .author
                .protected_copies()
                .map(|(path, _, _)| path.to_lowercase())
                .collect();
            let result = self.start_batch(
                ctx,
                if discard {
                    "Discarding record"
                } else {
                    "Rolling back"
                },
                move |store, progress| {
                    if discard {
                        let archive = store.discard_intent()?;
                        Ok(Rollback {
                            lines: vec![format!(
                                "Record archived at {}. Files left unchanged.",
                                archive.display()
                            )],
                            ..Default::default()
                        })
                    } else {
                        store.rollback_batch(&protected, |done, total| progress.set(done, total))
                    }
                },
                Self::finish_recovery,
            );
            if let Err(e) = result {
                recovery.lines = vec![e];
            }
        }
        self.author.batch_recovery = Some(recovery);
    }

    fn finish_recovery(&mut self, ctx: &Context, result: std::io::Result<Rollback>) {
        let Some(recovery) = &mut self.author.batch_recovery else {
            return;
        };
        let mut report = match result {
            Ok(report) => report,
            Err(e) => {
                recovery.lines = vec![e.to_string()];
                return;
            }
        };
        recovery.lines = report.lines;
        if !report.retained {
            recovery.warning = None;
            recovery.details.clear();
        }
        if !report.restored.is_empty() || report.movement.is_some() {
            self.feed = watch::start(self.root.clone(), ctx.clone());
            self.platform.rebuilding = true;
            let movement = report
                .movement
                .as_ref()
                .map(|(a, b)| (a.as_str(), b.as_str()));
            // The file can move successfully before restoring its text fails.
            if let Some((_, path)) = &report.movement {
                if !report.restored.contains(path) {
                    report.restored.push(path.clone());
                }
            }
            self.author.reload_batch(movement, &report.restored);
            if let Some((from, to)) = movement {
                refactor::restore_path(&mut self.ws, from, to);
                self.bind();
                self.mark_session_dirty();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Fixture;
    use std::{fs, sync::mpsc, time::Instant};
    use storage::{BatchEdit, SpanEdit};

    fn setup(ctx: &Context) -> (Fixture, App) {
        let f = Fixture::new();
        let root = f.0.join("space");
        fs::create_dir(&root).unwrap();
        let mut app = App::new(root.clone(), ctx);
        app.author.reopen_from(Store::at(&root, &f.0));
        (f, app)
    }

    #[test]
    fn job_blocks_second_apply_and_close_only_until_worker_exits() {
        let ctx = Context::default();
        let (_f, mut app) = setup(&ctx);
        let (tx, rx) = mpsc::channel();
        app.start_batch(
            &ctx,
            "Test",
            move |_, progress| {
                progress.set(1, 3);
                rx.recv_timeout(Duration::from_secs(10)).unwrap();
                panic!("simulate failed worker");
            },
            |_, _, (): ()| unreachable!(),
        )
        .unwrap();
        assert!(app
            .start_batch(&ctx, "Another", |_, _| (), |_, _, _| {})
            .is_err());
        let close = |app: &mut App| {
            let mut input = RawInput::default();
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .events
                .push(ViewportEvent::Close);
            let output = ctx.run(input, |ctx| {
                app.batch_frame(ctx);
            });
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, ViewportCommand::CancelClose))
        };
        assert!(close(&mut app));
        tx.send(()).unwrap();
        let start = Instant::now();
        while !app.batch.as_ref().unwrap().worker.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        assert!(!close(&mut app));
        assert!(app.batch.is_none());
    }

    fn frame(ctx: &Context, app: &mut App, events: Vec<Event>) -> FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840., 680.))),
                events,
                ..Default::default()
            },
            |ctx| {
                let _scope = app.apply_appearance(ctx);
                app.batch_dialog(ctx);
            },
        )
    }

    fn render(ctx: &Context, app: &mut App) -> FullOutput {
        frame(ctx, app, vec![]);
        frame(ctx, app, vec![]);
        frame(ctx, app, vec![])
    }

    fn shows(ctx: &Context, app: &mut App, text: &str) -> bool {
        render(ctx, app)
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(text)))
    }

    fn click(ctx: &Context, app: &mut App, label: &str) {
        let pos = render(ctx, app)
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        for pressed in [true, false] {
            frame(
                ctx,
                app,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }

    fn journal(f: &Fixture) -> std::path::PathBuf {
        fs::read_dir(&f.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|p| {
                p.is_dir()
                    && p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("drafts-")
            })
            .unwrap()
            .join("batch.intent")
    }

    #[test]
    fn replace_large_batch_requires_confirmation_after_selection_changes() {
        let ctx = Context::default();
        let (_f, mut app) = setup(&ctx);
        let path = app.root.join("A.md");
        let original = "x\n".repeat(252);
        fs::write(&path, &original).unwrap();
        let mut files = crate::parse::Files::new();
        crate::parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
        app.g = Arc::new(Graph::build(&files));
        app.execute(Action::ReplaceVault, &ctx);
        click(&ctx, &mut app, "Literal text");
        frame(&ctx, &mut app, vec![Event::Text("x".into())]);
        click(&ctx, &mut app, "Preview");
        app.finish_batch(&ctx);
        let confirm = "I reviewed this large batch and want to apply it";
        click(&ctx, &mut app, confirm);
        click(&ctx, &mut app, "Line 1");
        click(&ctx, &mut app, "Apply selected");
        assert!(app.batch.is_none());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        click(&ctx, &mut app, confirm);
        click(&ctx, &mut app, "Apply selected");
        app.finish_batch(&ctx);
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!("x{}", "\n".repeat(252))
        );
    }

    #[test]
    fn replace_vault_shortcut_preview_deselect_apply_and_undo() {
        let ctx = Context::default();
        let (_f, mut app) = setup(&ctx);
        let original = "\u{feff}one\r\none\nend\r\n";
        let path = app.root.join("A.md");
        fs::write(&path, original).unwrap();
        let mut files = crate::parse::Files::new();
        crate::parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
        app.g = Arc::new(Graph::build(&files));
        app.visit(
            Place {
                view: View::Note,
                path: "A.md".into(),
                ..Default::default()
            },
            0,
        );
        app.edit_current(true);
        let modifiers = Modifiers::COMMAND | Modifiers::SHIFT;
        let _ = ctx.run(
            RawInput {
                modifiers,
                events: vec![Event::Key {
                    key: Key::H,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ctx| app.shortcuts(ctx),
        );
        assert!(shows(&ctx, &mut app, "Replace in vault"));
        for (hint, value) in [("Literal text", "one"), ("Leave empty to delete", "two")] {
            click(&ctx, &mut app, hint);
            frame(&ctx, &mut app, vec![Event::Text(value.into())]);
        }
        click(&ctx, &mut app, "Preview");
        assert!(app.batch.is_some());
        app.finish_batch(&ctx);
        assert!(shows(&ctx, &mut app, "one → two"));
        click(&ctx, &mut app, "2/2");
        assert!(shows(&ctx, &mut app, "0 of 2 matches"));
        click(&ctx, &mut app, "0/2");
        click(&ctx, &mut app, "Line 2");
        assert!(shows(&ctx, &mut app, "1 of 2 matches"));
        click(&ctx, &mut app, "Apply selected");
        app.finish_batch(&ctx);
        assert!(app.platform.rebuilding);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{feff}two\r\none\nend\r\n"
        );
        assert_eq!(app.author.open_text("A.md"), Some("two\none\nend\n"));
        app.execute(Action::ReplaceVault, &ctx);
        app.finish_batch(&ctx);
        click(&ctx, &mut app, "Undo last replace");
        app.finish_batch(&ctx);
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        assert_eq!(app.author.open_text("A.md"), Some("one\none\nend\n"));
    }

    #[test]
    #[cfg(windows)]
    fn locked_committed_journal_never_offers_rollback_on_restart() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let ctx = Context::default();
        let (f, mut app) = setup(&ctx);
        let store = app.author.batch_store().unwrap();
        let edit = BatchEdit {
            path: "Ref.md".into(),
            expected_base: Some(store.create("Ref.md", "old").unwrap()),
            edits: vec![SpanEdit {
                span: 0..3,
                replacement: "new".into(),
            }],
        };
        let mut lock = None;
        let result = store.apply_batch(&[edit], None, |_, _, _| {
            lock = Some(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .open(journal(&f))
                    .unwrap(),
            );
        });
        assert!(matches!(
            result,
            storage::BatchOutcome::Committed {
                warning: Some(_),
                ..
            }
        ));
        drop(lock);
        app.author.release();
        app.author.reopen_from(Store::at(&app.root, &f.0));
        assert!(shows(&ctx, &mut app, "The batch completed"));
        assert!(!shows(&ctx, &mut app, "Roll back"));
        let store = app.author.batch_store().unwrap();
        assert!(store.rollback_batch(&BTreeSet::new(), |_, _| {}).is_err());
        assert_eq!(store.load("Ref.md").unwrap().text, "new");
        click(&ctx, &mut app, "Discard record");
        click(&ctx, &mut app, "Confirm discard");
        app.finish_batch(&ctx);
        assert!(app.author.batch_store().unwrap().check_intent().is_ok());
    }

    #[test]
    fn legacy_dialog_reopens_for_any_batch_and_archives_the_only_original() {
        let ctx = Context::default();
        let (f, mut app) = setup(&ctx);
        let path = journal(&f);
        let legacy = r#"{"files":[{"path":"Ref.md","original":"only copy","replacement":"current"}],"movement":null}"#;
        fs::write(&path, legacy).unwrap();
        app.author.release();
        app.author.reopen_from(Store::at(&app.root, &f.0));
        click(&ctx, &mut app, "Later");
        assert!(!app.author.modal());
        assert!(!app.request_batch_entry());
        assert!(app.rename.is_none());
        click(&ctx, &mut app, "Roll back");
        app.finish_batch(&ctx);
        assert!(shows(&ctx, &mut app, "Older or unreadable"));
        assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
        click(&ctx, &mut app, "Discard record");
        click(&ctx, &mut app, "Confirm discard");
        app.finish_batch(&ctx);
        assert!(shows(&ctx, &mut app, "Record archived at"));
        assert!(!path.exists());
        assert!(fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .any(|e| fs::read_to_string(e.path()).is_ok_and(|s| s == legacy)));
        click(&ctx, &mut app, "Done");
        assert!(app.request_batch_entry());
    }

    #[test]
    fn move_rollback_rebinds_the_open_copy_and_workspace() {
        let ctx = Context::default();
        let (f, mut app) = setup(&ctx);
        let store = app.author.batch_store().unwrap();
        let movement = storage::BatchMove {
            from: "Old.md".into(),
            to: "New.md".into(),
            expected_base: store.create("Old.md", "old").unwrap(),
            edits: vec![SpanEdit {
                span: 0..3,
                replacement: "new".into(),
            }],
        };
        assert!(std::panic::catch_unwind(|| {
            let _ = store.apply_batch(&[], Some(&movement), |done, _, _| assert_eq!(done, 0));
        })
        .is_err());
        fs::rename(app.root.join("Old.md"), app.root.join("New.md")).unwrap();
        app.author.release();
        app.author.reopen_from(Store::at(&app.root, &f.0));
        app.visit(
            Place {
                view: View::Note,
                path: "New.md".into(),
                ..Default::default()
            },
            0,
        );
        app.edit_current(true);
        assert_eq!(app.author.open_text("New.md"), Some("new"));
        app.author
            .batch_recovery
            .as_mut()
            .unwrap()
            .details
            .push("Rollback failed earlier".into());
        assert!(shows(&ctx, &mut app, "Rollback failed earlier"));
        click(&ctx, &mut app, "Roll back");
        app.finish_batch(&ctx);
        assert!(!shows(&ctx, &mut app, "Rollback failed earlier"));
        assert_eq!(app.ws.current().page.path, "Old.md");
        assert_eq!(app.author.open_text("New.md"), None);
        assert_eq!(app.author.open_text("Old.md"), Some("old"));
        assert!(app.platform.rebuilding);
        assert!(!app.root.join("New.md").exists());
        click(&ctx, &mut app, "Done");
    }

    #[test]
    fn move_back_rekeys_the_copy_even_when_text_restore_fails() {
        let ctx = Context::default();
        let (_f, mut app) = setup(&ctx);
        app.author
            .batch_store()
            .unwrap()
            .create("New.md", "new")
            .unwrap();
        app.visit(
            Place {
                view: View::Note,
                path: "New.md".into(),
                ..Default::default()
            },
            0,
        );
        app.edit_current(true);
        fs::rename(app.root.join("New.md"), app.root.join("Old.md")).unwrap();
        app.author.batch_recovery = Some(Recovery::new(storage::BatchWarning {
            message: "Interrupted".into(),
            committed: false,
        }));
        app.finish_recovery(
            &ctx,
            Ok(Rollback {
                movement: Some(("New.md".into(), "Old.md".into())),
                lines: vec!["Could not restore".into()],
                retained: true,
                ..Default::default()
            }),
        );
        assert_eq!(app.ws.current().page.path, "Old.md");
        assert_eq!(app.author.open_text("New.md"), None);
        assert_eq!(app.author.open_text("Old.md"), Some("new"));
    }

    #[test]
    fn rendered_startup_recovery_requires_confirmation_for_discard() {
        for discard in [true, false] {
            let ctx = Context::default();
            let (f, mut app) = setup(&ctx);
            let store = app.author.batch_store().unwrap();
            let edits = ["A.md", "B.md"].map(|name| BatchEdit {
                path: name.into(),
                expected_base: Some(store.create(name, "old").unwrap()),
                edits: vec![SpanEdit {
                    span: 0..3,
                    replacement: "new".into(),
                }],
            });
            assert!(std::panic::catch_unwind(|| {
                let _ = store.apply_batch(&edits, None, |i, _, _| assert_eq!(i, 0));
            })
            .is_err());
            app.author.release();
            app.author.reopen_from(Store::at(&app.root, &f.0));
            let click = |app: &mut App, label: &str| click(&ctx, app, label);
            click(&mut app, "Discard record");
            assert!(app.batch.is_none());
            assert!(app.author.batch_store().unwrap().check_intent().is_err());
            if discard {
                click(&mut app, "Confirm discard");
            } else {
                click(&mut app, "Cancel");
                click(&mut app, "Roll back");
            }
            assert!(app.batch.is_some());
            app.finish_batch(&ctx);
            let store = app.author.batch_store().unwrap();
            assert!(store.check_intent().is_ok());
            assert_eq!(
                store.load("A.md").unwrap().text,
                if discard { "new" } else { "old" }
            );
            assert_eq!(store.load("B.md").unwrap().text, "old");
            click(&mut app, "Done");
            assert!(app.author.batch_recovery.is_none());
        }
    }
}
