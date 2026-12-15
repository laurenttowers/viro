//! Live documents stay outside the immutable reader cache and graph.
use super::*;
use std::{
    collections::HashMap,
    sync::{mpsc, Weak},
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq)]
pub(in crate::ui) enum PreviewAction {
    Open(usize, Option<usize>, u8),
    Toggle(usize),
    JumpSource { revision: u64, offset: usize },
}

pub(super) struct Draft {
    pub info: crate::parse::Info,
    pub refs: HashMap<usize, Option<usize>>,
}

// All open drafts share one lazy index. Never build it while holding the
// egui context lock, and never retain the graph after a workspace switch.
#[derive(Clone)]
struct SharedIndex {
    graph: Weak<Graph>,
    index: Arc<std::sync::OnceLock<Resolvers>>,
}
impl SharedIndex {
    fn get(ctx: &Context, graph: &Weak<Graph>) -> Arc<std::sync::OnceLock<Resolvers>> {
        ctx.data_mut(|data| {
            let key = Id::new("viro-preview-index");
            if let Some(cache) = data.get_temp::<Self>(key) {
                if cache.graph.ptr_eq(graph) {
                    return cache.index;
                }
            }
            let cache = Self {
                graph: graph.clone(),
                index: Default::default(),
            };
            let index = cache.index.clone();
            data.insert_temp(key, cache);
            index
        })
    }
}

struct Resolvers {
    files: Index,
    nodes: Arc<Index>,
}

impl Resolvers {
    fn new(g: &Arc<Graph>) -> Self {
        Self {
            files: Index::new(&g.files),
            nodes: Documents::new(g).index,
        }
    }
    fn parse(&self, g: &Graph, id: usize, raw: String) -> Document {
        // Scan the same references as Graph::build, including its exclusions for
        // code, comments and non-local destinations. Offsets are LF byte offsets.
        let (info, refs) = crate::parse::scan(&raw);
        let draft = Draft {
            info,
            refs: refs
                .into_iter()
                .map(|r| (r.offset, self.files.resolve(id, r.wiki, &r.target)))
                .collect(),
        };
        let len = raw.len();
        Document::parse_range(
            id,
            raw,
            g,
            &self.nodes,
            0..len,
            &mut EmbedState::default(),
            Some(&draft),
        )
    }
}

#[derive(Clone)]
struct Version {
    graph: Weak<Graph>,
    id: usize,
    revision: u64,
    palette: Tokens,
}
impl Version {
    fn same_page(&self, other: &Self) -> bool {
        self.id == other.id && self.graph.ptr_eq(&other.graph) && self.palette == other.palette
    }
    fn matches(&self, other: &Self) -> bool {
        self.same_page(other) && self.revision == other.revision
    }
}

type Parsed = Arc<Document>;

#[derive(Default)]
pub(in crate::ui) struct Preview {
    layout: render::LayoutCache,
    active: Option<(Version, mpsc::Receiver<Option<Parsed>>)>,
    shown: Option<(Version, Arc<Document>)>,
    failed: Option<Version>,
    last_start: Option<Instant>,
    pub(in crate::ui) follow_source: bool,
    pending_jump: Option<(u64, usize)>,
    last_caret: Option<(u64, usize)>,
    last_paragraph: Option<usize>,
}

impl Document {
    fn passage(&self, offset: usize) -> Option<(usize, usize)> {
        if !self.raw.is_char_boundary(offset) {
            return None;
        }
        // A list item's Markdown range can cover its children. Prefer the
        // latest block start, including when the caret is at EOF or in a gap.
        let end = self
            .paragraphs
            .partition_point(|p| p.source_start().is_some_and(|start| start <= offset));
        let index = end.saturating_sub(1);
        let p = self.paragraphs.get(index)?;
        let start = p.source_start()?;
        let mark = if p.anchor(&self.raw, offset).is_some() {
            offset
        } else {
            start
        };
        Some((index, mark))
    }
}

impl Preview {
    pub(in crate::ui) fn show_passage(&mut self, revision: u64, offset: usize) {
        self.pending_jump = Some((revision, offset));
    }

    pub(in crate::ui) fn leave_split(&mut self) {
        self.pending_jump = None;
        self.last_caret = None;
        self.last_paragraph = None;
    }

    fn passage_mark(&mut self, revision: u64, editor: &editor::Editor) -> Option<usize> {
        let (version, doc) = self.shown.as_ref()?;
        if version.revision != revision {
            return None;
        }
        let requested = self.pending_jump.take().filter(|&(rev, _)| rev == revision);
        let caret = (revision, editor.caret_index());
        if !self.follow_source {
            self.last_caret = None;
            self.last_paragraph = None;
        } else if self.last_caret != Some(caret) {
            // Edits above the caret can shift byte offsets, or even change the
            // paragraph under a stationary caret. Refresh the baseline either way.
            let moved = self
                .last_caret
                .replace(caret)
                .is_some_and(|(_, old)| old != caret.1);
            if let Some((index, mark)) = doc.passage(editor.caret_byte(&doc.raw)) {
                let previous = self.last_paragraph.replace(index);
                if requested.is_none() && moved && previous.is_some_and(|old| old != index) {
                    return Some(mark);
                }
            } else {
                self.last_paragraph = None;
            }
        }
        requested.and_then(|(_, offset)| doc.passage(offset).map(|(_, mark)| mark))
    }

    fn receive(&mut self, current: &Version) {
        let Some((version, rx)) = &self.active else {
            return;
        };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(Some(doc)) => {
                if version.matches(current) {
                    self.shown = Some((version.clone(), doc));
                }
            }
            _ => self.failed = Some(version.clone()),
        }
        self.active = None;
    }

    fn request(&mut self, ctx: &Context, g: &Arc<Graph>, version: Version, text: &str) {
        // Coalesce on the UI side. Only one source copy can be in flight, and
        // typing continuously still produces fresh frames.
        if self.active.is_some() {
            return;
        }
        if let Some(last) = self.last_start {
            if let Some(wait) = Duration::from_millis(45).checked_sub(last.elapsed()) {
                ctx.request_repaint_after(wait);
                return;
            }
        }
        self.last_start = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        let g = g.clone();
        let cache = SharedIndex::get(ctx, &version.graph);
        let raw = text.to_owned();
        let repaint = ctx.clone();
        let id = version.id;
        let palette = version.palette;
        self.active = Some((version, rx));
        rayon::spawn(move || {
            let result = std::panic::catch_unwind(|| {
                let _scope = theme::scope(palette);
                let resolvers = cache.get_or_init(|| Resolvers::new(&g));
                Arc::new(resolvers.parse(&g, id, raw))
            })
            .ok();
            let _ = tx.send(result);
            repaint.request_repaint();
        });
    }

    pub(in crate::ui) fn show(
        &mut self,
        ui: &mut Ui,
        app: &App,
        id: usize,
        revision: u64,
        text: &str,
        source: Option<&editor::Editor>,
    ) -> Option<PreviewAction> {
        let source = source.filter(|_| !app.drawing_other);
        if source.is_none() {
            self.leave_split();
        }
        if id >= app.g.notes {
            return None;
        }
        let version = Version {
            graph: Arc::downgrade(&app.g),
            id,
            revision,
            palette: tokens(),
        };
        self.receive(&version);
        if self.failed.as_ref().is_some_and(|v| v.matches(&version)) {
            ui.weak("Preview unavailable. You can still edit and save the Markdown.");
            if ui_icon_text_button(ui, Icon::Refresh, "Retry preview", ButtonVariant::Secondary)
                .clicked()
            {
                self.failed = None;
                ui.ctx().request_repaint();
            }
            return None;
        }
        self.failed = None;
        if self
            .shown
            .as_ref()
            .is_some_and(|(v, _)| !v.same_page(&version))
        {
            self.shown = None;
        }
        let current = self
            .shown
            .as_ref()
            .is_some_and(|(v, _)| v.matches(&version));
        if !current {
            self.request(ui.ctx(), &app.g, version, text);
        }
        let mark = source
            .filter(|_| current)
            .and_then(|editor| self.passage_mark(revision, editor));
        let (_, doc) = self.shown.as_ref()?;
        let prefs = app.note_prefs(&app.g.nodes[id].path);
        let mut page = render::Page {
            layout: &mut self.layout,
            app,
            prefs,
            mark,
            scroll: mark.is_some(),
            pattern: None,
            visible: None,
            next: None,
            toggle: None,
            edit_revision: (current && !app.drawing_other).then_some(revision),
        };
        let mut jump = None;
        ScrollArea::vertical()
            .id_salt(("live", &app.g.nodes[id].path))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let available = ui.available_width();
                let width = prefs.manuscript_width(available);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    ui.add_space(((available - width) * 0.5).max(0.));
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.set_max_width(width);
                        ui.spacing_mut().item_spacing.y = prefs.gap;
                        ui.add_space(10.);
                        page.layout.prepare(ui, prefs, doc, false);
                        jump = page.document_with_source(ui, doc, source.is_some());
                        ui.add_space(60.);
                    });
                });
            });
        if !current {
            return None;
        }
        if let Some(offset) = jump {
            return Some(PreviewAction::JumpSource { revision, offset });
        }
        if let Some(offset) = page.toggle {
            return Some(PreviewAction::Toggle(offset));
        }
        page.next
            .map(|(id, pos, mode)| PreviewAction::Open(id, pos, mode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Arc<Graph> {
        let files = [
            ("A.md", Some("Saved version")),
            ("B.md", Some("# Section\n\n- [ ] Nested")),
            ("assets/first ray.png", None),
        ]
        .into_iter()
        .map(|(name, raw)| {
            (
                name.to_owned(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: raw.map(crate::parse::scan),
                },
            )
        })
        .collect();
        Arc::new(Graph::build(&files))
    }

    #[test]
    fn draft_links_images_tasks_and_heading_use_unsaved_source() {
        let g = graph();
        let text="---\ntags: [research]\n---\n# A\n\né [[B#Section|Jump]] [outside](https://example.org) [[Missing]]\n\n- [x] Trace **this**\n  - [ ] Bounce\n\n![[assets/first ray.png]]\n\n![new](assets/first%20ray.png)\n\n![[B]]";
        let doc = Resolvers::new(&g).parse(&g, 0, text.into());
        assert_eq!(doc.raw, text);
        assert_eq!(doc.paragraphs[0].job.text, "A");
        let links = &doc.paragraphs[1];
        assert_eq!(links.links, vec![(2..6, 1)]);
        assert_eq!(links.fragments, vec![Some(0)]);
        assert!(links
            .job
            .sections
            .iter()
            .any(|s| s.format.color == tokens().error));
        assert!(links
            .job
            .sections
            .iter()
            .any(|s| s.format.color == tokens().lavender && s.format.underline.width > 0.));
        let tasks: Vec<_> = doc.paragraphs.iter().filter(|p| p.task.is_some()).collect();
        assert_eq!(tasks.len(), 2);
        assert_eq!(
            tasks[0].task.as_ref().unwrap().offset,
            text.find("[x]").unwrap()
        );
        assert!(
            tasks[0]
                .job
                .sections
                .last()
                .unwrap()
                .format
                .strikethrough
                .width
                > 0.
        );
        assert_eq!(
            tasks[1].task.as_ref().unwrap().offset,
            text.find("[ ]").unwrap()
        );
        assert!(tasks[1].task.as_ref().unwrap().character > 0);
        assert_eq!(doc.paragraphs.iter().filter(|p|matches!(&p.kind,Block::Embed {attachment:Some(path),..} if path=="assets/first ray.png")).count(),2);
        let Block::Embed {
            content: Some(child),
            ..
        } = &doc.paragraphs.last().unwrap().kind
        else {
            panic!("expected embedded note")
        };
        assert!(
            !child
                .paragraphs
                .iter()
                .find_map(|p| p.task.as_ref())
                .unwrap()
                .editable
        );
        assert!(g.occurrences.is_empty());
        assert_eq!(g.nodes[0].info.source.as_ref(), "Saved version");
    }

    #[test]
    fn obsolete_completions_cannot_replace_current_preview() {
        let g = graph();
        let current = Version {
            graph: Arc::downgrade(&g),
            id: 0,
            revision: 2,
            palette: tokens(),
        };
        let other = graph();
        for obsolete in [
            Version {
                revision: 1,
                ..current.clone()
            },
            Version {
                id: 1,
                ..current.clone()
            },
            Version {
                graph: Arc::downgrade(&other),
                ..current.clone()
            },
        ] {
            let (tx, rx) = mpsc::channel();
            let mut preview = Preview {
                active: Some((obsolete, rx)),
                ..Default::default()
            };
            let resolvers = Resolvers::new(&g);
            let doc = resolvers.parse(&g, 0, "old".into());
            tx.send(Some(Arc::new(doc))).unwrap();
            preview.receive(&current);
            assert!(preview.shown.is_none());
            assert!(preview.active.is_none());
        }
    }

    #[test]
    fn asynchronous_preview_settles_on_latest_source_after_fast_switch() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/preview-switch"), &ctx);
        app.g = graph();
        let mut preview = Preview::default();
        let mut draw = |id, revision, text: &str| {
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    preview.show(ui, &app, id, revision, text, None);
                });
            });
            preview.shown.as_ref().map(|(_, doc)| doc.clone())
        };
        draw(0, 1, "# First");
        draw(0, 2, "# Second");
        draw(1, 1, "# Other");
        let start = Instant::now();
        loop {
            if let Some(doc) = draw(1, 2, "# Latest") {
                assert_eq!(doc.id, 1);
                if doc.raw == "# Latest" {
                    break;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "preview did not settle"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ready_preview(g: &Arc<Graph>, text: &str) -> Preview {
        let version = Version {
            graph: Arc::downgrade(g),
            id: 0,
            revision: 4,
            palette: tokens(),
        };
        let doc = Resolvers::new(g).parse(g, 0, text.into());
        Preview {
            shown: Some((version, Arc::new(doc))),
            ..Default::default()
        }
    }

    #[test]
    fn passage_waits_for_matching_preview_then_scrolls_once() {
        let g = graph();
        let text = "Énergie\n\nA 🦀 swims";
        let mut preview = ready_preview(&g, text);
        let editor = editor::Editor::default();
        let offset = text.find("swims").unwrap();
        preview.show_passage(5, offset);
        assert_eq!(preview.passage_mark(5, &editor), None);
        preview.shown.as_mut().unwrap().0.revision = 5;
        assert_eq!(preview.passage_mark(5, &editor), Some(offset));
        assert_eq!(preview.passage_mark(5, &editor), None);
        for (rev, invalid) in [(4, offset), (5, 1), (5, text.len() + 1)] {
            preview.show_passage(rev, invalid);
            assert_eq!(preview.passage_mark(5, &editor), None);
            assert!(preview.pending_jump.is_none());
        }
        preview.show_passage(5, text.len());
        assert_eq!(preview.passage_mark(5, &editor), text.find("A 🦀"));
    }

    #[test]
    fn follow_source_only_scrolls_on_a_new_block() {
        let g = graph();
        let text = "# Title\n\nÉnergie **now**\n\nPart two";
        let mut preview = ready_preview(&g, text);
        let mut editor = editor::Editor::default();
        let first = text.find('É').unwrap();
        let second = text.find("Part").unwrap();
        assert!(!preview.follow_source);
        assert_eq!(preview.passage_mark(4, &editor), None);
        assert!(editor.select_match(text, first..first));
        assert_eq!(preview.passage_mark(4, &editor), None);
        preview.follow_source = true;
        assert_eq!(preview.passage_mark(4, &editor), None);
        let bold = text.find("now").unwrap();
        assert!(editor.select_match(text, bold..bold));
        assert_eq!(preview.passage_mark(4, &editor), None);
        assert!(editor.select_match(text, second..second));
        assert_eq!(preview.passage_mark(5, &editor), None);
        preview.shown.as_mut().unwrap().0.revision = 5;
        assert_eq!(preview.passage_mark(5, &editor), Some(second));
        assert_eq!(preview.passage_mark(5, &editor), None);
        preview.shown.as_mut().unwrap().0.revision = 6;
        assert_eq!(preview.passage_mark(6, &editor), None);
        preview.follow_source = false;
        assert!(editor.select_match(text, first..first));
        assert_eq!(preview.passage_mark(6, &editor), None);
    }

    #[test]
    fn follow_ignores_edits_above_the_caret_then_tracks_the_next_block_once() {
        let g = graph();
        let text = "Title\n\nCurrent paragraph\n\nNext";
        let mut preview = ready_preview(&g, text);
        preview.follow_source = true;
        let mut editor = editor::Editor::default();
        let caret = text.find("paragraph").unwrap();
        assert!(editor.select_match(text, caret..caret));
        assert_eq!(preview.passage_mark(4, &editor), None);

        let edited = "New title\n\nCurrent paragraph\n\nNext";
        preview.shown = ready_preview(&g, edited).shown;
        preview.shown.as_mut().unwrap().0.revision = 5;
        let shifted = edited.find("paragraph").unwrap();
        assert!(editor.select_match(edited, shifted..shifted));
        assert_eq!(preview.passage_mark(5, &editor), None);

        // A revision can also change the block index under a stationary caret.
        let split = "New\n\ntitle\n\nCurrent paragraph\n\nNext";
        preview.shown = ready_preview(&g, split).shown;
        preview.shown.as_mut().unwrap().0.revision = 6;
        assert_eq!(preview.passage_mark(6, &editor), None);
        let next = split.find("Next").unwrap();
        assert!(editor.select_match(split, next..next));
        assert_eq!(preview.passage_mark(6, &editor), Some(next));
        assert_eq!(preview.passage_mark(6, &editor), None);
    }

    #[test]
    fn leaving_split_discards_a_pending_passage_jump() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/preview-jump"), &ctx);
        app.g = graph();
        let text = "First\n\nSecond";
        let mut preview = ready_preview(&app.g, text);
        let editor = editor::Editor::default();
        for other in [false, true] {
            app.drawing_other = other;
            preview.show_passage(4, text.find("Second").unwrap());
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    preview.show(ui, &app, 0, 4, text, other.then_some(&editor));
                });
            });
            assert_eq!(preview.passage_mark(4, &editor), None);
        }
    }

    #[test]
    fn live_checkbox_click_returns_utf8_source_offset() {
        use eframe::egui::Event as InputEvent;
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/preview-click"), &ctx);
        app.g = graph();
        let text = "# Énergie\n\n- [ ] Trace";
        let mut preview = ready_preview(&app.g, text);
        let editor = editor::Editor::default();
        let mut pos = Pos2::ZERO;
        let mut action = None;
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![InputEvent::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(InputEvent::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 320.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        action = preview
                            .show(ui, &app, 0, 4, text, Some(&editor))
                            .or(action.take());
                    });
                },
            );
            if pressed.is_none() {
                pos = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Rect(r) if r.stroke.color == tokens().lavender => {
                            Some(r.rect.center())
                        }
                        _ => None,
                    })
                    .expect("rendered checkbox");
            }
        }
        assert_eq!(
            action,
            Some(PreviewAction::Toggle(text.find("[ ]").unwrap()))
        );
    }
}
