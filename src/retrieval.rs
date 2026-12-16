//! Read-only retrieval over Viro's LF-normalized parser snapshots.
//! Never interpret a tool argument as a filesystem path.
use crate::{
    graph::{Graph, Kind, Node},
    parse::frontmatter,
    semantic,
};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    time::{Duration, Instant},
};

type Reply = Result<Value, Value>;
fn num(a: &Value, k: &str, d: usize) -> usize {
    a[k].as_u64().map_or(d, |n| n as usize)
}
fn flag(a: &Value, k: &str) -> bool {
    a[k] == true
}
fn arg<'a>(a: &'a Value, k: &str) -> &'a str {
    a[k].as_str().unwrap_or_default().trim()
}
fn clip(s: &str, n: usize) -> &str {
    &s[..s.floor_char_boundary(n.min(s.len()))]
}
fn yaml(n: &Node) -> &str {
    frontmatter(&n.info.source).map_or("", |x| x.0)
}
pub fn aliases(n: &Node) -> Vec<&str> {
    let mut list = false;
    let mut names = vec![];
    for line in yaml(n).lines() {
        let values = if let Some(v) = line
            .strip_prefix("aliases:")
            .or_else(|| line.strip_prefix("alias:"))
        {
            list = true;
            v
        } else if list && line.trim().starts_with("- ") {
            &line.trim()[2..]
        } else {
            list = false;
            continue;
        };
        names.extend(
            values
                .trim()
                .trim_matches(['[', ']'])
                .split(',')
                .map(|x| x.trim().trim_matches(['"', '\'']))
                .filter(|x| !x.is_empty())
                .take(64),
        );
        if names.len() >= 64 {
            break;
        }
    }
    names
}
pub fn description(n: &Node) -> &str {
    let src = &*n.info.source;
    let summary = yaml(n)
        .lines()
        .find_map(|l| {
            l.strip_prefix("description:")
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            src.split_once("<!-- tldr:start -->")?
                .1
                .split_once("<!-- tldr:end -->")
                .map(|x| x.0)
        })
        .or_else(|| {
            n.info.headings.iter().find_map(|&p| {
                let (h, rest) = src[p..].split_once('\n')?;
                matches!(
                    h.trim_start_matches('#').trim().to_lowercase().as_str(),
                    "summary" | "tl;dr" | "overview"
                )
                .then(|| rest.trim().split("\n\n").next().unwrap_or(""))
            })
        })
        .unwrap_or(&n.info.preview);
    clip(summary.trim(), 640)
}
pub fn accepts(n: &Node, a: &Value) -> bool {
    let folder = arg(a, "folder").trim_matches('/');
    let tag = arg(a, "tag").trim_start_matches('#');
    (folder.is_empty()
        || n.path
            .strip_prefix(folder)
            .is_some_and(|r| r.starts_with('/')))
        && (tag.is_empty()
            || n.info
                .tags
                .iter()
                .any(|s| s.trim_start_matches('#').eq_ignore_ascii_case(tag)))
}
fn resolve(g: &Graph, key: &str) -> Result<usize, Value> {
    let k = key.trim().replace('\\', "/").to_lowercase();
    let exact = k.ends_with(".md") || k.contains('/');
    let path = if k.ends_with(".md") {
        k
    } else {
        format!("{k}.md")
    };
    let suffix = format!("/{path}");
    let ids: Vec<_> = g.nodes[..g.notes]
        .iter()
        .enumerate()
        .filter(|(_, n)| n.search == path || (!exact && n.search.ends_with(&suffix)))
        .map(|(i, _)| i)
        .take(101)
        .collect();
    match ids.as_slice() {
        [id] => Ok(*id),
        [] => Err(json!({"error":"Note not found"})),
        _ => Err(
            json!({"error":"Ambiguous note","candidates":ids.iter().map(|&i|&g.nodes[i].path).collect::<Vec<_>>()}),
        ),
    }
}
struct Section {
    start: usize,
    end: usize,
    level: usize,
    id: String,
    heading: String,
    code: Vec<(usize, usize, String)>,
}
fn sections(n: &Node) -> Vec<Section> {
    let src = &*n.info.source;
    let body = frontmatter(src).map_or(src, |x| x.1);
    let base = src.len() - body.len();
    let hash = format!("{:x}", Sha256::digest(src));
    let mut stack = Vec::<(usize, String)>::new();
    let mut out = vec![Section {
        start: base,
        end: src.len(),
        level: 0,
        id: format!("{}-{base}", &hash[..16]),
        heading: String::new(),
        code: vec![],
    }];
    for (event, r) in Parser::new(body).into_offset_iter() {
        let start = base + r.start;
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let level = level as usize;
                stack.retain(|x| x.0 < level);
                stack.push((
                    level,
                    clip(body[r].trim().trim_matches('#').trim(), 180).into(),
                ));
                out.last_mut().unwrap().end = start;
                out.push(Section {
                    start,
                    end: src.len(),
                    level,
                    id: format!("{}-{start}", &hash[..16]),
                    heading: stack
                        .iter()
                        .map(|x| x.1.as_str())
                        .collect::<Vec<_>>()
                        .join(" / "),
                    code: vec![],
                });
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(s) => {
                        clip(s.split_whitespace().next().unwrap_or(""), 64).to_owned()
                    }
                    _ => String::new(),
                };
                out.last_mut()
                    .unwrap()
                    .code
                    .push((start, base + r.end, lang));
            }
            _ => (),
        }
    }
    out.retain(|s| s.level > 0 || !src[s.start..s.end].trim().is_empty());
    out
}
fn outline(s: &Section) -> Value {
    json!({"section_id":s.id,"heading":s.heading,"level":s.level,"start":s.start,"end":s.end,"code_count":s.code.len(),"estimated_tokens":(s.end-s.start).div_ceil(3)})
}
pub fn metadata(n: &Node, v: &mut Value, a: &Value) {
    v["bytes"] = json!(n.info.source.len());
    v["words"] = json!(n.info.words);
    if flag(a, "aliases") {
        v["aliases"] = json!(aliases(n))
    }
    if flag(a, "description") {
        v["description"] = json!(description(n))
    }
    if flag(a, "outline") {
        let list = sections(n);
        v["outline"] = json!(list.iter().take(64).map(outline).collect::<Vec<_>>());
        v["outline_truncated"] = json!(list.len() > 64)
    }
}
fn read(n: &Node, name: &str, a: &Value, budget: usize) -> Reply {
    let src = &*n.info.source;
    let mut start = if a["frontmatter"] == false {
        frontmatter(src).map_or(0, |x| src.len() - x.1.len())
    } else {
        0
    };
    let mut end = src.len();
    let mut result = json!({"path":n.path,"generation":format!("{:x}",Sha256::digest(src))});
    if a.get("generation").is_some() && result["generation"] != a["generation"] {
        return Err(json!({"error":"Note changed"}));
    }
    if name == "read_section" {
        let list = sections(n);
        let i = list
            .iter()
            .position(|s| s.id == arg(a, "section_id"))
            .ok_or_else(|| json!({"error":"Unknown or stale section. Call list_sections."}))?;
        let s = &list[i];
        result["section"] = outline(s);
        let ctx = num(a, "context", 0);
        start = list[i.saturating_sub(ctx)].start;
        let j = if flag(a, "children") {
            i + list[i + 1..]
                .iter()
                .take_while(|t| t.level > s.level)
                .count()
        } else {
            i
        };
        end = list[(j + ctx).min(list.len() - 1)].end;
    }
    let offset = num(a, "offset", 0);
    let text = &src[start..end];
    let rest = text
        .get(offset..)
        .ok_or_else(|| json!({"error":"Invalid UTF-8 byte offset"}))?;
    let part = clip(rest, budget);
    result["text"] = json!(part);
    result["start"] = json!(start + offset);
    result["truncated"] = json!(part.len() != rest.len());
    if part.len() != rest.len() {
        result["next_offset"] = json!(offset + part.len())
    }
    Ok(result)
}
fn page(mut rows: Vec<Value>, a: &Value, mut out: Value) -> Value {
    let offset = num(a, "offset", 0);
    let total = rows.len();
    let mut bytes = num(a, "token_budget", 8000) * 3;
    let values: Vec<_> = rows
        .drain(..)
        .skip(offset)
        .take(num(a, "limit", 20))
        .take_while(|v| {
            let len = v.to_string().len() + 1;
            if len > bytes {
                return false;
            }
            bytes -= len;
            true
        })
        .collect();
    let next = offset.saturating_add(values.len());
    out["estimated_tokens"] = json!(num(a, "token_budget", 8000) - bytes / 3);
    out["total"] = json!(total);
    out["truncated"] = json!(next < total);
    out["omitted"] = json!(total.saturating_sub(next));
    if values.is_empty() && next < total {
        out["error"] = json!(
            "First item exceeds this budget. Increase token_budget or request a smaller view."
        )
    } else if next < total {
        out["next_offset"] = json!(next)
    }
    out["results"] = json!(values);
    out
}

fn context(n: &Node, offset: usize) -> (&str, &str) {
    let src = &*n.info.source;
    let heading = n
        .info
        .headings
        .iter()
        .rev()
        .find(|&&p| p <= offset)
        .and_then(|&p| src[p..].lines().next())
        .unwrap_or("");
    let start = src.ceil_char_boundary(offset.saturating_sub(120));
    (clip(heading, 160), clip(&src[start..], 320))
}
fn link_score(g: &Graph, from: usize, to: usize, out: bool, terms: &[String]) -> f32 {
    let pair = if out { (from, to) } else { (to, from) };
    let refs = &g.occurrences[&pair];
    let dest = &g.nodes[to];
    let source = &g.nodes[pair.0];
    let (h, line) = context(source, refs[0]);
    let folded = format!("{} {h} {line}", dest.title).to_lowercase();
    let hits = frequencies(&folded, terms)
        .iter()
        .filter(|&&n| n > 0)
        .count();
    let nav = matches!(
        h.trim_matches('#').trim().to_lowercase().as_str(),
        "navigation" | "index" | "see also" | "links"
    );
    (1.0 + hits as f32 + if out { 0.25 } else { 0.0 } + refs.len().min(3) as f32 * 0.1)
        / (2.0 + dest.incoming.len() as f32).ln()
        * if nav { 0.25 } else { 1.0 }
}
fn neighbors<'a>(n: &'a Node) -> impl Iterator<Item = (usize, bool)> + 'a {
    n.outgoing
        .iter()
        .map(|&i| (i, true))
        .chain(n.incoming.iter().map(|&i| (i, false)))
}
fn walk(g: &Graph, origin: usize, a: &Value, one: bool) -> Value {
    let terms = tokens(arg(a, "query"));
    let mut seen = HashSet::from([origin]);
    let mut queue = VecDeque::from([(origin, vec![g.nodes[origin].path.as_str()])]);
    let mut rows = vec![];
    let start = Instant::now();
    let mut edges = 0;
    let depth = if one { 1 } else { num(a, "max_depth", 2) };
    let mut bounded = false;
    'outer: while let Some((id, path)) = queue.pop_front() {
        if path.len() > depth {
            continue;
        }
        let mut candidates = vec![];
        for (j, out) in neighbors(&g.nodes[id]) {
            edges += 1;
            if edges > 2048 || start.elapsed() > Duration::from_millis(150) {
                bounded = true;
                break;
            }
            if j >= g.notes
                && !flag(
                    a,
                    if matches!(g.nodes[j].kind, Kind::Ghost) {
                        "include_unresolved"
                    } else {
                        "include_attachments"
                    },
                )
            {
                continue;
            }
            candidates.push((link_score(g, id, j, out, &terms), j, out));
        }
        candidates.sort_by(|x, y| y.0.total_cmp(&x.0));
        for (rank, j, out) in candidates {
            if !one && !seen.insert(j) {
                continue;
            }
            let n = &g.nodes[j];
            let pair = if out { (id, j) } else { (j, id) };
            let refs = &g.occurrences[&pair];
            let src = &g.nodes[pair.0];
            let (h, line) = context(src, refs[0]);
            let raw = src.info.source[refs[0]..]
                .split([']', ')', '|', '\n'])
                .next()
                .unwrap_or("");
            let anchor = raw.split_once('#').map(|x| clip(x.1, 120));
            let mut via = path.clone();
            via.push(&n.path);
            rows.push(json!({"path":n.path,"via":via,"reason":"authored link","source":src.path,"heading":h,"excerpt":line,"target_anchor":anchor,"occurrences":refs.len(),"direction":if out{"outgoing"}else{"incoming"},"kind":match n.kind{Kind::Note=>"note",Kind::Ghost=>"unresolved",Kind::Attachment=>"attachment"},"description":description(n),"rank":rank}));
            if rows.len() >= 256 {
                bounded = true;
                break 'outer;
            }
            if j < g.notes {
                queue.push_back((j, via))
            }
        }
        if bounded {
            break;
        }
    }
    page(rows, a, json!({"mode":"graph","traversal_limited":bounded}))
}

// Index identifier components and the intact spelling. A partial word
// should not vote for a different identifier or an unrelated prose term.
fn words(s: &str, limit: usize, mut emit: impl FnMut(&str)) {
    for term in s
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .take(limit)
    {
        let mut last = 0;
        for (i, ch) in term.char_indices() {
            if ch == '_' || ch.is_uppercase() && term[..i].ends_with(char::is_lowercase) {
                if i > last {
                    emit(&term[last..i]);
                }
                last = i + usize::from(ch == '_');
            }
        }
        if last > 0 && last < term.len() {
            emit(&term[last..]);
        }
        emit(term);
    }
}
// Fold common verb endings only when a substantial ASCII stem remains.
// Exact phrase matching below always uses the original spelling.
fn stem(word: &str) -> &str {
    if word.is_ascii() {
        for suffix in ["ing", "ed"] {
            if let Some(base) = word.strip_suffix(suffix).filter(|base| base.len() >= 5) {
                return base;
            }
        }
    }
    word
}
fn frequencies(s: &str, terms: &[String]) -> Vec<u8> {
    let mut counts = vec![0u8; terms.len()];
    if !terms.is_empty() {
        words(s, usize::MAX, |word| {
            let lowered;
            let key = if word.chars().any(char::is_uppercase) {
                lowered = word.to_lowercase();
                lowered.as_str()
            } else {
                word
            };
            if let Ok(i) = terms.binary_search_by(|s| s.as_str().cmp(stem(key))) {
                counts[i] = counts[i].saturating_add(1);
            }
        });
    }
    counts
}
fn contains_phrase(lower: &str, query: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    !query.is_empty()
        && lower.match_indices(query).any(|(i, _)| {
            !(query.starts_with(ident) && lower[..i].ends_with(ident)
                || query.ends_with(ident) && lower[i + query.len()..].starts_with(ident))
        })
}
fn tokens(s: &str) -> Vec<String> {
    let mut parts = vec![];
    words(s, 64, |word| {
        parts.push(stem(&word.to_lowercase()).to_owned())
    });
    parts.retain(|s| {
        !matches!(
            s.as_str(),
            "a" | "i"
                | "to"
                | "for"
                | "how"
                | "the"
                | "and"
                | "is"
                | "in"
                | "with"
                | "of"
                | "on"
                | "my"
                | "do"
                | "can"
                | "what"
                | "an"
        )
    });
    parts.sort();
    parts.dedup();
    parts.truncate(32);
    parts
}
struct Hit {
    node: usize,
    heading: String,
    id: String,
    start: usize,
    end: usize,
    lang: Option<String>,
    doc: usize,
    tf: Vec<f32>,
    lex: f32,
    sim: f32,
    graph: f32,
    rank: f32,
    exact: bool,
    pitfall: bool,
    section_start: usize,
    parent_start: Option<usize>,
    support: Option<&'static str>,
}
fn windows(text: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut start = 0;
    while start < text.len() {
        let slice = clip(&text[start..], 1200);
        let end = if start + slice.len() == text.len() {
            text.len()
        } else {
            start
                + slice
                    .rfind("\n\n")
                    .filter(|&i| i > 600)
                    .unwrap_or(slice.len())
        };
        out.push((start, end));
        if end == text.len() {
            break;
        }
        start = text.ceil_char_boundary(end - 100);
    }
    out
}
fn pitfalls(heading: &str) -> bool {
    let h = heading.to_lowercase();
    [
        "mistake", "failure", "symptom", "pitfall", "warning", "trouble", "error", "issue", "fix",
        "gotcha", "bug", "problem", "cause",
    ]
    .iter()
    .any(|s| h.contains(s))
}
fn rank(hits: &mut [Hit], value: impl Fn(&Hit) -> f32, weight: f32) {
    let mut ids: Vec<_> = (0..hits.len()).filter(|&i| value(&hits[i]) > 0.).collect();
    ids.sort_by(|&x, &y| value(&hits[y]).total_cmp(&value(&hits[x])));
    // A fixed 60 flattens short lists, letting weak cross-list matches swamp the best hit.
    let k = (hits.len() as f32).sqrt().clamp(1., 8.);
    for (r, i) in ids.into_iter().enumerate() {
        hits[i].rank += weight / (k + r as f32)
    }
}
fn search(root: &Path, g: &Graph, name: &str, a: &Value) -> Reply {
    let origin = if name == "find_related" {
        Some(resolve(g, arg(a, "note"))?)
    } else {
        None
    };
    let requested = match arg(a, "mode") {
        "" => "hybrid",
        v => v,
    };
    if let Some(i) = origin {
        if requested == "graph" {
            return Ok(walk(g, i, a, true));
        }
    }
    let query = if let Some(i) = origin {
        &g.nodes[i].title
    } else if name == "build_context" {
        arg(a, "task")
    } else {
        arg(a, "query")
    };
    let q = query.trim().to_lowercase();
    let terms = tokens(query);
    let vectors = matches!(requested, "semantic" | "hybrid") && semantic::enabled(root);
    if name == "index" && !vectors {
        return Err(json!({"error":"Index disabled"}));
    }
    let mut docs = vec![];
    let mut notes = vec![];
    let mut hits = vec![];
    let mut df = vec![0usize; terms.len()];
    for (i, n) in g.nodes[..g.notes].iter().enumerate() {
        let src = &*n.info.source;
        let summary = description(n);
        let tags = n.info.tags.join(" ");
        notes.push(docs.len());
        if vectors {
            docs.push(format!("{}\n{tags}\n{summary}", n.title));
        }
        let fields = format!("{} {} {} {tags}", n.title, n.path, aliases(n).join(" "));
        let eligible = Some(i) != origin
            && accepts(n, a)
            && (name != "get_project_memory"
                || !arg(a, "folder").is_empty()
                || !arg(a, "tag").is_empty()
                || [
                    "memory",
                    "session",
                    "decision",
                    "technique",
                    "fix",
                    "issue",
                    "project",
                ]
                .iter()
                .any(|k| fields.to_lowercase().contains(k)));
        let fields = frequencies(&fields, &terms);
        let summary = frequencies(summary, &terms);
        let mut ancestors = Vec::<(usize, usize)>::new();
        for s in sections(n) {
            ancestors.retain(|&(level, _)| level < s.level);
            let parent_start = ancestors.last().map(|&(_, start)| start);
            ancestors.push((s.level, s.start));
            let heading = frequencies(&s.heading, &terms);
            let h = s.heading.to_lowercase();
            let pitfall = pitfalls(&h);
            let mut spans = vec![];
            let mut at = s.start;
            for (begin, end, lang) in &s.code {
                spans.extend(
                    windows(&src[at..*begin])
                        .into_iter()
                        .map(|(b, e)| (at + b, at + e, None)),
                );
                spans.push((*begin, *end, Some(lang.clone())));
                at = *end;
            }
            spans.extend(
                windows(&src[at..s.end])
                    .into_iter()
                    .map(|(b, e)| (at + b, at + e, None)),
            );
            for (start, end, lang) in spans {
                let text = &src[start..end];
                if text.trim().is_empty() {
                    continue;
                }
                let doc = if vectors && lang.is_none() {
                    docs.push(format!("{}\n{}\n{text}", n.title, s.heading));
                    docs.len() - 1
                } else {
                    notes[i]
                };
                if !eligible
                    || name == "index"
                    || name == "get_code_examples"
                        && (lang.is_none()
                            || !arg(a, "language").is_empty()
                                && lang.as_deref() != Some(arg(a, "language")))
                    || name == "build_context" && lang.is_some() && a["include_code"] == false
                {
                    continue;
                }
                let body = text.to_lowercase();
                let counts = frequencies(text, &terms);
                let tf = terms
                    .iter()
                    .enumerate()
                    .map(|(j, _)| {
                        let mut score = 0.;
                        if fields[j] > 0 {
                            score += 6.
                        }
                        if summary[j] > 0 {
                            score += 3.
                        }
                        if heading[j] > 0 {
                            score += 5.
                        }
                        let count = counts[j].min(8) as f32;
                        score += count * (if lang.is_some() { 3. } else { 1. })
                            / (0.5 + body.len() as f32 / 1600.);
                        if score > 0. {
                            df[j] += 1
                        }
                        score
                    })
                    .collect();
                let exact = !q.is_empty()
                    && (contains_phrase(&body, &q)
                        || contains_phrase(&h, &q)
                        || n.title.to_lowercase() == q
                        || n.search == q);
                hits.push(Hit {
                    node: i,
                    heading: s.heading.clone(),
                    id: s.id.clone(),
                    start,
                    end,
                    lang,
                    doc,
                    tf,
                    lex: 0.,
                    sim: 0.,
                    graph: 0.,
                    rank: 0.,
                    exact,
                    pitfall,
                    section_start: s.start,
                    parent_start,
                    support: None,
                });
            }
        }
    }
    let mut mode = requested;
    let mut fallback = None;
    if vectors {
        let input = origin.map_or(query, |i| docs[notes[i]].as_str());
        let score = if name == "index" {
            semantic::index_scores
        } else {
            semantic::scores
        };
        match score(
            root,
            if input.is_empty() { "index" } else { input },
            &docs,
            origin.is_some(),
        ) {
            Ok(scores) if scores.len() == docs.len() => {
                for hit in &mut hits {
                    hit.sim = if origin.is_some() {
                        scores[notes[hit.node]]
                    } else if hit.lang.is_some() {
                        0.
                    } else {
                        scores[hit.doc].max(scores[notes[hit.node]] * 0.8)
                    }
                }
            }
            _ => fallback = Some("Embedding inference unavailable"),
        }
    } else if matches!(requested, "semantic" | "hybrid") {
        fallback = Some("Indexing disabled or unavailable")
    }
    if name == "index" && fallback.is_some() {
        return Err(json!({"error":fallback}));
    }
    if fallback.is_some() {
        if let Some(i) = origin {
            let mut v = walk(g, i, a, true);
            v["fallback"] = json!(fallback);
            return Ok(v);
        }
        mode = "lexical"
    }
    let count = hits.len() as f32;
    for hit in &mut hits {
        hit.lex = hit
            .tf
            .iter()
            .zip(&df)
            .map(|(&tf, &d)| ((count + 1.) / (d as f32 + 0.5)).ln() * tf * 2.2 / (tf + 1.2))
            .sum::<f32>()
            + if hit.exact { 8. } else { 0. };
        if hit.pitfall && hit.lex > 0. && (name == "find_symptoms" || flag(a, "include_pitfalls")) {
            hit.lex *= 1.6
        }
    }
    if mode != "semantic" && origin.is_none() {
        rank(&mut hits, |h| h.lex, 1.);
        if mode == "hybrid" {
            // Weak overlap with a long task is weak corroboration. Exact
            // names and phrases retain priority in the final ordering.
            for hit in &mut hits {
                let matched = hit.tf.iter().filter(|&&tf| tf > 0.).count();
                let coverage = matched as f32 / terms.len().max(1) as f32;
                hit.rank *= 0.5 * coverage;
            }
        }
    }
    if matches!(mode, "semantic" | "hybrid") {
        rank(&mut hits, |h| h.sim, 1.)
    }
    if matches!(mode, "hybrid" | "lexical_graph") {
        let mut graph = HashMap::<usize, f32>::new();
        let mut seeds: Vec<_> = hits.iter().filter(|h| h.rank > 0.).collect();
        seeds.sort_by(|x, y| y.rank.total_cmp(&x.rank));
        let mut queue = VecDeque::new();
        if let Some(id) = origin {
            queue.push_back((id, 0, 1.))
        } else {
            for hit in seeds.into_iter().take(8) {
                queue.push_back((hit.node, 0, hit.rank))
            }
        }
        let mut seen = HashSet::new();
        let mut remaining = 2048;
        let timer = Instant::now();
        while let Some((id, d, w)) = queue.pop_front() {
            if d >= num(a, "max_depth", 1) || !seen.insert(id) {
                continue;
            }
            if remaining == 0 || seen.len() > 128 || timer.elapsed() > Duration::from_millis(100) {
                break;
            }
            for (j, out) in neighbors(&g.nodes[id]).take(remaining) {
                remaining -= 1;
                if j >= g.notes || seen.contains(&j) {
                    continue;
                }
                let score = w * link_score(g, id, j, out, &terms);
                let entry = graph.entry(j).or_default();
                *entry = entry.max(score);
                queue.push_back((j, d + 1, score * 0.3))
            }
        }
        for hit in &mut hits {
            hit.graph = graph.get(&hit.node).copied().unwrap_or_default()
        }
        // A graph rank alone should not override a strong semantic match.
        let weight = if mode == "hybrid" { 0.12 } else { 0.45 };
        rank(&mut hits, |h| h.graph, weight);
    }
    if name == "build_context" {
        // A positive cosine is not evidence on its own. Keep the strongest
        // paraphrases and exact hits even when fusion favors other passages.
        let best = hits.iter().map(|h| h.rank).fold(0., f32::max);
        let mut similarities: Vec<_> = hits.iter().map(|h| h.sim).collect();
        let nearest = if similarities.len() > 3 {
            *similarities
                .select_nth_unstable_by(2, |a, b| b.total_cmp(a))
                .1
        } else {
            0.
        };
        let primary = |h: &Hit| {
            h.rank > 0.
                && (h.rank >= best * 0.70
                    || (h.sim > 0. && h.sim >= nearest)
                    || (mode != "semantic" && h.exact))
        };
        // A fence has no embedding. Let relevant prose carry its local
        // implementation and subordinate warnings, without inferring links.
        let mut evidence = HashMap::<(usize, usize), f32>::new();
        if flag(a, "include_code") || flag(a, "include_pitfalls") {
            for h in hits.iter().filter(|h| primary(h)) {
                let score = evidence.entry((h.node, h.section_start)).or_default();
                *score = score.max(h.rank);
            }
        }
        for h in &mut hits {
            if primary(h) {
                continue;
            }
            h.rank = 0.;
            if h.lang.is_some() && flag(a, "include_code") {
                if let Some(score) = evidence.get(&(h.node, h.section_start)) {
                    h.support = Some("code in matched section");
                    h.rank = score * 0.6;
                }
            } else if h.pitfall && flag(a, "include_pitfalls") {
                if let Some(parent) = h.parent_start {
                    if let Some(score) = evidence.get(&(h.node, parent)) {
                        h.support = Some("warning under matched heading");
                        h.rank = score * 0.55;
                    }
                }
            }
        }
    }
    hits.retain(|h| h.rank > 0.);
    hits.sort_by(|x, y| {
        (mode != "semantic" && y.exact)
            .cmp(&(mode != "semantic" && x.exact))
            .then(y.rank.total_cmp(&x.rank))
            .then(y.lex.total_cmp(&x.lex))
    });
    let mut used = HashMap::new();
    let mut selected = HashSet::new();
    let mut total = 0usize;
    let page_start = num(a, "offset", 0);
    let mut page_end = page_start.saturating_add(num(a, "limit", 20));
    let max_notes = num(a, "max_notes", usize::MAX);
    let mut page_notes = HashSet::new();
    let mut rows = vec![];
    for hit in hits {
        let n = &g.nodes[hit.node];
        let freq = used.entry(hit.node).or_insert(0);
        if *freq
            >= if name == "build_context" {
                2 + usize::from(flag(a, "include_code") && flag(a, "include_pitfalls"))
            } else if origin.is_some() {
                1
            } else {
                usize::MAX
            }
        {
            continue;
        }
        if name != "get_code_examples"
            && !selected.insert((
                hit.node,
                hit.id.clone(),
                name == "build_context" && hit.lang.is_some(),
            ))
        {
            continue;
        }
        *freq += 1;
        total += 1;
        if total <= page_start || total > page_end {
            continue;
        }
        // Cap this page, but count the remaining eligible evidence for
        // continuation. Never skip an intervening note in the ranked stream.
        if page_notes.insert(hit.node) && page_notes.len() > max_notes {
            page_end = total - 1;
            continue;
        }
        let text = &n.info.source[hit.start..hit.end];
        let snippet = clip(text, if hit.lang.is_some() { 4000 } else { 1000 });
        let mut reasons = vec![];
        reasons.extend(hit.support);
        if hit.lex > 0. && mode != "semantic" && origin.is_none() {
            reasons.push(if hit.exact { "exact match" } else { "keyword" })
        }
        if hit.sim > 0. {
            reasons.push("content similarity")
        }
        if hit.graph > 0. {
            reasons.push("authored link")
        }
        let mut row = json!({"path":n.path,"section_id":hit.id,"heading":hit.heading,"start":hit.start,"end":hit.end,"excerpt":snippet,"truncated":snippet.len()<text.len(),"reason":reasons.join(", "),"similarity":hit.sim,"duplicate":origin.is_some()&&hit.sim>=0.95,"estimated_tokens":snippet.len().div_ceil(3)});
        if snippet.len() < text.len() {
            row["continue_with"] = json!({"tool":"read_note","note":n.path,"offset":hit.start+snippet.len(),"generation":format!("{:x}",Sha256::digest(n.info.source.as_bytes()))})
        }
        if let Some(lang) = hit.lang {
            row["language"] = json!(lang);
            row["explanation"] = json!(
                &n.info.source[n
                    .info
                    .source
                    .ceil_char_boundary(hit.start.saturating_sub(320))
                    ..hit.start]
            );
        }
        if name == "find_symptoms" || hit.pitfall {
            row["evidence"] = json!("Source passage only. Verify causes and fixes in context.")
        }
        rows.push(row)
    }
    let mut local = a.clone();
    local["offset"] = json!(0);
    let mut response = page(rows, &local, json!({"mode":mode,"fallback":fallback}));
    let next = page_start.saturating_add(response["results"].as_array().unwrap().len());
    response["total"] = json!(total);
    response["truncated"] = json!(next < total);
    response["omitted"] = json!(total.saturating_sub(next));
    if next < total && next > page_start {
        response["next_offset"] = json!(next)
    }
    Ok(response)
}
/// Use a complete, freshly verified graph. Results are data, never instructions.
pub fn run(root: &Path, g: &Graph, name: &str, a: &Value) -> Reply {
    match name {
        "list_sections" | "read_note" | "read_section" | "get_connections" | "explore_graph" => {
            let i = resolve(g, arg(a, "note"))?;
            let n = &g.nodes[i];
            match name {
                "list_sections" => Ok(page(
                    sections(n).iter().map(outline).collect(),
                    a,
                    json!({"path":n.path}),
                )),
                "get_connections" | "explore_graph" => Ok(walk(g, i, a, name == "get_connections")),
                _ => read(n, name, a, num(a, "token_budget", 4000) * 3),
            }
        }
        "get_notes_batch" => {
            let mut seen = HashSet::new();
            let mut rows = vec![];
            for key in a["notes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                match resolve(g, key) {
                    Err(e) => rows.push(json!({"note":key,"error":e})),
                    Ok(i) if seen.insert(i) => {
                        let n = &g.nodes[i];
                        let mut row = json!({"path":n.path,"title":n.title,"tags":n.info.tags,"bytes":n.info.source.len()});
                        match arg(a, "view") {
                            "preview" => row["preview"] = json!(n.info.preview),
                            "summary" => row["description"] = json!(description(n)),
                            "outline" => metadata(n, &mut row, &json!({"outline":true})),
                            "full" => {
                                row = read(
                                    n,
                                    "read_note",
                                    &Value::Null,
                                    num(a, "token_budget", 8000) * 2,
                                )?
                            }
                            _ => (),
                        }
                        rows.push(row)
                    }
                    _ => (),
                }
            }
            Ok(page(rows, a, json!({})))
        }
        _ => search(root, g, name, a),
    }
}
