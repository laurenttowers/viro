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
    warning: Option<String>,
    lines: Vec<String>,
    confirm: bool,
    hidden: bool,
}

impl Recovery {
    pub(super) fn visible(&self) -> bool {
        !self.hidden
    }

    pub(super) fn new(warning: String) -> Self {
        Self {
            warning: Some(warning),
            lines: Vec::new(),
            confirm: false,
            hidden: false,
        }
    }
}

impl App {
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
        match job.worker.join() {
            Ok(finish) => finish(self, ctx),
            Err(_) => {
                self.rename = None;
                self.feed = watch::start(self.root.clone(), ctx.clone());
                self.platform
                    .warning("Batch worker stopped. Review disk changes before retrying.");
            }
        }
        if let Some(error) = self
            .author
            .batch_store()
            .and_then(|s| s.check_intent().err())
        {
            let recovery = self
                .author
                .batch_recovery
                .get_or_insert_with(|| Recovery::new(error.to_string()));
            recovery.hidden = false;
            recovery.confirm = false;
        }
        ctx.request_repaint();
    }

    pub(super) fn batch_dialog(&mut self, ctx: &Context) {
        if self.batch.is_some()
            || self.platform.close_failed
            || self.pending_root.is_some()
            || self.catalog_exit.is_some()
        {
            return;
        }
        let Some(mut recovery) = self.author.batch_recovery.take() else {
            self.rename_dialog(ctx);
            return;
        };
        if recovery.hidden && self.rename.is_none() {
            self.author.batch_recovery = Some(recovery);
            return;
        }
        recovery.hidden = false;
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
                            ui.colored_label(tokens().warning, warning);
                        }
                        for line in &recovery.lines {
                            ui.label(line);
                        }
                    });
                if recovery.warning.is_none() {
                    close = ui_button(ui, "Done", ButtonVariant::Primary).clicked();
                } else if recovery.confirm {
                    ui.label("Discard this record permanently? Files will stay as they are. You won’t be able to roll back this batch.");
                    ui.horizontal_wrapped(|ui| {
                        if ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked() {
                            recovery.confirm = false;
                        }
                        discard = ui_button(ui, "Confirm discard", ButtonVariant::Danger).clicked();
                    });
                } else {
                    ui.label("Roll back only files that still match the batch. Changed and missing files will be skipped. Choose Later to review again on the next move or restart.");
                    ui.horizontal_wrapped(|ui| {
                        close = ui_button(ui, "Later", ButtonVariant::Ghost).clicked();
                        recovery.confirm =
                            ui_button(ui, "Discard record", ButtonVariant::Danger).clicked();
                        rollback = ui_button(ui, "Roll back", ButtonVariant::Primary).clicked();
                    });
                }
            },
        );
        if close || modal.should_close() {
            self.rename = None;
            if recovery.warning.is_none() {
                return;
            }
            recovery.confirm = false;
            recovery.hidden = true;
        } else if rollback || discard {
            self.rename = None;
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
                        store.discard_intent()?;
                        Ok(Rollback {
                            lines: vec!["Record discarded. Files left unchanged.".into()],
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
        let report = match result {
            Ok(report) => report,
            Err(e) => {
                recovery.lines = vec![e.to_string()];
                return;
            }
        };
        recovery.lines = report.lines;
        if !report.retained {
            recovery.warning = None;
        }
        if !report.restored.is_empty() || report.movement.is_some() {
            self.feed = watch::start(self.root.clone(), ctx.clone());
            self.platform.rebuilding = true;
            let movement = report
                .movement
                .as_ref()
                .map(|(a, b)| (a.as_str(), b.as_str()));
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
            let frame = |app: &mut App, events| {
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
            };
            let click = |app: &mut App, label: &str| {
                frame(app, vec![]);
                frame(app, vec![]);
                let out = frame(app, vec![]);
                let pos = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"));
                for pressed in [true, false] {
                    frame(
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
            };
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
