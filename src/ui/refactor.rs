//! Rename review uses the same all-file inventory and resolver as the graph.
//! Byte spans refer to immutable LF-normalized note bodies until publication.
use super::*;
use crate::parse::{scan_move_links, Index, LinkSpan, MoveLinks};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::mpsc,
    time::{Duration, Instant},
};
use storage::{BatchEdit, BatchMove, BatchOutcome, SpanEdit, Store};

struct Rewrite {
    span: Range<usize>,
    replacement: String,
    incoming: bool,
}

#[derive(Default)]
struct Plan {
    changes: BTreeMap<String, Vec<Rewrite>>,
    manual: usize,
    warnings: Vec<String>,
    blocked: Vec<String>,
    edits: Vec<BatchEdit>,
    movement: Option<BatchMove>,
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn relative(source: &str, target: &str) -> String {
    let mut from = folder(source)
        .split('/')
        .filter(|s| !s.is_empty())
        .peekable();
    let mut to = target.split('/').peekable();
    while from.peek().is_some() && from.peek() == to.peek() {
        from.next();
        to.next();
    }
    from.map(|_| "..").chain(to).collect::<Vec<_>>().join("/")
}

fn without_md(name: &str) -> &str {
    name.split_at_checked(name.len().saturating_sub(3))
        .filter(|(_, ext)| ext.eq_ignore_ascii_case(".md"))
        .map(|(stem, _)| stem)
        .unwrap_or(name)
}

fn stem(path: &str) -> String {
    without_md(path.rsplit(['/', '\\']).next().unwrap_or(path)).to_lowercase()
}

// Compute a lexical target without reading or following an unindexed file.
fn lexical_target(source: &str, path: &str) -> Option<String> {
    let mut parts: Vec<_> = folder(source)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

const MARKDOWN: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'%')
    .add(b'\'')
    .add(b'&')
    .add(b'=')
    .add(b'#')
    .add(b'(')
    .add(b')')
    .add(b'[')
    .add(b']')
    .add(b'`')
    .add(b'<')
    .add(b'>')
    .add(b'"')
    .add(b'\\');

fn replacement(
    index: &Index,
    files: &[String],
    source: &str,
    target: &str,
    link: &LinkSpan,
    ambiguous: bool,
) -> Option<String> {
    let r = &link.reference;
    let original = r.target.replace('\\', "/");
    let mut path = if original.starts_with('/') {
        format!("/{target}")
    } else if r.wiki && !original.starts_with("./") && !original.starts_with("../") {
        target.to_owned()
    } else {
        let rel = relative(source, target);
        if (r.wiki || original.starts_with("./")) && !rel.starts_with("../") {
            format!("./{rel}")
        } else {
            rel
        }
    };
    let resolves = |name: &str| {
        index
            .resolve_from(source, r.wiki, name)
            .is_some_and(|i| files[i] == target)
    };
    // A supposedly full wiki path can itself be a suffix of a closer note.
    if !resolves(&path) || (ambiguous && !path.contains('/')) {
        let rel = relative(source, target);
        path = if rel.starts_with("../") {
            rel
        } else {
            format!("./{rel}")
        };
    }
    if without_md(&original) == original && resolves(without_md(&path)) {
        path.truncate(without_md(&path).len());
    }
    if !resolves(&path) {
        return None;
    }
    encode_path(r.wiki, path)
}

fn encode_path(wiki: bool, path: String) -> Option<String> {
    if wiki {
        if path.trim() != path || path.contains(['[', ']', '#', '^', '|', '\x60']) {
            return None;
        }
        Some(path)
    } else {
        Some(utf8_percent_encode(&path, MARKDOWN).to_string())
    }
}

fn rebase_missing(after: &Index, from: &str, to: &str, link: &LinkSpan) -> Option<String> {
    let r = &link.reference;
    let path = r.target.replace('\\', "/");
    if path.contains(['\u{fffd}', ':', '?']) {
        return None;
    }
    let target = lexical_target(from, &path)?;
    let mut rel = relative(to, &target);
    if !rel.starts_with("../") {
        rel = format!("./{rel}");
    }
    if after.resolve_from(to, r.wiki, &rel).is_some() {
        return None;
    }
    encode_path(r.wiki, rel)
}

fn ambiguous_stem(paths: &[String], name: &str) -> bool {
    paths
        .iter()
        .filter(|path| stem(path) == name)
        .nth(1)
        .is_some()
}

// An unterminated tag can obscure a destination beyond the reported token.
// Check the whole note, retaining the block for uncertain entities or escapes.
fn may_reference_move(text: &str, old: &str, new: &str) -> bool {
    let mentions = |s: &str| {
        let folded = s.to_lowercase();
        folded.contains(old) || folded.contains(new)
    };
    if mentions(text)
        || text.as_bytes().windows(2).any(|pair| match pair[0] {
            b'&' => pair[1] == b'#' || pair[1].is_ascii_alphabetic(),
            b'\\' => pair[1].is_ascii_punctuation(),
            _ => false,
        })
    {
        return true;
    }
    // HTML URLs discard embedded tabs and line breaks before decoding.
    let compact = text.replace(['\t', '\r', '\n'], "");
    mentions(&compact)
        || (compact.contains('%') && mentions(&percent_decode_str(&compact).decode_utf8_lossy()))
}

impl Plan {
    fn build(graph: &Graph, from: &str, to: &str, store: Option<&Store>) -> Self {
        let mut plan = Self::default();
        if store.is_none() {
            plan.blocked.push("This space is read-only.".into());
        }
        if let Err(e) = storage::validate(to) {
            plan.blocked.push(e.to_string());
            return plan;
        }
        let Some(id) = graph
            .path_id(from)
            .filter(|&i| i < graph.notes && graph.nodes[i].path == from)
        else {
            plan.blocked
                .push("The source note is no longer indexed.".into());
            return plan;
        };
        let destination = to.to_lowercase();
        if graph.files.iter().any(|p| p.to_lowercase() == destination) {
            plan.blocked.push("Choose a different, unused path.".into());
            return plan;
        }
        let destination = match store.map(|s| s.destination(to)).transpose() {
            Ok(path) => path,
            Err(e) => {
                plan.blocked.push(e.to_string());
                return plan;
            }
        };
        let to = destination.as_deref().unwrap_or(to);
        let before = Index::new(&graph.files);
        let mut files = graph.files.to_vec();
        files[id] = to.into();
        files[..graph.notes].sort_unstable();
        let after = Index::new(&files);
        let old_stem = stem(from);
        let new_stem = stem(to);
        let old_ambiguous = ambiguous_stem(&graph.files, &old_stem);
        let new_ambiguous = ambiguous_stem(&files, &new_stem);
        for (i, node) in graph.nodes[..graph.notes].iter().enumerate() {
            let src = if i == id { to } else { &node.path };
            let moved_folder = i == id && folder(from) != folder(to);
            let mut rewrites = Vec::new();
            let MoveLinks {
                links,
                manual,
                ambiguous,
            } = scan_move_links(&node.info.source);
            let affected = !ambiguous.is_empty()
                && (moved_folder || may_reference_move(&node.info.source, &old_stem, &new_stem));
            for r in ambiguous {
                plan.manual += 1;
                let line = node.info.lines.partition_point(|&off| off <= r.offset);
                let message = format!(
                    "{} · line {line} · HTML link requires manual review “{}”",
                    node.path, r.target
                );
                if affected {
                    plan.blocked.push(message);
                } else {
                    plan.warnings.push(message);
                }
            }
            for r in manual {
                let old = before.resolve(i, false, &r.target);
                let actual = after
                    .resolve_from(src, false, &r.target)
                    .map(|j| files[j].as_str());
                let outgoing = moved_folder && !r.target.starts_with(['/', '\\']);
                if old == Some(id) || outgoing || old.map(|j| graph.files[j].as_str()) != actual {
                    plan.manual += 1;
                    let line = node.info.lines.partition_point(|&off| off <= r.offset);
                    let message = format!("{} · line {line} · Reference definition or HTML link requires manual review (unchanged) “{}”", node.path, r.target);
                    if outgoing || old.is_some() {
                        plan.blocked.push(message);
                    } else {
                        plan.warnings.push(message);
                    }
                }
            }
            for link in links {
                let r = &link.reference;
                let old = before.resolve(i, r.wiki, &r.target);
                let incoming = old == Some(id);
                let expected = old.map(|j| if j == id { to } else { &graph.files[j] });
                let actual = after
                    .resolve_from(src, r.wiki, &r.target)
                    .map(|j| files[j].as_str());
                let short = r.wiki && !r.target.contains(['/', '\\']);
                let ambiguous = short
                    && ((old_ambiguous && stem(&r.target) == old_stem)
                        || (new_ambiguous && stem(&r.target) == new_stem));
                let path = r.target.replace('\\', "/");
                let outgoing = moved_folder
                    && !path.starts_with('/')
                    && (!r.wiki || path.starts_with("./") || path.starts_with("../"));
                let line = node
                    .info
                    .lines
                    .partition_point(|&off| off <= link.span.start);
                if ambiguous
                    || (!incoming && !outgoing && expected != actual)
                    || (outgoing && expected.is_none())
                {
                    let reason = if ambiguous {
                        "Ambiguous short link"
                    } else {
                        "Check resolution"
                    };
                    plan.warnings.push(format!(
                        "{} · line {line} · {reason} “{}” · {} → {}",
                        node.path,
                        r.target,
                        old.map_or("missing", |j| &graph.files[j]),
                        actual.unwrap_or("missing")
                    ));
                }
                let new = if let (Some(target), Some(original_id)) = (expected, old) {
                    // Name lookup can mask a broken Markdown path. Keep the
                    // original spelling only for genuine name-lookup links.
                    let local = outgoing
                        && !r.wiki
                        && lexical_target(from, &path).is_some_and(|p| {
                            let p = p.to_lowercase();
                            let old = graph.files[original_id].to_lowercase();
                            old == p || old == format!("{p}.md")
                        });
                    if actual == Some(target) && !ambiguous && !local && (!incoming || r.wiki) {
                        continue;
                    }
                    replacement(&after, &files, src, target, &link, ambiguous)
                } else if outgoing {
                    rebase_missing(&after, from, to, &link)
                } else {
                    continue;
                };
                let Some(new) = new else {
                    plan.blocked.push(format!(
                        "{} · line {line} · Cannot safely express a link to {}.",
                        node.path,
                        expected.unwrap_or(&r.target)
                    ));
                    continue;
                };
                if new != node.info.source[link.span.clone()] {
                    rewrites.push(Rewrite {
                        span: link.span,
                        replacement: new,
                        incoming,
                    });
                }
            }
            if !rewrites.is_empty() || i == id {
                if let Some(store) = store {
                    match store.batch_base(&node.path) {
                        Ok(base) if base.text == *node.info.source => {
                            let edits = rewrites
                                .iter()
                                .map(|change| SpanEdit {
                                    span: change.span.clone(),
                                    replacement: change.replacement.clone(),
                                })
                                .collect();
                            if i == id {
                                plan.movement = Some(BatchMove {
                                    from: from.into(),
                                    to: to.into(),
                                    expected_base: base,
                                    edits,
                                });
                            } else {
                                plan.edits.push(BatchEdit {
                                    path: node.path.clone(),
                                    expected_base: Some(base),
                                    edits,
                                });
                            }
                        }
                        Ok(_) => plan
                            .blocked
                            .push(format!("{} changed on disk. Refresh the index.", node.path)),
                        Err(e) => plan.blocked.push(format!("{} · {e}", node.path)),
                    }
                }
                plan.changes.insert(node.path.clone(), rewrites);
            }
        }
        plan
    }

    fn protected(&self, author: &author::Desk, graph: &Graph, from: &str, to: &str) -> Vec<String> {
        let mut index = None;
        let source_stem = stem(from);
        let destination_stem = stem(to);
        author
            .protected_copies()
            .filter(|(path, text, _)| {
                self.changes
                    .keys()
                    .any(|p| p.to_lowercase() == path.to_lowercase())
                    || path.to_lowercase() == to.to_lowercase()
                    || {
                        let MoveLinks {
                            links,
                            manual,
                            ambiguous,
                        } = scan_move_links(text);
                        (!ambiguous.is_empty()
                            && may_reference_move(text, &source_stem, &destination_stem))
                            || links
                                .into_iter()
                                .map(|l| l.reference)
                                .chain(manual)
                                .any(|r| {
                                    let old = index
                                        .get_or_insert_with(|| Index::new(&graph.files))
                                        .resolve_from(path, r.wiki, &r.target);
                                    old.is_some_and(|id| graph.files[id] == from)
                                        || stem(&r.target) == destination_stem
                                })
                    }
            })
            .map(|(path, _, _)| {
                format!("{path} · Unsaved draft or pending write. Save or resolve it first.")
            })
            .collect()
    }
}

struct Preview {
    graph: Arc<Graph>,
    to: String,
    plan: Plan,
}

pub(super) struct Review {
    from: String,
    to: String,
    changed: Instant,
    preview: Option<Preview>,
    pending: Option<mpsc::Receiver<Preview>>,
    revisions: Option<Vec<(String, u64)>>,
    drafts: Vec<String>,
    errors: Vec<String>,
}

impl Review {
    pub(super) fn new(path: &str) -> Self {
        Self {
            from: path.into(),
            to: path.into(),
            changed: Instant::now(),
            preview: None,
            pending: None,
            revisions: None,
            drafts: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn refresh(&mut self, ctx: &Context, app: &App) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(preview) => {
                    self.preview = Some(preview);
                    self.revisions = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(40));
                    return;
                }
                Err(_) => self
                    .errors
                    .push("Preview worker stopped. Reopen to retry.".into()),
            }
            self.pending = None;
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.to == self.to && Arc::ptr_eq(&preview.graph, &app.g))
        {
            return;
        }
        self.preview = None;
        if !self.errors.is_empty() || self.from == self.to {
            return;
        }
        let delay = Duration::from_millis(180).saturating_sub(self.changed.elapsed());
        if !delay.is_zero() {
            ctx.request_repaint_after(delay);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (from, to, graph) = (self.from.clone(), self.to.clone(), app.g.clone());
        let store = app.author.batch_store().cloned();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let plan = Plan::build(&graph, &from, &to, store.as_deref());
            let _ = tx.send(Preview { graph, to, plan });
            ctx.request_repaint();
        });
    }

    fn show(&mut self, ui: &mut Ui, app: &App) -> bool {
        ui.label(format!("From   {}", self.from));
        ui.label("Destination in this space · choose an existing folder");
        if ui
            .add(
                TextEdit::singleline(&mut self.to)
                    .desired_width(f32::INFINITY)
                    .hint_text("Folder/Note.md"),
            )
            .changed()
        {
            self.changed = Instant::now();
            self.preview = None;
            self.errors.clear();
        }
        self.refresh(ui.ctx(), app);
        let mut ready = false;
        ScrollArea::vertical()
            .max_height((ui.ctx().content_rect().height() - 300.).clamp(80., 420.))
            .show(ui, |ui| {
                for error in &self.errors {
                    ui.colored_label(tokens().warning, error);
                }
                if !app.author.is_open() && self.preview.is_none() {
                    ui.colored_label(tokens().warning, "This space is read-only.");
                }
                let Some(preview) = &self.preview else {
                    if self.errors.is_empty() {
                        ui.weak(if self.to == self.from {
                            "Enter a new path ending in .md."
                        } else {
                            "Checking links…"
                        });
                    }
                    return;
                };
                let plan = &preview.plan;
                let revisions: Vec<_> = app.author.protected_copies()
                    .map(|(path, _, rev)| (path.to_owned(), rev)).collect();
                if self.revisions.as_ref() != Some(&revisions) {
                    self.drafts = plan.protected(&app.author, &app.g, &self.from, &self.to);
                    self.revisions = Some(revisions);
                }
                ready = app.author.is_open()
                    && plan.movement.is_some()
                    && self.drafts.is_empty()
                    && plan.blocked.is_empty()
                    && self.errors.is_empty();
                let incoming = plan
                    .changes
                    .values()
                    .flatten()
                    .filter(|r| r.incoming)
                    .count();
                let outgoing = plan.changes.values().map(Vec::len).sum::<usize>() - incoming;
                ui.strong(format!(
                    "{incoming} incoming rewrites · {outgoing} other rewrites · {} manual links · {} warnings · {} blockers",
                    plan.manual, plan.warnings.len(), plan.blocked.len() + self.drafts.len()
                ));
                for reason in plan.blocked.iter().chain(&self.drafts).chain(&plan.warnings) {
                    ui.colored_label(tokens().warning, reason);
                }
                for (path, changes) in &plan.changes {
                    if changes.is_empty() {
                        continue;
                    }
                    let Some(id) = app.g.path_id(path) else {
                        continue;
                    };
                    let info = &app.g.nodes[id].info;
                    ui.collapsing(format!("{path} · {}", changes.len()), |ui| {
                        let line_of = |change: &Rewrite| {
                            info.lines.partition_point(|&off| off <= change.span.start)
                        };
                        for group in changes.chunk_by(|a, b| line_of(a) == line_of(b)) {
                            let line = line_of(&group[0]);
                            let start = info.lines[line - 1];
                            let end = info.lines.get(line).copied().unwrap_or(info.source.len());
                            let mut next = info.source[start..end].to_owned();
                            for change in group.iter().rev() {
                                next.replace_range(
                                    change.span.start - start..change.span.end - start,
                                    &change.replacement,
                                );
                            }
                            ui.weak(format!("Line {line}"));
                            ui.monospace(format!("− {}", info.source[start..end].trim_end()));
                            ui.monospace(format!("+ {}", next.trim_end()));
                        }
                    });
                }
            });
        ready
    }
}

impl App {
    pub(super) fn rename_dialog(&mut self, ctx: &Context) {
        let Some(mut review) = self.rename.take() else {
            return;
        };
        let mut cancel = false;
        let mut apply = false;
        let modal = ui_modal(
            ctx,
            Id::new("rename-note"),
            "Rename / move note",
            600.,
            |ui| {
                let ready = review.show(ui, self);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    cancel = ui_button(ui, "Cancel", ButtonVariant::Ghost).clicked();
                    apply =
                        ui_button_enabled(ui, ready, "Apply rename / move", ButtonVariant::Primary)
                            .clicked();
                });
            },
        );
        if cancel || modal.should_close() {
            return;
        }
        if apply {
            if let Some(preview) = review.preview.take() {
                match self.commit_rename(ctx, preview) {
                    Ok(()) => return,
                    Err(errors) => review.errors = errors,
                }
            }
        }
        self.rename = Some(review);
    }

    fn commit_rename(&mut self, ctx: &Context, preview: Preview) -> Result<(), Vec<String>> {
        let plan = &preview.plan;
        let Some(m) = plan.movement.as_ref() else {
            return Err(vec!["No writable move is available.".into()]);
        };
        if !Arc::ptr_eq(&preview.graph, &self.g) || !plan.blocked.is_empty() {
            return Err(vec!["The preview changed. Review the move again.".into()]);
        }
        let drafts = plan.protected(&self.author, &self.g, &m.from, &m.to);
        if !drafts.is_empty() {
            return Err(drafts);
        }
        self.start_batch(
            ctx,
            "Moving note",
            move |store, progress| {
                let plan = &preview.plan;
                let outcome =
                    store.apply_batch(&plan.edits, plan.movement.as_ref(), |done, total, _| {
                        progress.set(done, total);
                    });
                (preview, outcome)
            },
            Self::complete_rename,
        )
        .map_err(|e| vec![e])
    }

    fn complete_rename(&mut self, ctx: &Context, (preview, outcome): (Preview, BatchOutcome)) {
        if let Err(errors) = self.finish_rename(ctx, &preview.plan, outcome) {
            if let Some(recovery) = &mut self.author.batch_recovery {
                recovery.details = errors;
            } else {
                let mut review = Review::new(&preview.plan.movement.expect("validated move").from);
                review.to = preview.to;
                review.errors = errors;
                self.rename = Some(review);
            }
        }
    }

    fn finish_rename(
        &mut self,
        ctx: &Context,
        plan: &Plan,
        result: BatchOutcome,
    ) -> Result<(), Vec<String>> {
        let m = plan.movement.as_ref().expect("validated move");
        self.feed = watch::start(self.root.clone(), ctx.clone());
        let (applied, warning) = match result {
            BatchOutcome::Committed { applied, warning } => (applied, warning),
            BatchOutcome::Aborted { conflicts } => {
                return Err(conflicts
                    .into_iter()
                    .map(|(path, e)| format!("{path} · {e}"))
                    .collect());
            }
            BatchOutcome::Failed {
                error: (path, e),
                restored,
                still_modified,
                warning,
            } => {
                let mut errors = vec![format!("{path} · {e}")];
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
                return Err(errors);
            }
        };
        self.capture();
        self.author.reload_batch(Some((&m.from, &m.to)), &applied);
        update_paths(&mut self.ws, &m.from, &m.to, &plan.changes);
        self.bind();
        if self.ws.current().page.path == m.to {
            // The previous graph cannot validate the new note's byte mark.
            // Keep it through capture until bind sees the refreshed graph.
            self.reader.mark = self.ws.current().page.mark;
        }
        self.mark_session_dirty();
        self.platform.rebuilding = true;
        self.platform.notify(
            &format!(
                "Moved {} → {} · {} links updated",
                m.from,
                m.to,
                plan.changes.values().map(Vec::len).sum::<usize>()
            ),
            false,
        );
        if let Some(warning) = warning {
            self.platform.warning(&warning);
        }
        Ok(())
    }
}

pub(super) fn restore_path(ws: &mut Workspace, from: &str, to: &str) {
    update_paths(ws, from, to, &BTreeMap::new());
}

fn update_paths(
    ws: &mut Workspace,
    from: &str,
    to: &str,
    changes: &BTreeMap<String, Vec<Rewrite>>,
) {
    let path = |name: &mut String| {
        if name == from {
            *name = to.into();
        }
    };
    let offset = |name: &str, old: usize| {
        let mut pos = old;
        if let Some(edits) = changes.get(name) {
            for edit in edits {
                if old >= edit.span.end {
                    pos = pos - edit.span.len() + edit.replacement.len();
                } else if old > edit.span.start {
                    return pos - (old - edit.span.start);
                }
            }
        }
        pos
    };
    let page = |p: &mut Place| {
        if matches!(p.view, View::Note | View::Graph) {
            p.mark = p.mark.map(|m| offset(&p.path, m));
            path(&mut p.path);
        }
    };
    for tab in ws.layout.tabs.iter_mut().chain(&mut ws.closed).chain(
        ws.layouts
            .values_mut()
            .chain(&mut ws.previous_session)
            .chain(&mut ws.previous_layout)
            .flat_map(|l| &mut l.tabs),
    ) {
        page(&mut tab.page);
        tab.back.iter_mut().chain(&mut tab.forward).for_each(page);
    }
    for bookmark in &mut ws.bookmarks {
        page(&mut bookmark.page);
    }
    ws.recent.iter_mut().for_each(path);
    ws.board.rename_path(from, to);
    ws.folded = std::mem::take(&mut ws.folded)
        .into_iter()
        .map(|(mut name, pos)| {
            let pos = offset(&name, pos);
            path(&mut name);
            (name, pos)
        })
        .collect();
    fn rekey<T>(map: &mut BTreeMap<String, T>, from: &str, to: &str) {
        if !map.contains_key(to) {
            if let Some(value) = map.remove(from) {
                map.insert(to.into(), value);
            }
        }
    }
    rekey(&mut ws.positions, from, to);
    rekey(&mut ws.annotations, from, to);
    rekey(&mut ws.presentation, from, to);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixture::Fixture, parse};
    use std::fs;

    fn space(ctx: &Context) -> (Fixture, App) {
        let f = Fixture::new();
        let root = f.0.join("space");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("archive")).unwrap();
        fs::write(
            root.join("docs/Old.md"),
            "[next](A%20B.md#h) ![pic](./pic.png) [[Old#here]]\n# End",
        )
        .unwrap();
        fs::write(root.join("docs/A B.md"), "").unwrap();
        fs::write(root.join("docs/pic.png"), "").unwrap();
        fs::write(
            root.join("Ref.md"),
            "[[Old|name]] ![[Old#^id]] [go](docs/Old.md#frag \"t\")\n`[[Old]]`",
        )
        .unwrap();
        fs::write(root.join("New.md"), "").unwrap();
        fs::write(root.join("archive/Peer.md"), "[[New]]").unwrap();
        let mut files = parse::Files::new();
        parse::refresh_index(&root, &mut files, &[], true).unwrap();
        let mut app = App::new(root.clone(), ctx);
        app.author.reopen_from(Store::at(&root, &f.0));
        app.g = Arc::new(Graph::build(&files));
        (f, app)
    }

    const FROM: &str = "docs/Old.md";
    const TO: &str = "archive/New.md";

    fn preview(app: &App) -> Preview {
        Preview {
            graph: app.g.clone(),
            to: TO.into(),
            plan: Plan::build(&app.g, FROM, TO, app.author.batch_store().map(Arc::as_ref)),
        }
    }

    #[test]
    fn plan_rebases_notes_and_media_preserves_syntax_and_warns_about_shadowing() {
        let (_f, app) = space(&Context::default());
        let plan = preview(&app).plan;
        assert!(plan.blocked.is_empty(), "{:?}", plan.blocked);
        assert!(plan
            .warnings
            .iter()
            .any(|s| s.contains("archive/Peer.md") && s.contains("New.md → archive/New.md")));
        let movement = plan.movement.unwrap();
        assert_eq!(
            movement.expected_base.splice(&movement.edits).unwrap().text,
            "[next](../docs/A%20B.md#h) ![pic](../docs/pic.png) [[archive/New#here]]\n# End"
        );
        assert_eq!(plan.edits.len(), 2);
        let rewritten = |name: &str| {
            let edit = plan.edits.iter().find(|e| e.path == name).unwrap();
            edit.expected_base
                .as_ref()
                .unwrap()
                .splice(&edit.edits)
                .unwrap()
                .text
        };
        assert_eq!(rewritten("archive/Peer.md"), "[[../New]]");
        assert_eq!(
            rewritten("Ref.md"),
            "[[archive/New|name]] ![[archive/New#^id]] [go](archive/New.md#frag \"t\")\n`[[Old]]`"
        );
        assert!(app.root.join(FROM).is_file());
        assert!(!app.root.join(TO).exists());
        for invalid in [
            "",
            "NUL.md",
            "new.md",
            "../escape.md",
            "missing/new.md",
            "archive/A#B.md",
            "docs/old.md",
        ] {
            let plan = Plan::build(
                &app.g,
                FROM,
                invalid,
                app.author.batch_store().map(Arc::as_ref),
            );
            assert!(!plan.blocked.is_empty(), "{invalid}");
        }
        assert!(!Plan::build(&app.g, FROM, TO, None).blocked.is_empty());
    }

    #[test]
    fn moves_rebase_relative_links_and_rewrite_definitions_and_html() {
        let ctx = Context::default();
        let (_f, mut app) = space(&ctx);
        fs::create_dir(app.root.join("archive/deep")).unwrap();
        fs::create_dir(app.root.join("zz")).unwrap();
        fs::write(app.root.join("zz/Other.md"), "").unwrap();
        fs::write(app.root.join("Sibling.md"), "[[New]]").unwrap();
        fs::write(app.root.join(FROM),
            "[[../Ref#H|ref]] [[./A B]] [pdf](../outside/no%20file.pdf#p) ![image](.hid/a.png) [[./missing]] [other](Other.md)").unwrap();
        let to = "archive/deep/New.md";
        fs::write(
            app.root.join("Mixed.md"),
            "\u{feff}[[Old]]\r\n[[archive/deep/New]]\n",
        )
        .unwrap();
        fs::write(
            app.root.join("Manual.md"),
            concat!(
                "Use the <code> element.\n\nUse the `<title>` element.\n\n~~~html\n<script>\n~~~\n\n",
                "See [x](docs/Old.md) and [[Old]].\n\n",
                "[label][r]\n\n[r]: <docs/Old.md#header> \"title\"\n\n",
                "<a href=\"docs/Old.md\">label</a>\n<img SRC='docs/Old.md'>\n",
                "<!-- <a href=\"docs/Old.md\"> -->\n"
            ),
        )
        .unwrap();
        let mut files = parse::Files::new();
        parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
        app.g = Arc::new(Graph::build(&files));
        let entered = if cfg!(windows) {
            "Archive/DEEP/New.md"
        } else {
            to
        };
        let plan = Plan::build(
            &app.g,
            FROM,
            entered,
            app.author.batch_store().map(Arc::as_ref),
        );
        assert!(plan.blocked.is_empty(), "{:?}", plan.blocked);
        assert_eq!(plan.movement.as_ref().unwrap().to, to);
        assert_eq!(plan.manual, 0);
        assert_eq!(plan.changes["Manual.md"].len(), 5);
        app.commit_rename(
            &ctx,
            Preview {
                graph: app.g.clone(),
                to: entered.into(),
                plan,
            },
        )
        .unwrap();
        app.finish_batch(&ctx);
        assert_eq!(
            fs::read_to_string(app.root.join("Manual.md")).unwrap(),
            concat!(
                "Use the <code> element.\n\nUse the `<title>` element.\n\n~~~html\n<script>\n~~~\n\n",
                "See [x](archive/deep/New.md) and [[archive/deep/New]].\n\n",
                "[label][r]\n\n[r]: <archive/deep/New.md#header> \"title\"\n\n",
                "<a href=\"archive/deep/New.md\">label</a>\n<img SRC='archive/deep/New.md'>\n",
                "<!-- <a href=\"docs/Old.md\"> -->\n"
            )
        );
        assert_eq!(
            fs::read_to_string(app.root.join("Sibling.md")).unwrap(),
            "[[./New]]"
        );
        assert_eq!(fs::read_to_string(app.root.join(to)).unwrap(),
            "[[../../Ref#H|ref]] [[../../docs/A B]] [pdf](../../outside/no%20file.pdf#p) ![image](../../docs/.hid/a.png) [[../../docs/missing]] [other](Other.md)");
        assert_eq!(
            fs::read_to_string(app.root.join("Mixed.md")).unwrap(),
            "\u{feff}[[archive/deep/New]]\r\n[[archive/deep/New]]\n"
        );
    }

    #[test]
    fn comments_do_not_block_moves_but_unspliceable_incoming_definitions_do() {
        let (_f, mut app) = space(&Context::default());
        fs::write(
            app.root.join(FROM),
            concat!(
                "<!--\n<img src='../../outside.md'>\n-->\n\n",
                "~~~\n[a]: ../../outside.md\n~~~\n"
            ),
        )
        .unwrap();
        let mut files = parse::Files::new();
        parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
        app.g = Arc::new(Graph::build(&files));
        assert!(preview(&app).plan.blocked.is_empty());

        fs::write(app.root.join("Incoming.md"), "[a]: docs/Old&#46;md\n").unwrap();
        parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
        app.g = Arc::new(Graph::build(&files));
        let plan = preview(&app).plan;
        assert_eq!(plan.blocked.len(), 1);
        assert!(
            plan.blocked[0].contains("Incoming.md") && plan.blocked[0].contains("manual review")
        );
    }

    #[test]
    fn ambiguous_html_blocks_apply_and_stray_prose_preserves_incoming_rewrites() {
        let ctx = Context::default();
        let (_f, mut app) = space(&ctx);
        let mut files = parse::Files::new();
        for html in [
            "<a href='docs/Old&#46;md'>link</a>",
            "<div>\n<img src='docs/Old.md'\n</div>",
            "<script>\nconst a = 1;\n\n[[Old]]",
            "<svg><use xlink:href='docs/Old.md'/></svg>",
            "<img srcset='other.png 1x, docs/Old.md 2x'>",
            "<video poster='docs/Old.md'></video>",
            "<object data='docs/Old.md'></object>",
            "<input formaction='docs/Old.md'>",
        ] {
            fs::write(app.root.join("Incoming.md"), format!(
                "if a <b then <a href=\"docs/Old.md\">see</a>\n\nliteral <!-- here <img src='docs/Old.md'>\n\n{html}"
            )).unwrap();
            parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
            app.g = Arc::new(Graph::build(&files));
            let p = preview(&app);
            assert_eq!(p.plan.changes["Incoming.md"].len(), 2);
            assert!(p
                .plan
                .blocked
                .iter()
                .any(|s| s.contains("Incoming.md") && s.contains("manual review")));
            assert!(app.commit_rename(&ctx, p).is_err());
            assert!(app.root.join(FROM).exists());
        }
    }

    #[test]
    fn unrelated_html_ambiguity_warns_but_possible_move_targets_block() {
        let ctx = Context::default();
        let (_f, mut app) = space(&ctx);
        let mut files = parse::Files::new();
        for (html, block) in [
            ("<div>\nSet href= on the anchor\n</div>", false),
            ("<div>\nSet href= here & there\n</div>", false),
            ("<div>\na.src = b\n</div>", false),
            ("<img srcset='unrelated.png 1x'>", false),
            ("<img srcset='docs/%4Fld.md 1x'>", true),
            ("<object data='docs/&#79;ld.md'>", true),
            ("<object data='docs/O\tld.md'>", true),
            ("<object data='archive/NEW.md'>", true),
            ("<script>\n\n[[Old]]", true),
            ("<!-- unclosed\n\n[[Old]]", true),
        ] {
            fs::write(app.root.join("Incoming.md"), html).unwrap();
            parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
            app.g = Arc::new(Graph::build(&files));
            let p = preview(&app);
            assert_eq!(!p.plan.blocked.is_empty(), block, "{html}");
            let messages = if block {
                &p.plan.blocked
            } else {
                &p.plan.warnings
            };
            assert!(
                messages
                    .iter()
                    .any(|m| m.contains("Incoming.md") && m.contains("manual review")),
                "{html}"
            );
            if block {
                assert!(app.commit_rename(&ctx, p).is_err());
            }
        }
    }

    #[test]
    fn unsafe_unindexed_paths_block_apply_and_stale_graph_is_rejected() {
        let ctx = Context::default();
        let (_f, mut app) = space(&ctx);
        let stale = preview(&app);
        fs::write(
            app.root.join(FROM),
            "[a](../../outside.pdf) [[../../escape]]\n\n[r]: ../../relative.md\n",
        )
        .unwrap();
        let mut files = parse::Files::new();
        parse::refresh_index(&app.root, &mut files, &[], true).unwrap();
        app.g = Arc::new(Graph::build(&files));
        assert!(app.commit_rename(&ctx, stale).is_err());
        let p = preview(&app);
        assert_eq!(p.plan.blocked.len(), 3, "{:?}", p.plan.blocked);
        assert!(app.commit_rename(&ctx, p).is_err());
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());
    }

    #[test]
    fn stale_preview_and_recovered_drafts_cannot_be_applied() {
        let (f, mut app) = space(&Context::default());
        let p = preview(&app);
        let ctx = Context::default();
        let store = app.author.batch_store().unwrap();
        for name in [FROM, "Ref.md", "archive/Peer.md"] {
            store
                .checkpoint(name, &store.load(name).unwrap(), "draft [[Old]]")
                .unwrap();
        }
        app.author.release();
        app.author.reopen_from(Store::at(&app.root, &f.0));
        let errors = app.commit_rename(&ctx, p).err().unwrap();
        assert_eq!(errors.len(), 3);
        assert!(app.author.dirty("Ref.md"));
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());

        let (_f2, mut app) = space(&ctx);
        let p = preview(&app);
        fs::write(app.root.join("Ref.md"), "external").unwrap();
        app.rename = Some(Review::new(FROM));
        app.commit_rename(&ctx, p).unwrap();
        app.finish_batch(&ctx);
        assert!(!app.rename.as_ref().unwrap().errors.is_empty());
        assert_eq!(
            fs::read_to_string(app.root.join("Ref.md")).unwrap(),
            "external"
        );
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());
    }

    #[test]
    fn retained_rename_failure_renders_file_errors_and_backup_locations_in_recovery() {
        let ctx = Context::default();
        let (_f, mut app) = space(&ctx);
        let p = preview(&app);
        let root = app.root.clone();
        app.start_batch(
            &ctx,
            "Moving note",
            move |store, _| {
                let mut outcome =
                    store.apply_batch(&p.plan.edits, p.plan.movement.as_ref(), |_, _, path| {
                        if path == TO {
                            fs::write(root.join(TO), "occupied").unwrap();
                            fs::write(root.join("Ref.md"), "external").unwrap();
                        }
                    });
                let BatchOutcome::Failed { still_modified, .. } = &mut outcome else {
                    panic!("expected late collision")
                };
                assert_eq!(still_modified[0].0, "Ref.md");
                // Model ReplaceFileW's displaced concurrent version diagnostic.
                still_modified[0].1 = "Disk version preserved at Ref.bak".into();
                (p, outcome)
            },
            App::complete_rename,
        )
        .unwrap();
        app.finish_batch(&ctx);
        assert!(app.rename.is_none());
        assert!(app.author.batch_store().unwrap().check_intent().is_err());
        let mut render = || {
            ctx.run(RawInput::default(), |ctx| {
                let _scope = app.apply_appearance(ctx);
                app.batch_dialog(ctx);
            })
        };
        render();
        render();
        let output = render();
        for label in [
            "Batch recovery",
            "Rollback failed · Ref.md",
            "Ref.bak",
            "Roll back",
        ] {
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(label))),
                "{label}"
            );
        }
    }

    #[test]
    fn rendered_review_waits_for_explicit_click_and_rebinds_workspace() {
        let ctx = Context::default();
        let (_f, mut app) = space(&ctx);
        let id = app.g.path_id(FROM).unwrap();
        let mark = app.g.nodes[id].info.source.find("# End");
        app.open_note(id, mark, 0);
        app.edit_current(true);
        let page = app.ws.current().page.clone();
        app.ws.bookmarks.push(Bookmark {
            page,
            ..Default::default()
        });
        app.ws.annotations.insert(FROM.into(), "keep".into());
        let mut review = Review::new(FROM);
        review.to = TO.into();
        review.preview = Some(preview(&app));
        app.rename = Some(review);
        let frame = |app: &mut App, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 640.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _scope = app.apply_appearance(ctx);
                    if !app.batch_frame(ctx) {
                        app.batch_dialog(ctx);
                    }
                },
            )
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        frame(
            &mut app,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.rename.is_none());
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());
        let mut review = Review::new(FROM);
        review.to = TO.into();
        review.preview = Some(preview(&app));
        app.rename = Some(review);
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        let out = frame(&mut app, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Apply rename / move" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap();
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());
        for pressed in [true, false] {
            frame(
                &mut app,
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
        assert!(app.batch.is_some());
        let start = Instant::now();
        while app.batch.is_some() {
            assert!(start.elapsed() < Duration::from_secs(10));
            frame(
                &mut app,
                vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            std::thread::yield_now();
        }
        assert!(app.rename.is_none());
        assert!(!app.root.join(FROM).exists());
        let saved = fs::read_to_string(app.root.join(TO)).unwrap();
        assert_eq!(app.ws.current().page.path, TO);
        assert_eq!(app.ws.bookmarks[0].page.path, TO);
        assert_eq!(app.ws.annotations[TO], "keep");
        assert_eq!(app.ws.recent[0], TO);
        assert_eq!(app.reader.mark, saved.find("# End"));
        assert!(app.platform.rebuilding);
    }
}
