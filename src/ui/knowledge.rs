use super::*;
use search::{Job, JobPoll};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use viro::{retrieval, semantic as model};

#[derive(Default)]
struct Status {
    verified: bool,
    selected: bool,
    enabled: bool,
    paused: bool,
    bytes: u64,
}

impl Status {
    fn read(root: &Path) -> Self {
        Self {
            verified: model::installed(),
            selected: model::selected(),
            enabled: model::enabled(root),
            paused: model::paused(root),
            bytes: model::storage(root),
        }
    }
}

#[derive(Default)]
struct Results {
    key: String,
    job: Option<Job<Value>>,
    data: Value,
}

fn verified_run(
    root: &Path,
    g: &Graph,
    name: &str,
    args: &Value,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> Value {
    let current = || viro::parse::sources_current(root, g, &cancel);
    if !current() {
        return Value::Null;
    }
    let data = model::with_cancel(cancel.clone(), || {
        retrieval::run(root, g, name, args).unwrap_or_default()
    });
    if current() {
        data
    } else {
        Value::Null
    }
}

impl Results {
    fn request(&mut self, root: &Path, g: &Arc<Graph>, key: &str, related: bool) {
        let (name, args) = if related {
            (
                "find_related",
                json!({"note":key,"mode":"semantic","limit":12}),
            )
        } else {
            (
                "search_content",
                json!({"query":key,"mode":"hybrid","limit":30}),
            )
        };
        let root = root.to_owned();
        let g = g.clone();
        self.key = key.to_owned();
        self.data = Value::Null;
        self.job = Some(Job::with_token(move |cancel| {
            verified_run(&root, &g, name, &args, cancel)
        }));
    }
    fn poll(&mut self, ctx: &Context) {
        if let Some(data) = self.job.as_ref().and_then(|j| j.poll(ctx)) {
            self.data = data;
            self.job = None;
        }
    }
    fn rows<'a>(
        &'a self,
        g: &'a Graph,
        duplicates: bool,
    ) -> impl Iterator<Item = (usize, &'a Value)> {
        self.data["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(move |r| !duplicates || r["duplicate"] == true)
            .filter_map(move |r| {
                let i = g.path_id(r["path"].as_str()?)?;
                (i < g.notes).then_some((i, r))
            })
    }

    fn show(
        &self,
        ui: &mut Ui,
        g: &Graph,
        visible: &[bool],
        related: bool,
        duplicates: bool,
    ) -> Option<(usize, Option<usize>)> {
        if self.job.is_some() {
            ui.spinner();
            return None;
        }
        if self.data.is_null() {
            ui.weak("Search unavailable. Try again after refreshing this space.");
            return None;
        }
        if let Some(mode) = self.data["mode"].as_str() {
            ui.weak(format!("Ranking · {mode}"));
        }
        if let Some(reason) = self.data["fallback"].as_str() {
            ui.weak(reason);
        }
        if related && self.data["mode"] != "semantic" {
            return None;
        }
        let mut any = false;
        for (i, row) in self.rows(g, duplicates) {
            if !visible.get(i).copied().unwrap_or(false) {
                continue;
            }
            any = true;
            ui.separator();
            if ui.link(&g.nodes[i].path).clicked() {
                let mark = row["start"]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .filter(|&at| g.nodes[i].info.source.is_char_boundary(at));
                return Some((i, mark));
            }
            if related {
                ui.weak(if row["duplicate"] == true {
                    "Possible duplicate"
                } else {
                    "Suggested · not a link"
                });
            } else {
                if let Some(h) = row["heading"].as_str().filter(|s| !s.is_empty()) {
                    ui.strong(h);
                }
                if let Some(s) = row["excerpt"].as_str() {
                    ui.label(s);
                }
                if let Some(s) = row["reason"].as_str() {
                    ui.weak(s);
                }
            }
        }
        if !any {
            ui.weak("No visible matches.");
        }
        None
    }
}

#[derive(Default)]
pub(super) struct State {
    prompt: bool,
    ready: bool,
    status: Status,
    operation: Option<Job<(Status, Result<(), String>)>>,
    transfer: Option<Arc<AtomicU64>>,
    error: Option<String>,
    confirm: bool,
    index: Option<Job<Value>>,
    pending: Option<Instant>,
    message: String,
    search: Results,
    inferred: bool,
    duplicates: bool,
    related: Results,
}

impl State {
    pub(super) fn start(root: &Path, fresh: bool) -> Self {
        let mut state = Self::default();
        if !cfg!(test) {
            // Check before Editor::open remembers this space. The catalog persists even
            // when the user closes the application without pressing either button.
            state.prompt =
                fresh && cache::catalog(root).is_some_and(|p| matches!(p.try_exists(), Ok(false)));
            state.change(root, |_| Ok(()));
        }
        state
    }

    pub(super) fn invalidate(&mut self, healthy: bool) {
        self.index = None;
        self.pending = healthy.then(|| Instant::now() + Duration::from_millis(400));
        self.related = Results::default();
        self.search = Results::default();
        self.message.clear();
    }

    fn change(
        &mut self,
        root: &Path,
        action: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
    ) {
        let path = root.to_owned();
        self.operation = Some(Job::new(move |_| {
            let result = action(&path);
            (Status::read(&path), result)
        }));
        self.error = None;
        self.confirm = false;
    }

    fn install(&mut self, root: &Path) {
        let path = root.to_owned();
        let progress = Arc::new(AtomicU64::new(0));
        self.transfer = Some(progress.clone());
        self.error = None;
        self.operation = Some(Job::new(move |cancel| {
            let result = model::install(cancel, |n| progress.store(n, Ordering::Relaxed));
            (Status::read(&path), result)
        }));
    }

    fn cancel(&mut self, root: &Path) {
        if self.transfer.take().is_some() {
            self.change(root, |_| Ok(()));
        }
    }

    pub(super) fn showing_hits(&self, query: &str) -> bool {
        !self.search.key.is_empty() && self.search.key == query.trim()
    }
    fn active(&self) -> bool {
        self.status.enabled
            && self.status.verified
            && self.status.selected
            && !self.status.paused
            && self.operation.is_none()
    }

    fn poll(&mut self, ctx: &Context, root: &Path, g: &Arc<Graph>, healthy: bool) {
        if let Some(job) = &self.operation {
            match job.poll_status(ctx) {
                JobPoll::Pending => {}
                JobPoll::Completed((status, result)) => {
                    self.status = status;
                    self.error = result.err();
                    self.transfer = None;
                    self.operation = None;
                    self.ready = true;
                    if self.status.selected && self.status.verified {
                        self.prompt = false;
                    }
                    self.invalidate(healthy);
                }
                _ => {
                    self.transfer = None;
                    self.operation = None;
                    self.error = Some("Could not check the model. Retry in Settings.".into());
                }
            }
        }
        if let Some(deadline) = self.pending.filter(|_| self.active() && healthy) {
            if let Some(delay) = deadline.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(delay);
            } else {
                self.pending = None;
                let root = root.to_owned();
                let graph = g.clone();
                self.index = Some(Job::with_token(move |cancel| {
                    verified_run(&root, &graph, "index", &json!({}), cancel)
                }));
            }
        }
        if let Some(data) = self.index.as_ref().and_then(|job| job.poll(ctx)) {
            self.index = None;
            self.message = if data.is_null() || !data["fallback"].is_null() {
                "Indexing unavailable. Retry with Rebuild."
            } else {
                "Index pass complete."
            }
            .into();
            self.status.bytes = model::storage(root);
            self.related = Results::default();
        }
        self.search.poll(ctx);
        self.related.poll(ctx);
    }

    fn choice(&mut self, ui: &mut Ui, root: &Path, first: bool) {
        let mb = model::DOWNLOAD_BYTES as f64 / 1_000_000.;
        ui.label("Snowflake Arctic Embed XS · INT8 finds passages that use different words for the same idea. Your notes stay on this device.");
        ui.weak(format!("Shared model · {mb:.2} MB on disk · {}. Choose spaces separately in Settings → Search. Each indexed space uses background CPU and about 1.5 KB per vector plus metadata.",
            if self.status.verified {"already installed".to_owned()} else {format!("{mb:.2} MB download")}));
        if model::RUNTIME_BYTES != 0 {
            ui.weak(format!(
                "Bundled CPU runtime · {:.2} MB additional disk on first use · no runtime download.",
                model::RUNTIME_BYTES as f64 / 1_000_000.
            ));
        }
        if let Some(error) = &self.error {
            ui.colored_label(tokens().warning, error);
        }
        if let Some(counter) = &self.transfer {
            let ratio = counter.load(Ordering::Relaxed) as f32 / model::DOWNLOAD_BYTES as f32;
            ui.add(ProgressBar::new(ratio).show_percentage());
        }
        ui.horizontal_wrapped(|ui| {
            if first && ui_button(ui, "Skip for now", ButtonVariant::Secondary).clicked() {
                self.cancel(root);
                self.prompt = false;
                return;
            }
            if self.transfer.is_some() {
                if ui_button(ui, "Cancel", ButtonVariant::Secondary).clicked() {
                    self.cancel(root);
                }
            } else if self.operation.is_some() {
                ui.spinner();
                ui.weak("Checking local model…");
            } else if !self.ready {
                if ui_button(ui, "Retry verification", ButtonVariant::Secondary).clicked() {
                    self.change(root, |_| Ok(()));
                }
            } else if self.status.verified {
                if !self.status.selected
                    && ui_button(ui, "Use installed model", ButtonVariant::Secondary).clicked()
                {
                    self.change(root, |_| model::select());
                }
            } else if ui_button(
                ui,
                if self.error.is_some() {
                    "Retry install"
                } else {
                    "Install and enable"
                },
                ButtonVariant::Secondary,
            )
            .clicked()
            {
                self.install(root);
            }
        });
    }

    pub(super) fn frame(&mut self, ctx: &Context, root: &Path, g: &Arc<Graph>, healthy: bool) {
        self.poll(ctx, root, g, healthy);
        if self.prompt {
            TopBottomPanel::bottom("semantic setup")
                .frame(bottom_bar_frame())
                .show(ctx, |ui| {
                    bottom_bar_fill(ui);
                    ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.42)
                        .show(ui, |ui| {
                            ui.strong("Find related notes by meaning");
                            self.choice(ui, root, true);
                        });
                });
            platform::remember_bottom_inset(ctx);
        }
    }

    pub(super) fn settings(&mut self, ui: &mut Ui, root: &Path) {
        ui_section_card(
            ui,
            "Find related notes by meaning",
            None,
            |_| {},
            |ui| {
                self.choice(ui, root, false);
                if self.operation.is_some() || !self.ready {
                    return;
                }
                ui.weak(format!(
                    "Current space · {} · {:.2} MB indexed",
                    root.display(),
                    self.status.bytes as f64 / 1_000_000.
                ));
                if self.index.is_some() {
                    let (done, total) = model::progress();
                    ui.label(format!("Indexing · {done} / {total}"));
                } else if !self.message.is_empty() {
                    ui.weak(&self.message);
                }
                let mut enabled = self.status.enabled;
                let paused = self.status.paused;
                if self.status.verified && self.status.selected || enabled {
                    ui.label("Applies to this space across local workspace profiles and MCP.");
                    if ui_toggle(ui, &mut enabled, "Index this space").changed() {
                        self.change(root, move |p| model::configure(p, enabled, false));
                        return;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if enabled
                        && ui_button(
                            ui,
                            if paused { "Resume" } else { "Pause" },
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                    {
                        self.change(root, move |p| model::configure(p, true, !paused));
                    }
                    if self.active() && ui_button(ui, "Rebuild", ButtonVariant::Secondary).clicked()
                    {
                        self.change(root, model::clear);
                    }
                    if (enabled || self.status.bytes > 0)
                        && ui_button(ui, "Disable and clear index", ButtonVariant::Secondary)
                            .clicked()
                    {
                        self.change(root, |p| {
                            model::configure(p, false, false)?;
                            model::clear(p)
                        });
                    }
                    if self.status.verified
                        && ui_button(ui, "Uninstall…", ButtonVariant::Ghost).clicked()
                    {
                        self.confirm = true;
                    }
                    if ui_button(ui, "Refresh status", ButtonVariant::Ghost).clicked() {
                        self.change(root, |_| Ok(()));
                    }
                });
                if self.confirm {
                    ui.colored_label(tokens().warning,"Remove XS for every space under this Windows account? Desktop and MCP will lose semantic search. Your notes stay intact.");
                    ui.horizontal_wrapped(|ui| {
                        if ui_button(ui, "Keep model", ButtonVariant::Secondary).clicked() {
                            self.confirm = false;
                        }
                        if ui_button(ui, "Remove shared model", ButtonVariant::Danger).clicked() {
                            self.change(root, |_| model::uninstall());
                        }
                    });
                }
            },
        );
    }

    pub(super) fn edges<'a>(
        &'a self,
        g: &'a Graph,
        selected: Option<usize>,
    ) -> impl Iterator<Item = usize> + 'a {
        let show = self.related.data["mode"] == "semantic"
            && self.inferred
            && self.active()
            && selected.is_some_and(|i| g.nodes[i].path == self.related.key);
        self.related
            .rows(g, self.duplicates)
            .filter_map(move |(i, _)| show.then_some(i))
    }
}

impl App {
    pub(super) fn hybrid_results(&mut self, ui: &mut Ui) -> bool {
        let key = self.query.trim();
        if key != self.knowledge.search.key {
            self.knowledge.search = Results::default();
        }
        if key.is_empty() || !self.error.is_empty() {
            return false;
        }
        let search = &mut self.knowledge.search;
        if search.key.is_empty() {
            if ui_button(ui,"Search by meaning + keywords",ButtonVariant::Secondary)
                .on_hover_text("Search the whole space in natural language. Uses keywords when the model is off.").clicked(){
                search.request(&self.root,&self.g,key,false);
            }
            return false;
        }
        if ui_button(ui, "Back to exact search", ButtonVariant::Secondary).clicked() {
            *search = Results::default();
            return false;
        }
        let clicked = ScrollArea::vertical()
            .id_salt("meaning hits")
            .show(ui, |ui| search.show(ui, &self.g, &self.shown, false, false))
            .inner;
        if let Some((i, mark)) = clicked {
            self.open_hit(i, mark, 0);
        }
        true
    }

    pub(super) fn semantic_suggestions(&mut self, ui: &mut Ui) {
        if !self.knowledge.active() || !self.error.is_empty() {
            return;
        }
        let state = &mut self.knowledge;
        ui.separator();
        ui_toggle(ui, &mut state.inferred, "Suggested edges");
        if !state.inferred {
            state.related = Results::default();
            return;
        }
        ui.weak("Dashed lines show similarity, not authored links.");
        ui_toggle(ui, &mut state.duplicates, "Possible duplicates only");
        let Some(i) = self.selected.filter(|&i| i < self.g.notes) else {
            ui.weak("Select a note to find suggestions.");
            return;
        };
        let key = &self.g.nodes[i].path;
        if state.related.key != *key {
            state.related.request(&self.root, &self.g, key, true);
        }
        if let Some((j, _)) = state
            .related
            .show(ui, &self.g, &self.shown, true, state.duplicates)
        {
            self.jump(j, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verify_watcher_generation_before_desktop_search() {
        let dir = std::env::temp_dir().join(format!("viro-verify-search-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("visible.md");
        std::fs::write(&path, "hello\r\nworld").unwrap();
        let mut files = viro::parse::Files::new();
        viro::parse::refresh_index(&dir, &mut files, &[], true).unwrap();
        let g = Graph::build(&files);
        let search = || {
            verified_run(
                &dir,
                &g,
                "search_content",
                &json!({"query":"hello","mode":"lexical"}),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )
        };
        assert_eq!(search()["results"][0]["path"], "visible.md");
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap();
            assert!(search().is_null());
            drop(lock);
        }
        std::fs::write(&path, "changed").unwrap();
        assert!(search().is_null());
        std::fs::remove_file(&path).unwrap();
        assert!(search().is_null());
        std::fs::remove_dir(&dir).unwrap();
    }
    #[test]
    fn authored_fallback_is_never_painted_as_similarity() {
        let files = [
            (
                "a.md".to_owned(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan("[[b]]")),
                },
            ),
            (
                "b.md".to_owned(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan("Hello")),
                },
            ),
        ]
        .into_iter()
        .collect();
        let graph = Graph::build(&files);
        let mut state = State {
            inferred: true,
            status: Status {
                verified: true,
                selected: true,
                enabled: true,
                ..Default::default()
            },
            related: Results {
                key: "a.md".into(),
                data: json!({"mode":"graph","results":[{"path":"b.md"}]}),
                ..Default::default()
            },
            ..Default::default()
        };
        let origin = graph.path_id("a.md");
        assert_eq!(state.edges(&graph, origin).count(), 0);
        state.related.data["mode"] = json!("semantic");
        assert_eq!(state.edges(&graph, origin).next(), graph.path_id("b.md"));
        state.duplicates = true;
        assert_eq!(state.edges(&graph, origin).count(), 0);
        state.duplicates = false;
        state.invalidate(false);
        assert_eq!(state.edges(&graph, origin).count(), 0);
        assert!(state.pending.is_none());
    }
    #[test]
    fn fresh_prompt_renders_at_two_scales_and_skip_is_offline() {
        for (width, scale) in [(350., 1.5), (960., 1.)] {
            let ctx = Context::default();
            theme::install(&ctx);
            ctx.set_pixels_per_point(scale);
            let mut state = State {
                prompt: true,
                ready: true,
                ..Default::default()
            };
            let frame = |state: &mut State, events| {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 780.))),
                    events,
                    ..Default::default()
                };
                let mut labels = vec![];
                let output = ctx.run(raw, |ctx| {
                    CentralPanel::default()
                        .show(ctx, |ui| state.choice(ui, Path::new("fixture"), true));
                });
                for shape in output.shapes {
                    if let epaint::Shape::Text(t) = shape.shape {
                        labels.push((t.galley.text().to_string(), t.visual_bounding_rect()));
                    }
                }
                labels
            };
            let labels = frame(&mut state, vec![]);
            for name in ["Skip for now", "Install and enable"] {
                let rect = labels.iter().find(|(s, _)| s == name).unwrap().1;
                assert!(rect.left() >= 0. && rect.right() <= width);
            }
            if width > 400. {
                let press = |key| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                };
                frame(&mut state, vec![press(Key::Tab)]);
                frame(&mut state, vec![]);
                let focused = ctx.memory(|m| m.focused()).unwrap();
                let skip = labels
                    .iter()
                    .find(|(s, _)| s == "Skip for now")
                    .unwrap()
                    .1
                    .center();
                assert!(ctx.read_response(focused).unwrap().rect.contains(skip));
                frame(&mut state, vec![press(Key::Enter)]);
                assert!(!state.prompt && state.operation.is_none());
                continue;
            }
            let pos = labels
                .iter()
                .find(|(s, _)| s == "Skip for now")
                .unwrap()
                .1
                .center();
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(
                &mut state,
                vec![Event::PointerMoved(pos), click(true), click(false)],
            );
            assert!(
                !state.prompt
                    && state.operation.is_none()
                    && state.transfer.is_none()
                    && state.index.is_none()
            );
        }
    }
}
