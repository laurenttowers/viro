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
}

impl Preview {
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
    ) -> Option<PreviewAction> {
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
            if ui.button("Retry preview").clicked() {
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
        let (_, doc) = self.shown.as_ref()?;
        let mut page = render::Page {
            layout: &mut self.layout,
            app,
            mark: None,
            scroll: false,
            pattern: None,
            visible: None,
            next: None,
            toggle: None,
            edit_revision: (current && !app.drawing_other).then_some(revision),
        };
        ScrollArea::vertical()
            .id_salt(("live", &app.g.nodes[id].path))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let available = ui.available_width();
                let side = (available * 0.05).clamp(24., 48.);
                let width = (available - side * 2.).max(40.);
                let width = if app.prefs.full {
                    width
                } else {
                    width.min(app.prefs.width)
                };
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    ui.add_space(((available - width) * 0.5).max(0.));
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.set_max_width(width);
                        ui.spacing_mut().item_spacing.y = app.prefs.gap;
                        ui.add_space(10.);
                        page.layout.prepare(ui, &app.prefs, doc, false);
                        page.document(ui, doc);
                        ui.add_space(60.);
                    });
                });
            });
        if !current {
            return None;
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
                    preview.show(ui, &app, id, revision, text);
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

    #[test]
    fn live_checkbox_click_returns_utf8_source_offset() {
        use eframe::egui::Event as InputEvent;
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/preview-click"), &ctx);
        app.g = graph();
        let text = "# Énergie\n\n- [ ] Trace";
        let version = Version {
            graph: Arc::downgrade(&app.g),
            id: 0,
            revision: 4,
            palette: tokens(),
        };
        let doc = Resolvers::new(&app.g).parse(&app.g, 0, text.into());
        let mut preview = Preview {
            shown: Some((version, Arc::new(doc))),
            ..Default::default()
        };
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
                        action = preview.show(ui, &app, 0, 4, text).or(action.take());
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
