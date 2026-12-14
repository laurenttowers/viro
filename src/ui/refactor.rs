//! Rename review uses the same all-file inventory and resolver as the graph.
//! Byte spans refer to immutable LF-normalized note bodies until publication.
use super::*;
use crate::parse::{editable_links, Index, LinkSpan};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::mpsc,
    time::{Duration, Instant},
};
use storage::{BatchEdit, BatchMove, Store};

struct Rewrite {
    span: Range<usize>,
    replacement: String,
    incoming: bool,
}

#[derive(Default)]
struct Plan {
    changes: BTreeMap<String, Vec<Rewrite>>,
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

const MARKDOWN: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'%')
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
) -> Option<String> {
    let r = &link.reference;
    let original = r.target.replace('\\', "/");
    let mut path = if original.starts_with('/') {
        format!("/{target}")
    } else if r.wiki && !original.starts_with("./") && !original.starts_with("../") {
        target.to_owned()
    } else {
        let rel = relative(source, target);
        if original.starts_with("./") && !rel.starts_with("../") {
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
    if !resolves(&path) {
        path = format!("./{}", relative(source, target));
    }
    if without_md(&original) == original && resolves(without_md(&path)) {
        path.truncate(without_md(&path).len());
    }
    if !resolves(&path) {
        return None;
    }
    if r.wiki {
        if path.trim() != path || path.contains(['[', ']', '#', '^', '`']) {
            return None;
        }
        Some(path)
    } else {
        Some(utf8_percent_encode(&path, MARKDOWN).to_string())
    }
}

fn stem_count(paths: &[String], stem: &str) -> usize {
    paths
        .iter()
        .filter(|path| without_md(path.rsplit('/').next().unwrap_or(path)).to_lowercase() == stem)
        .count()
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
        if let Some(store) = store {
            if let Err(e) = store.check_destination(to) {
                plan.blocked.push(e.to_string());
                return plan;
            }
        }
        let before = Index::new(&graph.files);
        let mut files = graph.files.to_vec();
        files[id] = to.into();
        files[..graph.notes].sort_unstable();
        let after = Index::new(&files);
        let stem = |path: &str| without_md(path.rsplit('/').next().unwrap_or(path)).to_lowercase();
        let old_stem = stem(from);
        let new_stem = stem(to);
        let old_ambiguous = stem_count(&graph.files, &old_stem) > 1;
        let new_ambiguous = stem_count(&files, &new_stem) > 1;
        for (i, node) in graph.nodes[..graph.notes].iter().enumerate() {
            let src = if i == id { to } else { &node.path };
            let moved_folder = i == id && folder(from) != folder(to);
            let mut rewrites = Vec::new();
            for link in editable_links(&node.info.source) {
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
                let outgoing = moved_folder && !r.wiki && !r.target.starts_with(['/', '\\']);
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
                let Some(target) = expected else { continue };
                if !incoming && !outgoing {
                    continue;
                }
                if incoming && r.wiki && !ambiguous && actual == Some(target) {
                    continue;
                }
                let Some(new) = replacement(&after, &files, src, target, &link) else {
                    plan.blocked.push(format!(
                        "{} · line {line} · Cannot safely express a link to {target}.",
                        node.path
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
                            let mut text = base.text.clone();
                            for change in rewrites.iter().rev() {
                                text.replace_range(change.span.clone(), &change.replacement);
                            }
                            if i == id {
                                plan.movement = Some(BatchMove {
                                    from: from.into(),
                                    to: to.into(),
                                    expected_base: base,
                                    new_text: (!rewrites.is_empty()).then_some(text),
                                });
                            } else {
                                plan.edits.push(BatchEdit {
                                    path: node.path.clone(),
                                    expected_base: base,
                                    new_text: text,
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
        author
            .protected_copies()
            .filter(|(path, text)| {
                self.changes
                    .keys()
                    .any(|p| p.to_lowercase() == path.to_lowercase())
                    || path.to_lowercase() == to.to_lowercase()
                    || editable_links(text).iter().any(|link| {
                        index
                            .get_or_insert_with(|| Index::new(&graph.files))
                            .resolve_from(path, link.reference.wiki, &link.reference.target)
                            .is_some_and(|id| graph.files[id] == from)
                    })
            })
            .map(|(path, _)| {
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
            errors: Vec::new(),
        }
    }

    fn refresh(&mut self, ctx: &Context, app: &App) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(preview) => self.preview = Some(preview),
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
                let drafts = plan.protected(&app.author, &app.g, &self.from, &self.to);
                ready = app.author.is_open()
                    && plan.movement.is_some()
                    && drafts.is_empty()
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
                    "{incoming} incoming rewrites · {outgoing} outgoing updates · {} warnings",
                    plan.warnings.len()
                ));
                for reason in plan.blocked.iter().chain(&drafts).chain(&plan.warnings) {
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
            if let Some(preview) = &review.preview {
                match self.commit_rename(ctx, preview) {
                    Ok(()) => return,
                    Err(errors) => review.errors = errors,
                }
            }
        }
        self.rename = Some(review);
    }

    fn commit_rename(&mut self, ctx: &Context, preview: &Preview) -> Result<(), Vec<String>> {
        let plan = &preview.plan;
        let (Some(store), Some(m)) = (self.author.batch_store(), plan.movement.as_ref()) else {
            return Err(vec!["No writable move is available.".into()]);
        };
        if !Arc::ptr_eq(&preview.graph, &self.g) || !plan.blocked.is_empty() {
            return Err(vec!["The preview changed. Review the move again.".into()]);
        }
        let drafts = plan.protected(&self.author, &self.g, &m.from, &m.to);
        if !drafts.is_empty() {
            return Err(drafts);
        }
        let result = store.apply_batch(&plan.edits, Some(m));
        if !result.failed.is_empty() || !result.skipped.is_empty() {
            let mut errors: Vec<_> = result
                .skipped
                .into_iter()
                .chain(result.failed)
                .map(|(path, error)| format!("{path} · {error}"))
                .collect();
            if result.rolled_back {
                errors.push("Earlier writes were restored.".into());
            }
            errors.extend(
                result
                    .rollback_errors
                    .into_iter()
                    .map(|e| format!("Rollback failed · {e}")),
            );
            self.platform
                .notify("Move failed. Review the file errors.", true);
            self.feed = watch::start(self.root.clone(), ctx.clone());
            return Err(errors);
        }
        self.capture();
        self.author.batch_committed(&m.from, &m.to, &result.applied);
        update_paths(&mut self.ws, &m.from, &m.to, &plan.changes);
        self.bind();
        if self.ws.current().page.path == m.to {
            // The previous graph cannot validate the new note's byte mark.
            // Keep it through capture until bind sees the refreshed graph.
            self.reader.mark = self.ws.current().page.mark;
        }
        self.platform.rebuilding = true;
        self.feed = watch::start(self.root.clone(), ctx.clone());
        self.platform.notify(
            &format!(
                "Moved {} → {} · {} links updated",
                m.from,
                m.to,
                plan.changes.values().map(Vec::len).sum::<usize>()
            ),
            false,
        );
        Ok(())
    }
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
        assert_eq!(
            plan.movement.unwrap().new_text.unwrap(),
            "[next](../docs/A%20B.md#h) ![pic](../docs/pic.png) [[archive/New#here]]\n# End"
        );
        assert_eq!(plan.edits.len(), 1);
        assert_eq!(
            plan.edits[0].new_text,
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
        let errors = app.commit_rename(&ctx, &p).unwrap_err();
        assert_eq!(errors.len(), 3);
        assert!(app.author.dirty("Ref.md"));
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());

        let (_f2, mut app) = space(&ctx);
        let p = preview(&app);
        fs::write(app.root.join("Ref.md"), "external").unwrap();
        assert!(app.commit_rename(&ctx, &p).is_err());
        assert_eq!(
            fs::read_to_string(app.root.join("Ref.md")).unwrap(),
            "external"
        );
        assert!(app.root.join(FROM).exists() && !app.root.join(TO).exists());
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
                    app.rename_dialog(ctx)
                },
            )
        };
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
