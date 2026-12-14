use super::*;
use crate::parse::Index;
use eframe::egui::text::LayoutJob;
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

mod code;
mod find;
mod inspector;
mod media;
pub(super) use media::{thumbnail, viewer};
pub(super) fn invalidate_media(ctx: &Context) {
    media::invalidate(ctx);
}
mod preview;
mod render;
use find::Find;
pub(super) use preview::{Preview, PreviewAction};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub size: f32,
    pub face: ReadingFace,
    pub tracking: f32,
    pub weight: u8,
    pub heading_scale: f32,
    pub line: f32,
    pub gap: f32,
    pub width: f32,
    pub full: bool,
    pub numbers: bool,
    pub wrap: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            size: 16.,
            face: ReadingFace::default(),
            tracking: 0.,
            weight: 0,
            heading_scale: 1.,
            line: 1.6,
            gap: 12.,
            width: 808.,
            full: false,
            numbers: false,
            wrap: false,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum ReadingFace {
    #[default]
    System,
    Georgia,
    Cambria,
    Arial,
    Mono,
}
impl ReadingFace {
    fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Georgia => "Georgia",
            Self::Cambria => "Cambria",
            Self::Arial => "Arial",
            Self::Mono => "Monospace",
        }
    }
    fn family(self) -> FontFamily {
        match self {
            Self::System => FontFamily::Proportional,
            Self::Mono => FontFamily::Monospace,
            _ => FontFamily::Name(self.name().to_ascii_lowercase().into()),
        }
    }
    pub(super) fn font(self, ui: &Ui, size: f32) -> FontId {
        let custom = FontFamily::Name("reading".into());
        if self == Self::System && ui.fonts(|f| f.families().contains(&custom)) {
            return FontId::new(size, custom);
        }
        let family = self.family();
        if !matches!(self, Self::System | Self::Mono)
            && !ui.fonts(|f| f.families().contains(&family))
        {
            return FontId::proportional(size);
        }
        FontId::new(size, family)
    }
}
impl Preferences {
    pub(super) fn manuscript_width(&self, pane: f32) -> f32 {
        let pane = pane.max(0.0);
        // Heading fold hit box reaches 22.5 points into the left gutter.
        let gutter = (pane * 0.055).clamp(24.0, 48.0);
        let available = (pane - 2.0 * gutter).max(pane.min(40.0));
        if self.full {
            available
        } else {
            available.min(self.width)
        }
    }

    pub(super) fn typography(&mut self, ui: &mut Ui) {
        let fonts = ui.fonts(|f| f.families());
        let options: Vec<_> = [
            ReadingFace::System,
            ReadingFace::Georgia,
            ReadingFace::Cambria,
            ReadingFace::Arial,
            ReadingFace::Mono,
        ]
        .into_iter()
        .filter(|face| fonts.contains(&face.family()))
        .map(|face| (face, face.name()))
        .collect();
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2(112., CONTROL_MD),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(112.);
                    ui.label("Reading font");
                },
            );
            ui_select(
                ui,
                "reading-font",
                self.face.name(),
                if ui.available_width() < 160. {
                    126.
                } else {
                    200.
                },
                &mut self.face,
                &options,
            );
        });
    }
    pub(super) fn valid(&self) -> bool {
        (10.0..=36.).contains(&self.size)
            && (1.0..=2.).contains(&self.line)
            && (0.0..=40.).contains(&self.gap)
            && (200.0..=3000.).contains(&self.width)
            && self.weight <= 2
            && (-0.5..=2.).contains(&self.tracking)
            && (0.8..=1.5).contains(&self.heading_scale)
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 6.;
        self.typography(ui);
        ui.label("Text size");
        ui_slider_f32(ui, &mut self.size, 10.0..=36., " pt");
        ui.label("Line height");
        ui_slider_f32(ui, &mut self.line, 1.0..=2., "×");
        ui.label("Paragraph spacing");
        ui_slider_f32(ui, &mut self.gap, 0.0..=40., " px");
        ui.label("Reading width");
        ui_slider_f32(ui, &mut self.width, 400.0..=1600., " px");
        ui_toggle(ui, &mut self.full, "Full width");
        ui_toggle(ui, &mut self.numbers, "Code line numbers");
        ui_toggle(ui, &mut self.wrap, "Wrap code");
        ui_menu_separator(ui);
        if ui_button(ui, "Reset reader", ButtonVariant::Ghost).clicked() {
            *self = Self::default()
        }
    }
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Presentation {
    custom: Option<Preferences>,
    map: bool,
    typewriter: bool,
}
impl Presentation {
    pub fn valid(&self) -> bool {
        self.custom.as_ref().is_none_or(Preferences::valid)
    }
}
#[derive(Default)]
pub(super) struct Reader {
    layout: render::LayoutCache,
    links_cache: [inspector::LinksHeightCache; 2],
    pub offset: f32,
    pub restore: bool,
    pub find_open: bool,
    pub visible_heading: Option<usize>,
    find: Find,
    pub mark: Option<usize>,
    pub scroll: bool,
    pub expanded: bool,
    pub links: bool,
    pub source: bool,
    source_match: bool,
    pub doc: Option<Arc<Document>>,
    /// The inline property edit in progress, if any.
    property_edit: Option<inspector::PropertyEdit>,
    /// Inspector rows of the shown note, rebuilt only when its text changes.
    property_cache: Option<inspector::PropertyCache>,
}

impl Reader {
    pub(super) fn showing_source(&self) -> bool {
        self.source || self.source_match
    }
    pub(super) fn toggle_source(&mut self) {
        self.source = !self.showing_source();
        self.clear_source_match();
    }
    fn clear_source_match(&mut self) {
        if self.source_match {
            self.source_match = false;
            self.restore = true;
            self.mark = None;
            self.scroll = false;
        }
    }
    pub(super) fn find_draft(&mut self, ui: &mut Ui, text: &str) -> Option<Range<usize>> {
        self.find.draft(ui, &mut self.find_open, text)
    }
    /// Gives an active property edit first refusal on Escape, before any
    /// shell shortcut can use the key to close Find or the inspector popup.
    /// An edit that was not shown in the previous pass is stale and dropped.
    pub(super) fn cancel_property_edit(&mut self, ctx: &Context) -> bool {
        match &self.property_edit {
            None => return false,
            Some(edit) if !edit.shown_since(ctx.cumulative_pass_nr()) => {
                self.property_edit = None;
                return false;
            }
            Some(_) => {}
        }
        let cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if cancel {
            self.property_edit = None;
        }
        cancel
    }
    pub(super) fn close_find(&mut self) {
        self.find.reset_focus();
        self.find_open = false;
        self.clear_source_match();
    }
    pub(super) fn invalidate_style(&mut self, ctx: &Context) {
        self.doc = None;
        self.layout = Default::default();
        ctx.data_mut(|d| d.remove::<Documents>(Id::new("viro-reader-documents")));
    }
}
pub(super) struct Document {
    id: usize,
    raw: String,
    paragraphs: Vec<Paragraph>,
}
#[derive(Clone)]
struct Documents {
    snapshot: std::sync::Weak<Graph>,
    index: Arc<Index>,
    pages: std::collections::VecDeque<Arc<Document>>,
}
impl Documents {
    fn new(g: &Arc<Graph>) -> Self {
        // A missing target must never shadow an indexed attachment or note.
        let paths: Vec<_> = g
            .nodes
            .iter()
            .map(|n| {
                if n.kind == Kind::Ghost {
                    String::new()
                } else {
                    n.path.clone()
                }
            })
            .collect();
        Self {
            snapshot: Arc::downgrade(g),
            index: Arc::new(Index::new(&paths)),
            pages: Default::default(),
        }
    }
    fn get(&mut self, g: &Arc<Graph>, id: usize) -> Arc<Document> {
        if !self.snapshot.ptr_eq(&Arc::downgrade(g)) {
            *self = Self::new(g);
        }
        let page = if let Some(i) = self.pages.iter().position(|d| d.id == id) {
            self.pages.remove(i).unwrap()
        } else {
            let raw = &g.nodes[id].info.source;
            Arc::new(Document::parse_range(
                id,
                raw.to_string(),
                g,
                &self.index,
                0..raw.len(),
                &mut EmbedState::default(),
                None,
            ))
        };
        // Bound the number of cached pages and the combined source of nested embeds.
        if page.source_bytes() <= 2 * 1024 * 1024 {
            self.pages.push_front(page.clone());
            self.pages.truncate(12);
            let mut budget = 4 * 1024 * 1024usize;
            self.pages.retain(|doc| {
                let Some(left) = budget.checked_sub(doc.source_bytes()) else {
                    return false;
                };
                budget = left;
                true
            });
        }
        page
    }
}
fn cached_document(ui: &Ui, g: &Arc<Graph>, id: usize) -> Arc<Document> {
    let key = Id::new("viro-reader-documents");
    let mut docs = ui
        .data(|d| d.get_temp::<Documents>(key))
        .unwrap_or_else(|| Documents::new(g));
    let page = docs.get(g, id);
    ui.data_mut(|d| d.insert_temp(key, docs));
    page
}
#[derive(Default)]
struct Paragraph {
    job: LayoutJob,
    heading: Option<usize>,
    fragments: Vec<Option<usize>>,
    kind: Block,
    span: Range<usize>,
    links: Vec<(Range<usize>, usize)>,
    chars: usize,
    task: Option<TaskMarker>,
    // Markdown byte ranges mapped to character indices in the rendered paragraph.
    anchors: Vec<(Range<usize>, usize)>,
}
struct TaskMarker {
    offset: usize,
    character: usize,
    done: bool,
    editable: bool,
}
#[derive(Default)]
enum Block {
    #[default]
    Text,
    Cell(Vec<Paragraph>),
    Rule,
    Code {
        language: String,
        syntax: Box<[std::sync::OnceLock<LayoutJob>; 2]>,
    },
    Quote {
        kind: String,
        fold: Option<bool>,
        body: Vec<Paragraph>,
    },
    Table {
        align: Vec<pulldown_cmark::Alignment>,
        rows: Vec<Vec<Paragraph>>,
    },
    Embed {
        target: Option<usize>,
        attachment: Option<String>,
        fragment: String,
        label: String,
        content: Option<Box<Document>>,
    },
}
impl Paragraph {
    fn trim_callout(&mut self, text: String) {
        let start = self.job.text.rfind(&text).unwrap_or_default();
        let end = start + text.len();
        let skip = self.job.text[..start].chars().count();
        self.job.sections.retain_mut(|s| {
            let range = &mut s.byte_range;
            *range = range.start.saturating_sub(start)..range.end.min(end).saturating_sub(start);
            range.start < range.end
        });
        self.chars = text.chars().count();
        for (r, _) in &mut self.links {
            *r = r.start.saturating_sub(skip)..r.end.saturating_sub(skip).min(self.chars)
        }
        for (_, pos) in &mut self.anchors {
            *pos = pos.saturating_sub(skip).min(self.chars)
        }
        self.job.text = text;
    }
    fn push(
        &mut self,
        text: &str,
        format: TextFormat,
        target: Option<usize>,
        fragment: Option<usize>,
    ) {
        let start = self.chars;
        self.chars += text.chars().count();
        self.job.append(text, 0., format);
        if let Some(id) = target {
            self.fragments.push(fragment);
            self.links.push((start..self.chars, id))
        }
    }
    fn flush(&mut self, out: &mut Vec<Self>) {
        if !self.job.text.is_empty() || !matches!(self.kind, Block::Text) {
            out.push(std::mem::take(self))
        }
    }
}
fn heading(s: &str) -> &str {
    s.lines()
        .next()
        .unwrap_or("")
        .trim_start_matches('#')
        .trim()
        .trim_end_matches('#')
        .trim()
}
pub(super) fn section(g: &Graph, id: usize, fragment: &str) -> Option<Range<usize>> {
    section_in(&g.nodes[id].info, fragment)
}
fn section_in(info: &crate::parse::Info, fragment: &str) -> Option<Range<usize>> {
    let raw = &info.source;
    if fragment.is_empty() {
        return Some(0..raw.len());
    }
    if fragment.starts_with('^') {
        let pos = *info.lines.iter().find(|&&p| {
            raw[p..]
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .next_back()
                == Some(fragment)
        })?;
        let line = raw[pos..].lines().next()?;
        let end = if line.trim() == fragment && raw[..pos].ends_with("\n\n") {
            raw[..pos].trim_end().len()
        } else {
            pos + line.len()
        };
        let start = raw[..end].rfind("\n\n").map_or(0, |p| p + 2);
        return Some(start..end);
    }
    let names: Vec<_> = fragment
        .split('#')
        .map(|s| s.trim().to_lowercase())
        .collect();
    let mut parents = Vec::new();
    let at = info.headings.iter().position(|&p| {
        let level = raw[p..].bytes().take_while(|&c| c == b'#').count();
        while parents.last().is_some_and(|(d, _)| *d >= level) {
            parents.pop();
        }
        parents.push((level, heading(&raw[p..]).to_lowercase()));
        parents.len() >= names.len()
            && parents
                .iter()
                .rev()
                .map(|(_, s)| s)
                .take(names.len())
                .eq(names.iter().rev())
    })?;
    let start = info.headings[at];
    let depth = |p: usize| raw[p..].bytes().take_while(|&b| b == b'#').count();
    let end = info.headings[at + 1..]
        .iter()
        .find(|&&p| depth(p) <= depth(start))
        .copied()
        .unwrap_or(raw.len());
    Some(start..end)
}
#[derive(Default)]
struct EmbedState {
    stack: Vec<usize>,
    used: usize,
}

impl Document {
    fn source_bytes(&self) -> usize {
        fn nested(p: &Paragraph) -> usize {
            match &p.kind {
                Block::Embed {
                    content: Some(doc), ..
                } => doc.source_bytes(),
                Block::Quote { body, .. } | Block::Cell(body) => body.iter().map(nested).sum(),
                Block::Table { rows, .. } => rows.iter().flatten().map(nested).sum(),
                _ => 0,
            }
        }
        self.raw.len() + self.paragraphs.iter().map(nested).sum::<usize>()
    }
    fn anchor(&self, offset: usize) -> Option<(usize, usize)> {
        self.paragraphs
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.anchor(&self.raw, offset).map(|x| (i, x)))
    }
    #[cfg(test)]
    fn parse(id: usize, raw: String, g: &Graph) -> Self {
        let paths: Vec<_> = g.nodes.iter().map(|n| n.path.clone()).collect();
        let index = Index::new(&paths);
        let len = raw.len();
        Self::parse_range(id, raw, g, &index, 0..len, &mut EmbedState::default(), None)
    }
    fn parse_range(
        id: usize,
        raw: String,
        g: &Graph,
        index: &Index,
        range: Range<usize>,
        embeds: &mut EmbedState,
        draft: Option<&preview::Draft>,
    ) -> Self {
        embeds.stack.push(id);
        let body = &raw[range.clone()];
        let body = search::frontmatter(body).map_or(body, |(_, s)| s);
        let base = range.end - body.len();
        let options = Options::ENABLE_WIKILINKS
            | Options::ENABLE_TABLES
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS;
        let mut paragraphs = vec![];
        let mut block = Paragraph::default();
        let mut heading = 0;
        let mut strong = false;
        let mut italic = false;
        let mut strike = false;
        let mut code = false;
        let mut quotes = Vec::new();
        let mut target = None;
        let mut unresolved = false;
        let missing: std::collections::HashSet<_> = g.nodes[id]
            .outgoing
            .iter()
            .filter(|&&j| g.nodes[j].kind == Kind::Ghost)
            .filter_map(|&j| g.occurrences.get(&(id, j)))
            .flatten()
            .copied()
            .collect();
        let mut fragment = None;
        let mut lists = Vec::new();
        let mut table = Paragraph::default();
        let mut cell_parts = Vec::new();
        let mut image = false;
        for (event, range) in pulldown_cmark::utils::TextMergeWithOffset::new(
            Parser::new_ext(body, options).into_offset_iter(),
        ) {
            let span = base + range.start..base + range.end;
            if image {
                if matches!(event, Event::End(TagEnd::Image)) {
                    image = false;
                }
                continue;
            }
            let inline_code = matches!(event, Event::Code(_));
            let text = match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    block.flush(&mut paragraphs);
                    heading = level as usize;
                    block.heading = Some(span.start);
                    block.span = span;
                    continue;
                }
                Event::End(TagEnd::Heading(_)) => {
                    if heading == 1
                        && paragraphs.is_empty()
                        && block.job.text.trim() == g.nodes[id].title
                        && draft.is_none()
                        && embeds.stack.len() == 1
                    {
                        block = Paragraph::default();
                    }
                    heading = 0;
                    block.flush(&mut paragraphs);
                    continue;
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    block.flush(&mut paragraphs);
                    quotes.push((paragraphs.len(), span));
                    continue;
                }
                Event::End(TagEnd::BlockQuote(_)) => {
                    block.flush(&mut paragraphs);
                    if let Some((start, range)) = quotes.pop() {
                        let mut children = paragraphs.split_off(start);
                        let mut header = Paragraph::default();
                        let mut kind = String::new();
                        let mut fold = None;
                        if let Some((name, caption)) = children
                            .first()
                            .and_then(|p| p.job.text.strip_prefix("[!"))
                            .and_then(|s| s.split_once(']'))
                        {
                            kind = name.to_lowercase();
                            fold = match caption.chars().next() {
                                Some('+') => Some(true),
                                Some('-') => Some(false),
                                _ => None,
                            };
                            let title = caption.trim_start_matches(['+', '-']).trim();
                            let text = if title.is_empty() { name } else { title }.to_owned();
                            header = children.remove(0);
                            header.trim_callout(text);
                        }
                        header.span = range;
                        header.kind = Block::Quote {
                            kind,
                            fold,
                            body: children,
                        };
                        paragraphs.push(header)
                    }
                    continue;
                }
                Event::Start(Tag::Table(align)) => {
                    block.flush(&mut paragraphs);
                    table.span = span;
                    table.kind = Block::Table {
                        align,
                        rows: Vec::new(),
                    };
                    continue;
                }
                Event::Start(Tag::TableHead | Tag::TableRow) => {
                    if let Block::Table { rows, .. } = &mut table.kind {
                        rows.push(Vec::new())
                    }
                    continue;
                }
                Event::End(TagEnd::TableCell) => {
                    if let Block::Table { rows, .. } = &mut table.kind {
                        if let Some(row) = rows.last_mut() {
                            if cell_parts.is_empty() {
                                row.push(std::mem::take(&mut block))
                            } else {
                                block.flush(&mut cell_parts);
                                let mut cell = Paragraph::default();
                                for part in &cell_parts {
                                    cell.job.text.push_str(&part.job.text);
                                }
                                cell.kind = Block::Cell(std::mem::take(&mut cell_parts));
                                row.push(cell)
                            }
                        }
                    }
                    continue;
                }
                Event::End(TagEnd::Table) => {
                    table.flush(&mut paragraphs);
                    continue;
                }
                Event::Start(Tag::FootnoteDefinition(name)) => format!("[{name}]   ").into(),
                Event::FootnoteReference(name) => {
                    let dest = format!("[^{name}]:");
                    if let Some(pos) = raw.find(&dest) {
                        block.anchors.push((span, block.chars));
                        block.push(
                            &format!("[{name}]"),
                            TextFormat {
                                font_id: FontId::proportional(12.),
                                color: tokens().lavender,
                                ..Default::default()
                            },
                            Some(id),
                            Some(pos + dest.len()),
                        );
                    }
                    continue;
                }
                Event::Start(Tag::Strong) => {
                    strong = true;
                    continue;
                }
                Event::End(TagEnd::Strong) => {
                    strong = false;
                    continue;
                }
                Event::Start(Tag::Emphasis) => {
                    italic = true;
                    continue;
                }
                Event::End(TagEnd::Emphasis) => {
                    italic = false;
                    continue;
                }
                Event::Start(Tag::Strikethrough) => {
                    strike = true;
                    continue;
                }
                Event::End(TagEnd::Strikethrough) => {
                    strike = false;
                    continue;
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    block.flush(&mut paragraphs);
                    block.span = span;
                    block.kind = Block::Code {
                        language: match kind {
                            pulldown_cmark::CodeBlockKind::Fenced(s) => {
                                s.split_whitespace().next().unwrap_or("").to_owned()
                            }
                            _ => String::new(),
                        },
                        syntax: Default::default(),
                    };
                    code = true;
                    continue;
                }
                Event::End(TagEnd::CodeBlock) => {
                    code = false;
                    block.flush(&mut paragraphs);
                    continue;
                }
                Event::Start(Tag::List(start)) => {
                    block.flush(&mut paragraphs);
                    lists.push(start);
                    continue;
                }
                Event::End(TagEnd::List(_)) => {
                    lists.pop();
                    continue;
                }
                Event::Start(Tag::Item) => {
                    block.flush(&mut paragraphs);
                    let prefix = if let Some(Some(n)) = lists.last_mut() {
                        let s = format!("{n}.  ");
                        *n += 1;
                        s
                    } else {
                        "•  ".into()
                    };
                    format!("{}{prefix}", "    ".repeat(lists.len().saturating_sub(1))).into()
                }
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    ..
                })
                | Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    ..
                }) => {
                    let wiki = matches!(link_type, LinkType::WikiLink { .. });
                    let raw_key = if wiki {
                        dest_url.trim_end_matches('\\')
                    } else {
                        dest_url.as_ref()
                    };
                    let (name, part) = raw_key.split_once('#').unwrap_or_else(|| {
                        if wiki {
                            if let Some(i) = raw_key.find('^') {
                                return raw_key.split_at(i);
                            }
                        }
                        (raw_key, "")
                    });
                    let decode = |s: &str| {
                        if wiki {
                            s.to_owned()
                        } else {
                            percent_decode_str(s).decode_utf8_lossy().into_owned()
                        }
                    };
                    let key = decode(raw_key);
                    let name = decode(name);
                    let part = decode(part);
                    let part = part.as_str();
                    let is_embed = raw[span.clone()].starts_with('!');
                    let offset = span.start + usize::from(is_embed);
                    let dest = if name.is_empty() && !part.is_empty() {
                        Some(id)
                    } else if let Some(draft) = draft {
                        draft.refs.get(&offset).copied().flatten()
                    } else {
                        index.resolve(id, wiki, name.trim()).filter(|&j| {
                            g.nodes[j].kind != Kind::Ghost && g.occurrences.contains_key(&(id, j))
                        })
                    };
                    if is_embed {
                        image = true;
                        let mut embed = Paragraph {
                            span,
                            ..Default::default()
                        };
                        let content = dest
                            .filter(|&j| {
                                j < g.notes
                                    && embeds.used < 16
                                    && embeds.stack.len() < 4
                                    && !embeds.stack.contains(&j)
                            })
                            .and_then(|j| {
                                let r = section(g, j, part)?;
                                embeds.used += 1;
                                Some(Box::new(Self::parse_range(
                                    j,
                                    g.nodes[j].info.source.to_string(),
                                    g,
                                    index,
                                    r,
                                    embeds,
                                    None,
                                )))
                            });
                        embed.kind = Block::Embed {
                            // Draft references are file-index IDs. Only the leading notes
                            // share their IDs with graph nodes.
                            attachment: draft
                                .and_then(|_| dest.filter(|&j| j >= g.notes))
                                .and_then(|j| g.files.get(j))
                                .cloned(),
                            target: dest.filter(|&j| draft.is_none() || j < g.notes),
                            fragment: part.to_owned(),
                            label: key,
                            content,
                        };
                        if let Block::Table { rows, .. } = &mut table.kind {
                            if !rows.is_empty() {
                                block.flush(&mut cell_parts);
                                cell_parts.push(embed)
                            }
                        } else {
                            block.flush(&mut paragraphs);
                            paragraphs.push(embed)
                        }
                    } else {
                        unresolved = dest.is_none()
                            && draft.map_or_else(
                                || missing.contains(&span.start),
                                |d| d.refs.contains_key(&offset),
                            );
                        block.anchors.push((span, block.chars));
                        target = dest.filter(|&j| j < g.notes);
                        fragment = target
                            .filter(|_| !part.is_empty())
                            .and_then(|j| match draft {
                                Some(d) if j == id => section_in(&d.info, part),
                                _ => section(g, j, part),
                            })
                            .map(|r| r.start);
                    }
                    continue;
                }
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    target = None;
                    unresolved = false;
                    fragment = None;
                    continue;
                }
                Event::End(TagEnd::Paragraph | TagEnd::Item) => {
                    block.flush(&mut paragraphs);
                    continue;
                }
                Event::TaskListMarker(done) => {
                    // Replace the list bullet, preserving nested indentation.
                    block = Paragraph::default();
                    let indent = "    ".repeat(lists.len().saturating_sub(1));
                    block.task = Some(TaskMarker {
                        offset: span.start + raw[span.clone()].find('[').unwrap_or_default(),
                        character: indent.len(),
                        done,
                        // Never apply an embedded document's byte offset to its parent.
                        editable: embeds.stack.len() == 1,
                    });
                    format!("{indent}\u{2003}  ").into()
                }
                Event::Text(s) | Event::Code(s) => s,
                Event::HardBreak | Event::SoftBreak => {
                    if !quotes.is_empty() && block.job.text.starts_with("[!") {
                        block.flush(&mut paragraphs);
                        continue;
                    }
                    "\n".into()
                }
                Event::Rule => {
                    block.flush(&mut paragraphs);
                    paragraphs.push(Paragraph {
                        kind: Block::Rule,
                        span,
                        ..Default::default()
                    });
                    continue;
                }
                _ => continue,
            };
            let mono = code || inline_code;
            let completed = block
                .task
                .as_ref()
                .is_some_and(|t| t.done && !span.contains(&t.offset));
            let color = if unresolved {
                tokens().error
            } else if target.is_some() {
                tokens().lavender
            } else if completed {
                tokens().secondary
            } else if strong || heading > 0 {
                tokens().text
            } else if mono {
                tokens().lavender
            } else {
                tokens().text
            };
            let size = match heading {
                0 => 16.,
                1 => 34.,
                2 => 25.,
                3 => 20.,
                4 => 18.,
                5 => 16.,
                _ => 15.,
            };
            let mut format = TextFormat {
                font_id: if mono {
                    FontId::monospace(14.)
                } else if strong || heading > 0 {
                    semibold(size)
                } else {
                    FontId::proportional(size)
                },
                color,
                italics: italic,
                background: if mono {
                    tokens().input
                } else {
                    Color32::TRANSPARENT
                },
                strikethrough: if strike || completed {
                    Stroke::new(1_f32, color)
                } else {
                    Stroke::NONE
                },
                underline: if unresolved {
                    Stroke::new(0.8_f32, tokens().error)
                } else if target.is_some() {
                    Stroke::new(0.8_f32, tokens().lavender.gamma_multiply(0.64))
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            };
            block.anchors.push((span, block.chars));
            if !mono && text.matches("==").count() >= 2 {
                for (k, part) in text.split("==").enumerate() {
                    format.background = if k % 2 == 1 {
                        tokens().panel.lerp_to_gamma(tokens().warning, 0.3)
                    } else {
                        Color32::TRANSPARENT
                    };
                    block.push(part, format.clone(), target, fragment)
                }
            } else {
                block.push(&text, format, target, fragment)
            }
        }
        block.flush(&mut paragraphs);
        embeds.stack.pop();
        Self {
            id,
            raw,
            paragraphs,
        }
    }
}

impl App {
    pub(super) fn read_note(&mut self, ui: &mut Ui, i: usize) {
        if let Some((id, offset, mode)) = self.draw_note(ui, i) {
            self.open_note(id, offset, mode)
        }
    }
    fn draw_note(&mut self, ui: &mut Ui, i: usize) -> Option<(usize, Option<usize>, u8)> {
        let g = self.g.clone();
        let n = &g.nodes[i];
        let doc = self
            .reader
            .doc
            .take()
            .filter(|d| d.id == i)
            .unwrap_or_else(|| cached_document(ui, &g, i));
        let mark = self.reader.mark;
        let scroll = std::mem::take(&mut self.reader.scroll);
        let title = mark.is_some_and(|m| {
            n.info.headings.first().is_some_and(|&h| {
                let line = doc.raw[h..].lines().next().unwrap_or("");
                (h..h + line.len()).contains(&m) && heading(line) == n.title
            })
        });
        if scroll && title {
            ui.scroll_to_cursor(Some(Align::Min))
        }
        if scroll {
            self.reader.source_match =
                !self.reader.source && !title && mark.is_some_and(|pos| doc.anchor(pos).is_none());
        }
        let source = self.reader.source || self.reader.source_match;
        let mut layout = std::mem::take(&mut self.reader.layout);
        layout.prepare(ui, &self.prefs, &doc, source);
        let mut page = render::Page {
            layout: &mut layout,
            app: self,
            prefs: &self.prefs,
            mark,
            scroll,
            pattern: if self.reader.find_open {
                self.reader.find.pattern.as_ref()
            } else {
                None
            },
            visible: None,
            next: None,
            toggle: None,
            edit_revision: (self.author.can_edit(&n.path)
                && !self.drawing_other
                && self.ws.view() == View::Note
                && self.ws.current().page.path == n.path)
                .then_some(Arc::as_ptr(&doc) as usize as u64),
        };
        if source {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for (line_no, &start) in n.info.lines.iter().enumerate() {
                    let end = n
                        .info
                        .lines
                        .get(line_no + 1)
                        .copied()
                        .unwrap_or(doc.raw.len());
                    let hit = mark.is_some_and(|p| (start..end).contains(&p));
                    if ui.next_widget_position().y <= ui.clip_rect().top() + 30.
                        && n.info.headings.binary_search(&start).is_ok()
                    {
                        page.visible = Some(start)
                    }
                    if !(hit && scroll) && page.layout.skip(ui, line_no) {
                        continue;
                    }
                    let line = &doc.raw[start..end];
                    let mut job = LayoutJob::default();
                    job.append(
                        line.trim_end_matches('\n'),
                        0.,
                        TextFormat {
                            font_id: FontId::monospace(self.prefs.size * 0.9),
                            color: tokens().text,
                            line_height: Some(self.prefs.size * 1.4),
                            background: if hit {
                                tokens().panel.lerp_to_gamma(tokens().warning, 0.3)
                            } else {
                                Color32::TRANSPARENT
                            },
                            ..Default::default()
                        },
                    );
                    if let Some(re) = page.pattern {
                        find::highlight(&mut job, re)
                    }
                    let r = ui.add(Label::new(job).wrap().selectable(true));
                    if hit && scroll {
                        r.scroll_to_me(Some(Align::Center))
                    }
                    page.layout.measure(line_no, r.rect.height());
                }
            });
        } else {
            if doc.paragraphs.is_empty() {
                ui.weak("No rendered text. Select Source to see the Markdown.");
            }
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = self.prefs.gap;
                page.document(ui, &doc);
            });
        }
        let (visible, next, toggle) = (page.visible, page.next, page.toggle);
        self.reader.visible_heading = visible.or_else(|| n.info.headings.first().copied());
        self.reader.layout = layout;
        self.reader.doc = Some(doc);
        if let Some(offset) = toggle {
            self.toggle_read_task(i, offset);
            ui.ctx().request_repaint();
        }
        next
    }
    pub(super) fn reading_tools(&mut self, ui: &mut Ui, i: usize) {
        let path = self.g.nodes[i].path.clone();
        let mut presentation = self.ws.presentation.remove(&path).unwrap_or_default();
        let mut custom = presentation.custom.is_some();
        let g = self.g.clone();
        let info = &g.nodes[i].info;
        ui_menu_button_open_close(
            ui,
            Some(Icon::Book),
            "Reading tools",
            ButtonVariant::Ghost,
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_width(272.);
                ui_menu_section(ui, "READING MODE");
                ui_menu_toggle_icon(
                    ui,
                    Some(Icon::Book),
                    "Separate note typography",
                    &mut custom,
                );
                ui_menu_toggle_icon(
                    ui,
                    Some(Icon::Layers),
                    "Heading minimap",
                    &mut presentation.map,
                );
                ui_menu_toggle_icon(
                    ui,
                    Some(Icon::Eye),
                    "Typewriter focus",
                    &mut presentation.typewriter,
                );
                ui_menu_separator(ui);
                ui_menu_section(ui, "ACTIONS");
                if ui_menu_item(ui, Some(Icon::Copy), "Copy Markdown", "", false, true).clicked() {
                    ui.ctx().copy_text(info.source.to_string());
                    ui.close();
                }
                if ui_menu_item(
                    ui,
                    Some(Icon::Link),
                    "Copy wikilink reference",
                    "",
                    false,
                    true,
                )
                .clicked()
                {
                    ui.ctx()
                        .copy_text(format!("[[{}]]", path.trim_end_matches(".md")));
                    ui.close();
                }
                let mut annotation = collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    ui.make_persistent_id(("annotation", &path)),
                    false,
                );
                if ui_menu_item(
                    ui,
                    Some(if annotation.is_open() {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    }),
                    "Personal annotation",
                    "",
                    false,
                    true,
                )
                .clicked()
                {
                    annotation.toggle(ui);
                }
                annotation.show_body_unindented(ui, |ui| {
                    ui.small("Private to this space. Stored outside Markdown.");
                    let note = self.ws.annotations.entry(path.clone()).or_default();
                    let id = ui.make_persistent_id(("annotation-text", &path));
                    let focus = ui
                        .ctx()
                        .animate_bool(id.with("focus"), ui.memory(|m| m.has_focus(id)));
                    squircle_panel(
                        ui,
                        tokens().input,
                        Stroke::new(1_f32, tokens().border.lerp_to_gamma(tokens().accent, focus)),
                        radius_sm(),
                        Margin::same(8),
                        |ui| {
                            ui.add(
                                TextEdit::multiline(note)
                                    .id(id)
                                    .frame(false)
                                    .hint_text("Add a private note…")
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(3)
                                    .char_limit(4096),
                            )
                        },
                    );
                    if note.is_empty() {
                        self.ws.annotations.remove(&path);
                    }
                });
                if self.enabled(Contribution::Words) || info.modified != 0 || !info.tags.is_empty()
                {
                    ui_menu_separator(ui);
                    squircle_panel(
                        ui,
                        tokens().panel,
                        Stroke::NONE,
                        radius_sm(),
                        Margin::same(8),
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 6.;
                            if self.enabled(Contribution::Words) {
                                ui.label(
                                    RichText::new(format!(
                                        "{} min read  ·  {} words",
                                        info.words.div_ceil(self.reading_speed()).max(1),
                                        info.words
                                    ))
                                    .size(12.5)
                                    .color(tokens().secondary),
                                );
                            }
                            if info.modified != 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "Updated {}",
                                        collections::date(info.modified)
                                    ))
                                    .size(12.)
                                    .color(tokens().muted),
                                );
                            }
                            if !info.tags.is_empty() {
                                ScrollArea::vertical().max_height(112.).show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6., 4.);
                                        for tag in &info.tags {
                                            badge(ui, tag, tokens().lavender);
                                        }
                                    });
                                });
                            }
                        },
                    );
                }
                ui_menu_separator(ui);
                if ui_menu_item(ui, Some(Icon::Eye), "Focus mode", "Esc", false, true).clicked() {
                    self.zen = true;
                    ui.close();
                }
                if ui_menu_item(
                    ui,
                    Some(Icon::Close),
                    "Clear highlight",
                    "",
                    false,
                    self.reader.mark.is_some() || self.reader.find_open,
                )
                .clicked()
                {
                    self.reader.mark = None;
                    self.reader.close_find();
                    ui.close();
                }
            },
        );
        if custom {
            presentation
                .custom
                .get_or_insert_with(|| self.prefs.clone());
        } else {
            presentation.custom = None;
        }
        if custom || presentation.map || presentation.typewriter {
            self.ws.presentation.insert(path, presentation);
        }
    }

    pub(super) fn note_prefs(&self, path: &str) -> &Preferences {
        self.ws
            .presentation
            .get(path)
            .and_then(|item| item.custom.as_ref())
            .unwrap_or(&self.prefs)
    }

    pub(super) fn full_note(&mut self, ui: &mut Ui, i: usize) {
        let path = self.g.nodes[i].path.clone();
        let mut presentation = self.ws.presentation.remove(&path).unwrap_or_default();
        let original = presentation
            .custom
            .take()
            .map(|custom| std::mem::replace(&mut self.prefs, custom));
        let custom = original.is_some();
        let g = Arc::clone(&self.g);
        let info = &g.nodes[i].info;
        ui.horizontal_wrapped(|ui| {
            if presentation.typewriter {
                for (name, forward) in [("Previous paragraph", false), ("Next paragraph", true)] {
                    if ui_chip_button(ui, name, false).clicked() {
                        let current = self
                            .reader
                            .mark
                            .or(self.reader.visible_heading)
                            .unwrap_or(0);
                        let mut starts = info.lines.iter().copied().filter(|&p| {
                            info.source.get(p..).is_some_and(|s| !s.starts_with('\n'))
                        });
                        let target = if forward {
                            starts.find(|&p| p > current)
                        } else {
                            starts.rev().find(|&p| p < current)
                        };
                        if let Some(p) = target {
                            self.reader.mark = Some(p);
                            self.reader.scroll = true;
                            self.reader.restore = false;
                        }
                    }
                }
            }
            self.contributions_ui(ui, extensions::Slot::Reader);
        });
        if presentation.map && !info.headings.is_empty() {
            let (r, p) = ui.allocate_painter(vec2(ui.available_width(), 16.), Sense::click());
            for &pos in info.headings.iter().take(1024) {
                let x =
                    r.rect.left() + r.rect.width() * pos as f32 / info.source.len().max(1) as f32;
                p.vline(
                    x,
                    r.rect.y_range(),
                    Stroke::new(
                        2_f32,
                        if Some(pos) == self.reader.visible_heading {
                            tokens().accent
                        } else {
                            tokens().muted
                        },
                    ),
                );
            }
            if let Some(pos) = r.interact_pointer_pos().filter(|_| r.clicked()) {
                let offset = ((pos.x - r.rect.left()) / r.rect.width().max(1.)
                    * info.source.len() as f32) as usize;
                self.reader.mark = info
                    .headings
                    .iter()
                    .min_by_key(|v| v.abs_diff(offset))
                    .copied();
                self.reader.scroll = true;
                self.reader.restore = false;
            }
        }
        self.read_page(ui, i, presentation.typewriter);
        if custom {
            presentation.custom = Some(self.prefs.clone());
        }
        if let Some(global) = original {
            self.prefs = global
        }
        if custom || presentation.map || presentation.typewriter {
            self.ws.presentation.insert(path, presentation);
        }
    }
    fn read_page(&mut self, ui: &mut Ui, i: usize, typewriter: bool) {
        let g = self.g.clone();
        let n = &g.nodes[i];
        if self.reader.find_open {
            ui.add_space(4.);
        }
        let finding = self.reader.find_open;
        if let Some(pos) = self
            .reader
            .find
            .ui(ui, &mut self.reader.find_open, &n.info.source)
        {
            self.reader.mark = Some(pos);
            self.reader.scroll = true;
            self.reader.restore = false;
        }
        if finding && (!self.reader.find_open || self.reader.find.pattern.is_none()) {
            self.reader.clear_source_match();
        }
        if self.reader.offset > 90. {
            if let Some(line) = self
                .reader
                .visible_heading
                .and_then(|pos| n.info.source.get(pos..))
                .and_then(|s| s.lines().next())
            {
                ui.add(
                    Label::new(
                        RichText::new(format!(
                            "{}   /   {}",
                            n.title,
                            line.trim_start_matches('#').trim()
                        ))
                        .color(tokens().muted)
                        .size(12.),
                    )
                    .truncate(),
                );
            }
        }
        let temporary = self.reader.source_match;
        let mut area =
            ScrollArea::vertical().id_salt(("full", &n.path, self.reader.showing_source()));
        if std::mem::take(&mut self.reader.restore) {
            area = area.vertical_scroll_offset(self.reader.offset)
        }
        let mut next = None;
        let out = area.show(ui, |ui| {
            let available = ui.available_width();
            let width = self.prefs.manuscript_width(available);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(((available - width) * 0.5).max(0.));
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 8.;
                    ui.add_space(if ui.available_height() < 340. {
                        12.
                    } else {
                        24.
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        let prior = self
                            .ws
                            .current()
                            .back
                            .last()
                            .and_then(|p| g.path_id(&p.path));
                        let origin = prior
                            .filter(|&j| j != i && n.incoming.contains(&j))
                            .or_else(|| n.incoming.iter().copied().find(|&j| j != i));
                        let space = (ui.available_width() - 112.).max(30.);
                        ui.allocate_ui_with_layout(
                            vec2(space, 24.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                if let Some(j) = origin {
                                    let title = &g.nodes[j].title;
                                    let link = ui
                                        .add(
                                            Label::new(
                                                RichText::new(format!("Linked from  {title}"))
                                                    .font(medium(13.))
                                                    .color(tokens().lavender),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text(&g.nodes[j].path);
                                    if link.clicked() || link.middle_clicked() {
                                        let mode = if link.middle_clicked() {
                                            1
                                        } else {
                                            commands::open_mode(ui.ctx())
                                        };
                                        let offset = g
                                            .occurrences
                                            .get(&(j, i))
                                            .and_then(|v| v.first())
                                            .copied();
                                        next = Some((j, offset, mode));
                                    }
                                } else {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&n.domain)
                                                .font(medium(13.))
                                                .color(tokens().secondary),
                                        )
                                        .truncate(),
                                    );
                                }
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui_menu_button_open_close(
                                ui,
                                None,
                                "Aa",
                                ButtonVariant::Ghost,
                                PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_width(256.);
                                    self.prefs.ui(ui)
                                },
                            )
                            .on_hover_text("Reading preferences");
                            if icon_button(ui, Icon::Search, &self.ws.keys.hint(Action::Find))
                                .clicked()
                            {
                                if self.reader.find_open {
                                    self.reader.close_find();
                                } else {
                                    self.reader.find_open = true;
                                }
                            }
                            let (icon, tip) = if self.reader.source || self.reader.source_match {
                                (Icon::Eye, "Read formatted note")
                            } else {
                                (Icon::Code, "View Markdown source")
                            };
                            if icon_button(ui, icon, tip).clicked() {
                                self.reader.toggle_source();
                            }
                        });
                    });
                    let body = self.prefs.size;
                    let display = (body * 2.25 * self.prefs.heading_scale)
                        .min((width * 0.095).max(body * 1.625));
                    let face = semibold(display);
                    let tracking = (-0.018 * face.size).clamp(-0.8, -0.2);
                    ui.add(
                        Label::new(
                            RichText::new(&n.title)
                                .font(face)
                                .extra_letter_spacing(tracking)
                                .color(tokens().text),
                        )
                        .wrap()
                        .selectable(true),
                    );
                    ui.add_space((body * 0.75).clamp(8.0, 20.0));
                    if typewriter {
                        ui.add_space(ui.clip_rect().height() * 0.42);
                    }
                    next = self.draw_note(ui, i).or(next);
                    ui.add_space(if typewriter {
                        ui.clip_rect().height() * 0.5
                    } else {
                        60.
                    });
                });
            });
        });
        // A source-only match must never replace the formatted reading position.
        if !temporary && !self.reader.source_match {
            self.reader.offset = out.state.offset.y;
        }
        if !temporary
            && !self.reader.showing_source()
            && !self.drawing_other
            && self.ws.positions.get(&n.path).copied().unwrap_or_default() != self.reader.offset
        {
            self.ws.positions.insert(n.path.clone(), self.reader.offset);
        }
        if self.enabled(Contribution::Progress) {
            let travel = out.content_size.y - out.inner_rect.height();
            let progress = if travel > 0. {
                (out.state.offset.y / travel).clamp(0., 1.)
            } else {
                1.
            };
            let start = out.inner_rect.left_top();
            ui.painter().line_segment(
                [start, start + vec2(out.inner_rect.width() * progress, 0.)],
                Stroke::new(2_f32, tokens().accent),
            );
        }
        if let Some((id, offset, mode)) = next {
            self.open_note(id, offset, mode)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{File, Info};
    #[test]
    fn manuscript_caps_only_when_requested_and_stays_inside_the_pane() {
        let mut p = Preferences {
            width: 620.0,
            ..Default::default()
        };
        assert_eq!(p.manuscript_width(1440.0), 620.0);
        assert!((p.manuscript_width(640.0) - 569.6).abs() < 0.01);
        assert_eq!(p.manuscript_width(320.0), 272.0);
        p.full = true;
        assert_eq!(p.manuscript_width(1440.0), 1344.0);
        for pane in [0.0, 24.0, 80.0, 320.0, 1440.0] {
            assert!((0.0..=pane).contains(&p.manuscript_width(pane)));
        }
        assert_eq!(p.width, 620.0);
    }

    #[test]
    fn full_text_aliases_markdown_and_inert_destinations() {
        let files = ["A.md", "B.md", "Some Note.md"]
            .into_iter()
            .map(|p| {
                let refs = if p == "A.md" {
                    crate::parse::scan("[[B]] [read](Some%20Note.md)").1
                } else {
                    vec![]
                };
                (
                    p.to_owned(),
                    File {
                        stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                        data: Some((Info::default(), refs)),
                    },
                )
            })
            .collect();
        let g = Graph::build(&files);
        let raw=format!("---\ntags: [x]\n---\n# A\n\n> [!tldr] Summary\n\n{}\n\né [[B#part|alias]] [read](Some%20Note.md) [outside](https://example.org) [uri](obsidian:open) `[[B]]` [[Missing]]","z".repeat(5000));
        let doc = Document::parse(0, raw.clone(), &g);
        assert!(doc.anchor(raw.find("tags:").unwrap()).is_none());
        let a = doc.anchor(raw.find("[[B").unwrap()).unwrap();
        let b = doc.anchor(raw.find("[read]").unwrap()).unwrap();
        assert_eq!(a, (doc.paragraphs.len() - 1, 2));
        assert_eq!(b, (doc.paragraphs.len() - 1, 8));
        assert_eq!(doc.raw, raw);
        assert_eq!(doc.paragraphs[0].job.text, "Summary");
        let last = doc.paragraphs.last().unwrap();
        assert_eq!(last.links, vec![(2..7, 1), (8..12, 2)]);
        assert!(last.job.text.contains("[[B]]"));
    }
}

#[cfg(test)]
mod rich_tests {
    use super::*;
    fn graph(a: &str, b: &str) -> Graph {
        let files = [("A.md", a), ("B.md", b)]
            .into_iter()
            .map(|(name, raw)| {
                (
                    name.into(),
                    crate::parse::File {
                        stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(raw)),
                    },
                )
            })
            .collect();
        Graph::build(&files)
    }
    #[test]
    fn qualified_heading_and_standalone_marker() {
        let text = "# Win\n## Install\nA\n# Linux\n## Install\nB\n\n^id";
        let g = graph("", text);
        assert_eq!(
            section(&g, 1, "Linux#Install").unwrap().start,
            text.rfind("## Install").unwrap()
        );
        assert!(section(&g, 1, "Missing#Install").is_none());
        assert!(text[section(&g, 1, "^id").unwrap()].ends_with("B"));
        let raw = "[go](A%23B.md) [[A]]";
        let files = [("Root.md", raw), ("A.md", ""), ("A#B.md", "")]
            .into_iter()
            .map(|(k, v)| {
                (
                    k.into(),
                    crate::parse::File {
                        stamp: (std::time::UNIX_EPOCH, 0),
                        data: Some(crate::parse::scan(v)),
                    },
                )
            })
            .collect();
        let g = Graph::build(&files);
        let doc = Document::parse(g.path_id("Root.md").unwrap(), raw.into(), &g);
        assert_eq!(doc.paragraphs[0].links[0].1, g.path_id("a#b.MD").unwrap());
    }
    #[test]
    fn document_cache_reuses_immutable_notes_and_invalidates_on_reload() {
        let first = Arc::new(graph("v1", ""));
        let mut cache = Documents::new(&first);
        let page = cache.get(&first, 0);
        assert!(Arc::ptr_eq(&page, &cache.get(&first, 0)));
        let second = Arc::new(graph("v2", ""));
        assert_eq!(cache.get(&second, 0).raw, "v2");
    }
    #[test]
    fn missing_references_are_distinct_from_external_links() {
        let raw = "[[B]] [[Missing]] [external](https://example.org)";
        let g = graph(raw, "");
        let doc = Document::parse(0, raw.into(), &g);
        let line = &doc.paragraphs[0];
        assert_eq!(g.missing, 1);
        assert_eq!(line.links, vec![(0..1, 1)]);
        let missing = line
            .job
            .sections
            .iter()
            .find(|s| s.format.color == tokens().error)
            .unwrap();
        assert_eq!(&line.job.text[missing.byte_range.clone()], "Missing");
    }
    #[test]
    fn reading_tools_stay_open_for_per_note_changes() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g = Arc::new(graph("# A\n\n#optics", ""));
        let mut frame = |events| {
            ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(740., 720.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| app.reading_tools(ui, 0));
                    });
                },
            )
        };
        for label in ["Reading tools", "Heading minimap", "Typewriter focus"] {
            let output = frame(vec![]);
            let pos = output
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
                frame(vec![
                    eframe::egui::Event::PointerMoved(pos),
                    eframe::egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
        }
        let presentation = &app.ws.presentation[&app.g.nodes[0].path];
        assert!(presentation.map && presentation.typewriter);
        assert!(!app.ws.presentation.contains_key(&app.g.nodes[1].path));
    }

    #[test]
    fn table_keeps_column_alignment_and_following_paragraph_gap() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.g=Arc::new(graph("| Left | Center | Right |\n|:---|:---:|---:|\n| a | b | c |\n\nFirst paragraph\n\nSecond paragraph",""));
        app.open_note(0, None, 0);
        app.prefs.gap = 32.;
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 600.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.read_note(ui, 0));
            },
        );
        let rect = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        assert!(rect("1 row").bottom() < rect("Left").top());
        assert!(rect("Left").left() < 60.);
        assert!((rect("Center").center().x - 385.).abs() < 30.);
        assert!(rect("Right").right() > 720.);
        assert!(
            (rect("Second paragraph").top() - rect("First paragraph").bottom() - app.prefs.gap)
                .abs()
                < 2.
        );
    }
    #[test]
    fn reader_preserves_height_when_culling_and_reflows_on_resize() {
        let ctx = Context::default();
        let mut app = App::new(PathBuf::from("tests/fixtures/reflow"), &ctx);
        let text="# A\n\n## A section\n\n> [!tip] Read\n> Linked [[B]]\n\n|Column|Value|\n|--|--|\n|A|12|\n\n```luau\nlocal a = game:GetService(\"Players\")\n```\n\nA long sentence to measure when the reader changes width.\n\n".repeat(20);
        app.g = Arc::new(graph(&text, ""));
        app.open_note(0, None, 0);
        let mut frame = |width| {
            let mut height = 0.;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 420.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        height = ScrollArea::vertical()
                            .show(ui, |ui| app.read_note(ui, 0))
                            .content_size
                            .y;
                    });
                },
            );
            height
        };
        let wide = frame(800.);
        assert!((frame(800.) - wide).abs() < 2.);
        let narrow = frame(320.);
        assert!(narrow > wide);
        assert!((frame(320.) - narrow).abs() < 2.);
    }
    #[test]
    fn aligned_tables_keep_escaped_pipes_links_and_code() {
        let a = "| Left | Right |\n|:--|--:|\n| a\\|b | [[B]] and \x60x\x60 |\n";
        let g = graph(a, "");
        let doc = Document::parse(0, a.into(), &g);
        let Block::Table { align, rows } = &doc.paragraphs[0].kind else {
            panic!("not a table")
        };
        assert_eq!(
            align,
            &[
                pulldown_cmark::Alignment::Left,
                pulldown_cmark::Alignment::Right
            ]
        );
        assert_eq!(rows[1][0].job.text, "a|b");
        assert_eq!(rows[1][1].links[0].1, 1);
        assert_eq!(rows[1][1].job.text, "B and x");
    }
    #[test]
    fn table_embeds_keep_surrounding_text_and_links() {
        let a = "|Example|\n|---|\n|before ![[B]] after [[B]]|";
        let g = graph(a, "child");
        let doc = Document::parse(0, a.into(), &g);
        let Block::Table { rows, .. } = &doc.paragraphs[0].kind else {
            panic!()
        };
        let Block::Cell(parts) = &rows[1][0].kind else {
            panic!()
        };
        assert_eq!(parts[0].job.text.trim(), "before");
        assert!(matches!(parts[1].kind, Block::Embed { .. }));
        assert_eq!(parts[2].job.text.trim(), "after B");
        assert_eq!(parts[2].links[0].1, 1);
    }
    #[test]
    fn callout_retains_nested_body_and_fold_state() {
        let a =
            "> [!warning]- Orin conflict\n> See [[B]]\n>\n> > [!custom]+ Details\n> > message\n";
        let g = graph(a, "");
        let doc = Document::parse(0, a.into(), &g);
        let Block::Quote { kind, fold, body } = &doc.paragraphs[0].kind else {
            panic!("not a callout")
        };
        assert_eq!(kind, "warning");
        assert_eq!(*fold, Some(false));
        assert_eq!(doc.paragraphs[0].job.text, "Orin conflict");
        assert_eq!(body[0].links[0].1, 1);
        assert!(matches!(&body[1].kind,Block::Quote{kind,fold:Some(true),..} if kind=="custom"));
    }
    #[test]
    fn heading_block_and_recursive_embeds() {
        let a = "![[B#Résumé]]\n\n[[B#^anchor|block]]";
        let b = "## Résumé\n\nOne ^anchor\n\n![[A]]\n\n## Other\nHi";
        let g = graph(a, b);
        let section_b = section(&g, 1, "résumé").unwrap();
        assert_eq!(&b[section_b], "## Résumé\n\nOne ^anchor\n\n![[A]]\n\n");
        assert_eq!(&b[section(&g, 1, "^anchor").unwrap()], "One ^anchor");
        let doc = Document::parse(0, a.into(), &g);
        let Block::Embed {
            content: Some(child),
            ..
        } = &doc.paragraphs[0].kind
        else {
            panic!("not an embedded section")
        };
        assert!(matches!(
            child.paragraphs.last().unwrap().kind,
            Block::Embed { content: None, .. }
        ));
        assert_eq!(doc.paragraphs.last().unwrap().fragments[0], b.find("One"));
    }
}

#[test]
fn leaving_source_only_match_restores_reading_mode() {
    let mut reader = Reader {
        source_match: true,
        find_open: true,
        mark: Some(4),
        offset: 147.,
        ..Default::default()
    };
    reader.close_find();
    assert!(!reader.showing_source() && reader.restore);
    assert_eq!(reader.offset, 147.);
    assert_eq!(reader.mark, None);
    reader.toggle_source();
    reader.close_find();
    assert!(reader.showing_source());
}
