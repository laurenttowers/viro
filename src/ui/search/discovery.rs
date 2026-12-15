use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::{HashMap, HashSet};

pub(crate) fn properties(source: &str) -> Vec<(String, String)> {
    property_rows(source)
        .into_iter()
        .map(|(key, value, _)| (key, value))
        .collect()
}
/// Display rows of the frontmatter. The third item is the byte offset of the
/// row's line when it is a top-level `key:` line, the identity editors use;
/// indented keys are shown as rows of their own but carry no identity.
pub(crate) fn property_rows(source: &str) -> Vec<(String, String, Option<usize>)> {
    let Some((front, _)) = frontmatter(source) else {
        return vec![];
    };
    let mut at = front.as_ptr() as usize - source.as_ptr() as usize;
    let mut props: Vec<(String, String, Option<usize>)> = Vec::new();
    for raw in front.split_inclusive('\n') {
        let start = at;
        at += raw.len();
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        if let Some(item) = text.strip_prefix("- ") {
            if let Some((_, value, _)) = props.last_mut() {
                if !value.is_empty() {
                    value.push_str(", ");
                }
                value.push_str(item.trim().trim_matches(['\'', '"']));
            }
        } else if let Some((name, value)) = text.split_once(':') {
            let top = !line.starts_with(char::is_whitespace);
            props.push((
                name.trim().trim_matches(['\'', '"']).into(),
                value.trim().trim_matches(['\'', '"']).into(),
                top.then_some(start),
            ))
        }
    }
    props
}
pub(crate) fn aliases(source: &str) -> Vec<String> {
    properties(source)
        .into_iter()
        .filter(|(k, _)| matches!(k.to_lowercase().as_str(), "aliases" | "alias"))
        .flat_map(|(_, value)| {
            value
                .trim_matches(['[', ']'])
                .split(',')
                .map(|s| s.trim().trim_matches(['\'', '"']).to_string())
                .collect::<Vec<_>>()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn names(n: &Node) -> impl Iterator<Item = String> {
    std::iter::once(n.title.clone())
        .chain(aliases(&n.info.source))
        .map(|s| s.trim().to_lowercase())
        .filter(|s| {
            s.chars().filter(|c| c.is_alphanumeric()).count() >= 4
                && !matches!(
                    s.as_str(),
                    "index"
                        | "readme"
                        | "home"
                        | "notes"
                        | "about"
                        | "intro"
                        | "overview"
                        | "summary"
                        | "todo"
                        | "data"
                        | "links"
                        | "example"
                        | "main"
                        | "test"
                        | "introduction"
                )
        })
}
fn prose(src: &str, mut visit: impl FnMut(usize, &str) -> bool) -> bool {
    let body = frontmatter(src).map_or(src, |(_, b)| b);
    let base = src.len() - body.len();
    let mut excluded = 0usize;
    // Range-aware Markdown parsing excludes aliases, links and all code, even
    // multiline spans and indented blocks. Preserve original byte offsets.
    for (event, range) in
        Parser::new_ext(body, Options::ENABLE_WIKILINKS | Options::ENABLE_TABLES).into_offset_iter()
    {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => excluded += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => {
                excluded = excluded.saturating_sub(1)
            }
            Event::Text(_) if excluded == 0 && visit(base + range.start, &body[range]) => {
                return true
            }
            _ => {}
        }
    }
    false
}
fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
fn prose_offsets(src: &str, re: &regex::Regex) -> Vec<usize> {
    let mut offsets = Vec::new();
    prose(src, |base, slice| {
        for m in re.find_iter(slice) {
            let start = base + m.start();
            let end = base + m.end();
            if !src[..start].chars().next_back().is_some_and(word)
                && !src[end..].chars().next().is_some_and(word)
            {
                offsets.push(start);
            }
        }
        false
    });
    offsets
}

// The dashboard only needs one witness per source. Index unique titles and
// aliases by first word so each document is parsed at most once per snapshot.
fn potential_sources(g: &Graph, cancel: &AtomicBool) -> Vec<usize> {
    let mut owners = HashMap::new();
    for (id, n) in g.nodes[..g.notes].iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        for name in names(n) {
            let owner = owners.entry(name).or_insert(Some(id));
            if *owner != Some(id) {
                *owner = None;
            }
        }
    }
    let mut dictionary: HashMap<&str, Vec<(&str, usize)>> = HashMap::new();
    for (name, owner) in &owners {
        if let Some(id) = owner {
            let first = name.split(|c| !word(c)).next().unwrap_or_default();
            if !first.is_empty() {
                dictionary.entry(first).or_default().push((name, *id));
            }
        }
    }
    g.nodes[..g.notes]
        .par_iter()
        .enumerate()
        .filter_map(|(id, n)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let src = &n.info.source;
            prose(src, |base, slice| {
                let folded = slice.to_lowercase();
                let mut shift = 0;
                for segment in folded.split_inclusive(|c| !word(c)) {
                    let first = segment.trim_end_matches(|c| !word(c));
                    let rest = &folded[shift..];
                    let boundary = shift > 0 || !src[..base].chars().next_back().is_some_and(word);
                    if !first.is_empty()
                        && boundary
                        && dictionary.get(first).is_some_and(|candidates| {
                            candidates.iter().any(|&(name, owner)| {
                                owner != id
                                    && rest.strip_prefix(name).is_some_and(|tail| {
                                        let next = tail
                                            .chars()
                                            .next()
                                            .or_else(|| src[base + slice.len()..].chars().next());
                                        !next.is_some_and(word)
                                    })
                            })
                        })
                    {
                        return true;
                    }
                    shift += segment.len();
                }
                false
            })
            .then_some(id)
        })
        .collect()
}
fn mentions(g: &Graph, id: usize, cancel: &AtomicBool) -> Vec<Suggestion> {
    let mut targets: HashSet<_> = names(&g.nodes[id]).collect();
    // A duplicate title cannot disambiguate the intended destination. A
    // unique alias can still be used even for one of many INDEX files.
    for (j, n) in g.nodes[..g.notes].iter().enumerate() {
        if id != j {
            for name in names(n) {
                targets.remove(&name);
            }
        }
        if targets.is_empty() || cancel.load(Ordering::Relaxed) {
            return vec![];
        }
    }
    let mut patterns = targets
        .into_iter()
        .map(|s| regex::escape(&s))
        .collect::<Vec<_>>();
    patterns.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
    let Ok(re) = regex::RegexBuilder::new(&patterns.join("|"))
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
    else {
        return vec![];
    };
    let mut rows: Vec<_> = g.nodes[..g.notes]
        .par_iter()
        .enumerate()
        .filter(|(j, n)| *j != id && !cancel.load(Ordering::Relaxed) && re.is_match(&n.info.source))
        .flat_map_iter(|(j, n)| {
            prose_offsets(&n.info.source, &re)
                .into_iter()
                .map(move |pos| Suggestion {
                    id: j,
                    position: Some(pos),
                    reason: excerpt(&n.info.source, pos, 190),
                    weight: 0,
                })
        })
        .collect();
    rows.sort_unstable_by_key(|s| (s.id, s.position));
    rows
}

fn keywords(s: &str) -> HashSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 4)
        .take(128)
        .map(str::to_lowercase)
        .filter(|s| {
            !matches!(
                s.as_str(),
                "that"
                    | "this"
                    | "with"
                    | "from"
                    | "what"
                    | "will"
                    | "your"
                    | "when"
                    | "have"
                    | "more"
                    | "into"
                    | "than"
                    | "should"
                    | "about"
                    | "which"
                    | "also"
                    | "tldr"
                    | "orin"
            )
        })
        .collect()
}
fn related(g: &Graph, id: usize, cancel: &AtomicBool) -> Vec<Suggestion> {
    let n = &g.nodes[id];
    let title = keywords(&n.title);
    let text = keywords(&n.info.preview);
    let outgoing: HashSet<_> = n
        .outgoing
        .iter()
        .copied()
        .filter(|&i| i < g.notes)
        .collect();
    let incoming: HashSet<_> = n.incoming.iter().copied().collect();
    let mut rows: Vec<_> = g.nodes[..g.notes]
        .par_iter()
        .enumerate()
        .filter(|(j, _)| *j != id && !cancel.load(Ordering::Relaxed))
        .filter_map(|(j, o)| {
            let mut weight = 0;
            let mut reasons = vec![];
            if outgoing.contains(&j) || incoming.contains(&j) {
                weight += 25;
                reasons.push("Direct link".to_string());
            }
            for (common, other, label, factor) in [
                (&outgoing, &o.outgoing, "Both reference", 8),
                (&incoming, &o.incoming, "Both cited by", 4),
            ] {
                let shared: Vec<_> = other
                    .iter()
                    .filter(|i| common.contains(i))
                    .map(|&i| g.nodes[i].title.as_str())
                    .collect();
                if !shared.is_empty() {
                    weight += shared.len().min(10) * factor;
                    reasons.push(format!(
                        "{label} {}",
                        shared[..shared.len().min(3)].join(", ")
                    ));
                }
            }
            let tags: Vec<_> = n
                .info
                .tags
                .iter()
                .filter(|s| o.info.tags.contains(s))
                .take(3)
                .map(|s| format!("#{s}"))
                .collect();
            if !tags.is_empty() {
                weight += tags.len() * 4;
                reasons.push(tags.join(" "));
            }
            if n.path.rsplit_once('/').map(|v| v.0) == o.path.rsplit_once('/').map(|v| v.0) {
                weight += 2;
                reasons.push("Same folder".into());
            }
            for (a, b, why, factor) in [
                (&title, keywords(&o.title), "Title", 12),
                (&text, keywords(&o.info.preview), "Summary", 3),
            ] {
                let mut common: Vec<_> = a.intersection(&b).collect();
                common.sort_unstable();
                if common.len() >= if factor == 3 { 2 } else { 1 } {
                    weight += factor * common.len().min(8);
                    reasons.push(format!(
                        "{why} shares {}",
                        common
                            .into_iter()
                            .take(3)
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            (weight > 2).then(|| Suggestion {
                id: j,
                position: None,
                reason: reasons.join(" · "),
                weight,
            })
        })
        .collect();
    rows.sort_unstable_by_key(|row| (std::cmp::Reverse(row.weight), row.id));
    rows.truncate(30);
    rows
}

struct Suggestion {
    id: usize,
    position: Option<usize>,
    reason: String,
    weight: usize,
}
#[derive(Default)]
pub(crate) struct Discovery {
    health_graph: Weak<Graph>,
    potential: Option<Vec<usize>>,
    health_job: Option<Job<Vec<usize>>>,
    graph: std::sync::Weak<Graph>,
    key: Option<(usize, bool)>,
    job: Option<Job<Vec<Suggestion>>>,
    rows: Vec<Suggestion>,
}
impl App {
    pub(crate) fn potential_links(&mut self, ui: &mut Ui) -> Option<Vec<usize>> {
        let panel = &mut self.discovery;
        if !panel.health_graph.ptr_eq(&Arc::downgrade(&self.g)) {
            let g = self.g.clone();
            panel.health_graph = Arc::downgrade(&g);
            panel.potential = None;
            panel.health_job = Some(Job::new(move |cancel| potential_sources(&g, cancel)));
        }
        if let Some(job) = &panel.health_job {
            if let Some(ids) = job.poll(ui.ctx()) {
                panel.potential = Some(ids);
                panel.health_job = None;
            } else {
                ui.spinner();
            }
        }
        panel.potential.clone()
    }
    pub(crate) fn mentions(&mut self, ui: &mut Ui, i: usize) {
        self.suggestions(ui, i, true);
    }
    pub(crate) fn related(&mut self, ui: &mut Ui, i: usize) {
        self.suggestions(ui, i, false);
    }
    fn suggestions(&mut self, ui: &mut Ui, i: usize, unlinked: bool) {
        if i >= self.g.notes {
            return;
        }
        let panel = &mut self.discovery;
        if panel.key != Some((i, unlinked)) || !panel.graph.ptr_eq(&Arc::downgrade(&self.g)) {
            let g = self.g.clone();
            panel.graph = Arc::downgrade(&g);
            panel.key = Some((i, unlinked));
            panel.rows.clear();
            panel.job = Some(Job::new(move |cancel| {
                if unlinked {
                    mentions(&g, i, cancel)
                } else {
                    related(&g, i, cancel)
                }
            }));
        }
        if let Some(job) = &panel.job {
            if let Some(rows) = job.poll(ui.ctx()) {
                panel.rows = rows;
                panel.job = None;
            } else {
                ui.spinner();
                return;
            }
        }
        ui.weak(if unlinked {
            "Possible mentions · excludes ambiguous titles and links"
        } else {
            "Ranked locally · suggestions only"
        });
        if self.discovery.rows.is_empty() {
            ui.label("No suggestions found.");
            return;
        }
        let mut go = None;
        ScrollArea::vertical()
            .id_salt(("discovery", i, unlinked))
            .show_rows(ui, 94., self.discovery.rows.len(), |ui, range| {
                for row in &self.discovery.rows[range] {
                    let n = &self.g.nodes[row.id];
                    let (rect, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 94.), Sense::click());
                    if res.hovered() {
                        ui.painter().rect_filled(rect, 3., tokens().hover);
                    }
                    draw(ui, rect, 3., &n.title, tokens().text, 14., 1);
                    draw(ui, rect, 24., &n.path, tokens().muted, 11.5, 1);
                    draw(ui, rect, 43., &row.reason, Color32::LIGHT_GRAY, 12.5, 3);
                    if res.on_hover_ui(|ui| self.preview(ui, row.id)).clicked() {
                        go = Some((row.id, row.position));
                    }
                }
            });
        if let Some((id, pos)) = go {
            self.open_note(id, pos, mode(ui.ctx()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_code_metadata_and_partial_words_are_excluded() {
        let s="---\naliases:\n - Pivot arm\n - Motor6D\n---\n`Motor6D` [[Motor6D]] [Motor6D](here.md) Motor6Door\n~~~\nMotor6D\n~~~\nÉlan motor6d.";
        assert_eq!(aliases(s), ["Pivot arm", "Motor6D"]);
        let re = regex::Regex::new("(?i)motor6d").unwrap();
        assert_eq!(prose_offsets(s, &re), [s.rfind("motor6d").unwrap()]);
    }
    #[test]
    fn duplicate_titles_use_only_unique_aliases() {
        let g = super::super::tests::fixture(&[
            ("A/Pivot.md", "---\naliases: [Motor6D]\n---\n[[Reader]]"),
            ("B/Pivot.md", "[[Reader]]"),
            ("Reader.md", "Pivot and Motor6D"),
        ]);
        let cancel = AtomicBool::new(false);
        let found = mentions(&g, 0, &cancel);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].position, Some(10));
        assert_eq!(potential_sources(&g, &cancel), [2]);
        let similar = related(&g, 0, &cancel);
        assert!(similar
            .iter()
            .any(|s| s.id == 1 && s.reason.contains("Both reference Reader")));
    }
}
