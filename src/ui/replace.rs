//! A single review belongs to this window and space. Only the shared batch
//! worker may publish edits or their inverse.
use super::*;
use std::collections::BTreeSet;
use storage::{BatchEdit, BatchOutcome, Snapshot, SpanEdit, Store};

mod scan;
#[cfg(test)]
mod tests;
use scan::{Preview, Query, Scope};

#[derive(Default)]
pub(super) struct State {
    review: Option<Review>,
    undo: Option<Arc<Vec<Inverse>>>,
}

impl State {
    pub(super) fn open(&self) -> bool {
        self.review.is_some()
    }

    pub(super) fn close_review(&mut self) {
        self.review = None;
    }
}

#[derive(Default)]
struct Review {
    query: Query,
    preview: Option<Preview>,
    messages: Vec<String>,
    confirmed: bool,
    undo_blocked: Vec<String>,
}

struct Inverse {
    path: String,
    written: [u8; 32],
    edits: Vec<SpanEdit>,
}

impl Inverse {
    fn prepare(edit: &BatchEdit) -> Result<Self, String> {
        let base = edit
            .expected_base
            .as_ref()
            .ok_or("Missing preview snapshot.")?;
        if base.text.contains('\0') || edit.edits.iter().any(|e| e.replacement.contains('\0')) {
            return Err(scan::NUL_NOTE.into());
        }
        let next = base.splice(&edit.edits).map_err(|e| e.to_string())?;
        let mut edits = Vec::new();
        let (mut old, mut new) = (0, 0);
        for change in &edit.edits {
            new += change.span.start - old;
            let end = new + change.replacement.len();
            edits.push(SpanEdit {
                span: new..end,
                replacement: base.text[change.span.clone()].to_owned(),
            });
            old = change.span.end;
            new = end;
        }
        // Removing a prefix can expose a new BOM or form a CRLF. Never offer
        // an inverse whose normalized coordinates would lose those bytes.
        if !next.splice(&edits).is_ok_and(|original| original == *base) {
            return Err(
                "This change would alter BOM or line break interpretation. Narrow the selection."
                    .into(),
            );
        }
        Ok(Self {
            path: edit.path.clone(),
            written: next.digest(),
            edits,
        })
    }

    fn check(&self, store: &Store) -> Result<Snapshot, String> {
        let current = store.batch_base(&self.path).map_err(|e| e.to_string())?;
        if current.digest() != self.written {
            return Err("The file changed after replacement.".into());
        }
        Ok(current)
    }
}

fn protected_message(path: &str) -> String {
    format!("{path} · Unsaved draft, pending write or edit error. Save or resolve it first.")
}

fn protected(author: &author::Desk) -> BTreeSet<String> {
    author
        .protected_copies()
        .map(|(path, _, _)| path.to_lowercase())
        .collect()
}

fn needs_confirmation(files: usize, matches: usize) -> bool {
    files > 25 || matches > 250
}

impl Preview {
    fn selected(self, replacement: &str) -> Vec<BatchEdit> {
        self.files
            .into_iter()
            .filter_map(|file| {
                let edits: Vec<_> = file
                    .hits
                    .into_iter()
                    .filter(|hit| hit.selected)
                    .map(|hit| SpanEdit {
                        span: hit.span,
                        replacement: replacement.into(),
                    })
                    .collect();
                (!edits.is_empty()).then_some(BatchEdit {
                    path: file.path,
                    expected_base: Some(file.base),
                    edits,
                })
            })
            .collect()
    }

    fn rows(&mut self, ui: &mut Ui, confirmed: &mut bool) -> bool {
        let mut files = 0;
        let mut matches = 0;
        let mut links = 0;
        let mut rows = Vec::with_capacity(self.count + self.files.len());
        for (i, file) in self.files.iter().enumerate() {
            rows.push((i, None));
            let mut selected = 0;
            for (j, hit) in file.hits.iter().enumerate() {
                rows.push((i, Some(j)));
                selected += usize::from(hit.selected);
                links += usize::from(hit.link && hit.selected);
            }
            matches += selected;
            files += usize::from(selected > 0);
        }
        ui.strong(format!(
            "Selected {files} of {} files · {matches} of {} matches",
            self.files.len(),
            self.count
        ));
        if links > 0 {
            ui.colored_label(
                tokens().warning,
                format!(
                    "{links} selected matches in links. Literal edits may change link targets."
                ),
            );
        }
        let large = needs_confirmation(files, matches);
        if large {
            ui_checkbox(
                ui,
                confirmed,
                "I reviewed this large batch and want to apply it",
            );
        }
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = SPACE_XS;
        ScrollArea::vertical()
            .id_salt("replace-results")
            .max_height((ui.ctx().content_rect().height() - 420.).clamp(78., 400.))
            .show_rows(
                ui,
                CONTROL_SM,
                rows.len() + self.skipped.len(),
                |ui, visible| {
                    for row in visible {
                        ui.horizontal(|ui| {
                            ui.set_height(CONTROL_SM);
                            if let Some(message) = self.skipped.get(row) {
                                ui.add(
                                    Label::new(RichText::new(message).color(tokens().warning))
                                        .truncate(),
                                )
                                .on_hover_text(message);
                                return;
                            }
                            let (i, hit) = rows[row - self.skipped.len()];
                            let file = &mut self.files[i];
                            if let Some(j) = hit {
                                ui.add_space(SPACE_XL);
                                let hit = &mut file.hits[j];
                                changed |= ui_checkbox(
                                    ui,
                                    &mut hit.selected,
                                    &format!("Line {}", hit.line),
                                )
                                .changed();
                                if hit.link {
                                    ui.colored_label(tokens().warning, "Link");
                                }
                                ui.add(Label::new(&hit.snippet).truncate())
                                    .on_hover_text(&hit.snippet);
                            } else {
                                let n = file.hits.iter().filter(|hit| hit.selected).count();
                                let mut all = n == file.hits.len();
                                if ui_checkbox(ui, &mut all, &format!("{n}/{}", file.hits.len()))
                                    .changed()
                                {
                                    for hit in &mut file.hits {
                                        hit.selected = all;
                                    }
                                    changed = true;
                                }
                                ui.add(Label::new(RichText::new(&file.path).strong()).truncate())
                                    .on_hover_text(&file.path);
                            }
                        });
                    }
                },
            );
        if changed {
            *confirmed = false;
            ui.ctx().request_repaint();
        }
        !changed && matches > 0 && (!large || *confirmed)
    }
}

#[derive(PartialEq)]
enum Request {
    Preview,
    Apply,
    Undo,
    Close,
}

impl Review {
    fn contents(&mut self, ui: &mut Ui, writable: bool) -> (bool, bool) {
        let q = &mut self.query;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Find");
            changed |= ui_text_input(ui, &mut q.find, "Literal text", None).changed();
        });
        ui.horizontal(|ui| {
            ui.label("Replace");
            changed |=
                ui_text_input(ui, &mut q.replacement, "Leave empty to delete", None).changed();
        });
        ui.horizontal_wrapped(|ui| {
            let mut sensitive = !q.ignore_case;
            changed |= ui_checkbox(ui, &mut sensitive, "Case sensitive").changed();
            q.ignore_case = !sensitive;
            changed |= ui_checkbox(ui, &mut q.word, "Whole word").changed();
            changed |= ui_checkbox(ui, &mut q.frontmatter, "Include frontmatter").changed();
            changed |= ui_checkbox(ui, &mut q.code, "Include code").changed();
        });
        changed |= ui_segmented(
            ui,
            "replace-scope",
            &mut q.scope,
            &[
                (Scope::Vault, "Whole vault"),
                (Scope::Folder, "Current folder"),
                (Scope::Subtree, "Folder and subfolders"),
            ],
        );
        if changed {
            self.preview = None;
            self.messages.clear();
            self.confirmed = false;
        }
        let scope_ok = q.scope == Scope::Vault || q.folder.is_some();
        if !writable {
            ui.colored_label(tokens().warning, "This space is read-only.");
        } else if !scope_ok {
            ui.colored_label(tokens().warning, "Open a note to search its folder.");
        } else if q.scope != Scope::Vault {
            ui.add(Label::new(format!("/{}", q.folder.as_deref().unwrap_or_default())).truncate());
        }
        if !self.messages.is_empty() || !self.undo_blocked.is_empty() {
            ScrollArea::vertical()
                .id_salt("replace-errors")
                .max_height(80.)
                .show(ui, |ui| {
                    for message in self.messages.iter().chain(&self.undo_blocked) {
                        ui.colored_label(tokens().warning, message);
                    }
                });
        }
        let ready = self
            .preview
            .as_mut()
            .is_some_and(|p| p.rows(ui, &mut self.confirmed));
        (scope_ok && !q.find.is_empty(), ready)
    }

    fn show(&mut self, ui: &mut Ui, writable: bool, undo: Option<usize>) -> Option<Request> {
        // Leave room for modal margins, the title and a fixed action row.
        let reserved = 2. * 18. + CONTROL_MD * 2. + SPACE_MD * 3.;
        let (can_preview, ready) = ScrollArea::vertical()
            .id_salt("replace-review")
            .max_height((ui.ctx().content_rect().height() - reserved).max(1.))
            .show(ui, |ui| self.contents(ui, writable))
            .inner;
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui_button(ui, "Close", ButtonVariant::Ghost).clicked() {
                action = Some(Request::Close);
            }
            if ui_button_enabled(
                ui,
                writable && can_preview,
                "Preview",
                ButtonVariant::Secondary,
            )
            .clicked()
            {
                action = Some(Request::Preview);
            }
            if ui_button_enabled(
                ui,
                writable && ready,
                "Apply selected",
                ButtonVariant::Primary,
            )
            .clicked()
            {
                action = Some(Request::Apply);
            }
            if let Some(n) = undo {
                if ui_button_enabled(
                    ui,
                    writable && self.undo_blocked.is_empty(),
                    "Undo last replace",
                    ButtonVariant::Secondary,
                )
                .on_hover_text(format!(
                    "Restore all {n} files from the last replacement in this session."
                ))
                .clicked()
                {
                    action = Some(Request::Undo);
                }
            }
        });
        action
    }
}

struct Completion {
    outcome: BatchOutcome,
    // None identifies a successful undo, which consumes the previous record.
    inverse: Option<Vec<Inverse>>,
}

impl App {
    pub(super) fn open_replace(&mut self, ctx: &Context) {
        if !self.request_batch_entry() || self.rename.is_some() || self.replace.open() {
            return;
        }
        let mut review = Review::default();
        if self.ws.view() == View::Note {
            review.query.folder = Some(scan::folder(&self.ws.current().page.path).to_owned());
        }
        if let Some(undo) = self.replace.undo.clone() {
            let drafts = protected(&self.author);
            let result = self.start_batch(
                ctx,
                "Checking last replacement",
                move |store, progress| {
                    let mut blocked = Vec::new();
                    for (i, file) in undo.iter().enumerate() {
                        progress.set(i, undo.len());
                        if drafts.contains(&file.path.to_lowercase()) {
                            blocked.push(format!(
                                "Undo unavailable · {}",
                                protected_message(&file.path)
                            ));
                        } else if let Err(e) = file.check(store) {
                            blocked.push(format!("Undo unavailable · {} · {e}", file.path));
                        }
                    }
                    blocked
                },
                |app, _, blocked| {
                    if let Some(review) = &mut app.replace.review {
                        review.undo_blocked = blocked;
                    }
                },
            );
            if let Err(e) = result {
                review.undo_blocked.push(e);
            }
        }
        self.replace.review = Some(review);
    }

    pub(super) fn replace_dialog(&mut self, ctx: &Context) {
        let Some(mut review) = self.replace.review.take() else {
            return;
        };
        let modal = ui_modal(
            ctx,
            Id::new("replace-vault"),
            "Replace in vault",
            660.,
            |ui| {
                review.show(
                    ui,
                    self.author.is_open(),
                    self.replace.undo.as_ref().map(|u| u.len()),
                )
            },
        );
        if modal.should_close() || modal.inner == Some(Request::Close) {
            return;
        }
        if let Some(request) = modal.inner {
            review.messages.clear();
            if let Err(e) = self.run_replace(ctx, &mut review, request) {
                review.messages.push(e);
            }
        }
        self.replace.review = Some(review);
    }

    fn run_replace(
        &mut self,
        ctx: &Context,
        review: &mut Review,
        request: Request,
    ) -> Result<(), String> {
        if !self.request_batch_entry() {
            return Err("Resolve the pending batch before retrying.".into());
        }
        let drafts = protected(&self.author);
        let preview = review.preview.take();
        let confirmed = std::mem::take(&mut review.confirmed);
        match request {
            Request::Preview => {
                let query = review.query.clone();
                let graph = self.g.clone();
                self.start_batch(
                    ctx,
                    "Scanning notes",
                    move |store, progress| {
                        query.scan(store, &graph.files[..graph.notes], &drafts, progress)
                    },
                    |app, _, result| {
                        if let Some(review) = &mut app.replace.review {
                            match result {
                                Ok(preview) => review.preview = Some(preview),
                                Err(e) => review.messages.push(e),
                            }
                        }
                    },
                )
            }
            Request::Apply => {
                let preview = preview.ok_or("Preview again before applying.")?;
                for file in &preview.files {
                    if file.hits.iter().any(|h| h.selected)
                        && drafts.contains(&file.path.to_lowercase())
                    {
                        return Err(protected_message(&file.path));
                    }
                }
                let replacement = review.query.replacement.clone();
                self.start_batch(
                    ctx,
                    "Replacing text",
                    move |store, progress| {
                        let edits = preview.selected(&replacement);
                        if edits.is_empty() {
                            return Err("Nothing selected.".into());
                        }
                        if !confirmed
                            && needs_confirmation(
                                edits.len(),
                                edits.iter().map(|e| e.edits.len()).sum(),
                            )
                        {
                            return Err(
                                "Review and confirm this large batch before applying.".into()
                            );
                        }
                        let inverse = edits
                            .iter()
                            .map(|e| {
                                Inverse::prepare(e).map_err(|why| format!("{} · {why}", e.path))
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        let outcome =
                            store.apply_batch(&edits, None, |n, total, _| progress.set(n, total));
                        Ok(Completion {
                            outcome,
                            inverse: Some(inverse),
                        })
                    },
                    |app, ctx, result| app.complete_replace(ctx, result, Request::Apply),
                )
            }
            Request::Undo => {
                let undo = self.replace.undo.clone().ok_or("No replacement to undo.")?;
                for file in undo.iter() {
                    if drafts.contains(&file.path.to_lowercase()) {
                        return Err(protected_message(&file.path));
                    }
                }
                self.start_batch(
                    ctx,
                    "Undoing replacement",
                    move |store, progress| {
                        let mut edits = Vec::new();
                        for file in undo.iter() {
                            let base = file
                                .check(store)
                                .map_err(|e| format!("Undo unavailable · {} · {e}", file.path))?;
                            edits.push(BatchEdit {
                                path: file.path.clone(),
                                expected_base: Some(base),
                                edits: file.edits.clone(),
                            });
                        }
                        let outcome =
                            store.apply_batch(&edits, None, |n, total, _| progress.set(n, total));
                        Ok(Completion {
                            outcome,
                            inverse: None,
                        })
                    },
                    |app, ctx, result| app.complete_replace(ctx, result, Request::Undo),
                )
            }
            Request::Close => Ok(()),
        }
    }

    fn complete_replace(
        &mut self,
        ctx: &Context,
        result: Result<Completion, String>,
        request: Request,
    ) {
        let mut errors = Vec::new();
        match result {
            Err(e) => errors.push(e),
            Ok(Completion { outcome, inverse }) => {
                self.feed = watch::start(self.root.clone(), ctx.clone());
                self.platform.rebuilding = true;
                match outcome {
                    BatchOutcome::Committed { applied, warning } => {
                        self.author.reload_batch(None, &applied);
                        let message = if inverse.is_some() {
                            format!(
                                "Replaced text in {} files. Reopen Replace in vault to undo.",
                                applied.len()
                            )
                        } else {
                            format!("Undid replacement in {} files.", applied.len())
                        };
                        self.replace.undo = inverse.map(Arc::new);
                        self.replace.review = None;
                        self.platform.notify(&message, false);
                        if let Some(warning) = warning {
                            self.platform.warning(&warning);
                        }
                        return;
                    }
                    BatchOutcome::Aborted { conflicts } => {
                        errors.extend(
                            conflicts
                                .into_iter()
                                .map(|(path, e)| format!("{path} · {e}")),
                        );
                    }
                    BatchOutcome::Failed {
                        error: (path, e),
                        restored,
                        still_modified,
                        warning,
                    } => {
                        errors.push(format!("{path} · {e}"));
                        if !restored.is_empty() {
                            errors.push(format!("Restored {} earlier writes.", restored.len()));
                        }
                        let mut reload = Vec::new();
                        for (path, e) in still_modified {
                            errors.push(format!("Rollback failed · {path} · {e}"));
                            reload.push(path);
                        }
                        errors.extend(warning);
                        self.author.reload_batch(None, &reload);
                    }
                }
            }
        }
        if let Some(recovery) = &mut self.author.batch_recovery {
            recovery.details = errors;
            self.replace.review = None;
        } else if let Some(review) = &mut self.replace.review {
            if request == Request::Undo {
                errors.push("Reopen Replace in vault to check Undo again.".into());
                review.undo_blocked = errors;
            } else {
                errors.push("Preview again to review current files.".into());
                review.messages = errors;
            }
        }
    }
}
