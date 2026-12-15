use super::{properties, score, Node};
use regex::{Regex, RegexBuilder};
use std::ops::Range;

#[derive(Debug)]
pub(super) struct Hit {
    pub id: usize,
    pub rank: i64,
    pub offset: Option<usize>,
    pub matches: Matches,
}

// A broad single-letter query may hit millions of characters. Keep an exact
// count and the first match span inline; retain full display ranges lazily.
#[derive(Debug, Default)]
pub(super) struct Matches {
    pub count: usize,
    pub first: Option<Range<usize>>,
    pub spans: Vec<Range<usize>>,
    cost: i64,
}
#[derive(Clone, Copy)]
enum EvalMode {
    Exists,
    Summary,
    Spans(usize),
}
impl Matches {
    fn record_first(&mut self, span: Range<usize>) {
        if self.first.as_ref().is_none_or(|cur| span.start < cur.start) {
            self.first = Some(span);
        }
    }
    fn append(&mut self, other: Self, mode: EvalMode) {
        self.cost += other.cost;
        self.count += other.count;
        if let Some(span) = other.first {
            self.record_first(span);
        }
        if let EvalMode::Spans(limit) = mode {
            self.spans
                .extend(other.spans.into_iter().take(limit - self.spans.len()));
        }
    }
    fn penalty(cost: i64) -> Self {
        Self {
            cost,
            ..Self::default()
        }
    }
}

pub(super) enum Expr {
    Any(Vec<Self>),
    All(Vec<Self>),
    Not(Box<Self>),
    Scope(&'static str, Box<Self>),
    Property(String, Option<Regex>),
    Pattern(Regex, Option<String>),
}
const FIELDS: &[&str] = &[
    "file",
    "alias",
    "heading",
    "code",
    "path",
    "tag",
    "content",
    "line",
    "block",
    "section",
    "task",
    "task-todo",
    "task-done",
    "match-case",
    "ignore-case",
];
struct Parser<'a>(&'a str);
impl Parser<'_> {
    fn take(&mut self, prefix: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(prefix) {
            self.0 = rest;
            true
        } else {
            false
        }
    }
    fn expression(&mut self, case: bool, depth: usize) -> Result<Expr, String> {
        let mut any = vec![];
        loop {
            let mut all = vec![];
            loop {
                self.0 = self.0.trim_start();
                if self.0.is_empty()
                    || self.0.starts_with(')')
                    || self.0.strip_prefix("OR").is_some_and(|s| {
                        s.is_empty() || s.starts_with(char::is_whitespace) || s.starts_with('(')
                    })
                {
                    break;
                }
                all.push(self.atom(case, depth)?);
            }
            if all.is_empty() {
                return Err("Expected a search term".into());
            }
            any.push(if all.len() == 1 {
                all.pop().unwrap()
            } else {
                Expr::All(all)
            });
            if !self.take("OR") {
                break;
            }
        }
        Ok(if any.len() == 1 {
            any.pop().unwrap()
        } else {
            Expr::Any(any)
        })
    }
    fn delimited(&mut self, end: char) -> Result<String, String> {
        let mut out = String::new();
        let mut escaped = false;
        for (i, c) in self.0.char_indices() {
            if escaped {
                if c != end {
                    out.push('\\');
                }
                out.push(c);
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == end {
                self.0 = &self.0[i + c.len_utf8()..];
                return Ok(out);
            } else {
                out.push(c)
            }
        }
        Err(format!("Missing closing {end}"))
    }
    fn atom(&mut self, case: bool, depth: usize) -> Result<Expr, String> {
        if depth > 32 {
            return Err("Too many nested expressions".into());
        }
        if self.take("-") {
            return Ok(Expr::Not(Box::new(self.atom(case, depth + 1)?)));
        }
        if self.take("(") {
            let inner = self.expression(case, depth + 1)?;
            return self
                .take(")")
                .then_some(inner)
                .ok_or_else(|| "Missing closing )".into());
        }
        if self.take("[") {
            let prop = self.delimited(']')?;
            let (key, value) = prop.split_once(':').unwrap_or((&prop, ""));
            let value = value.trim().trim_matches('"');
            let pattern = (!value.is_empty())
                .then(|| {
                    if let Some(regex) = value.strip_prefix('/').and_then(|v| v.strip_suffix('/')) {
                        compile(regex, case, true)
                    } else {
                        compile(&format!("^(?:{})$", regex::escape(value)), case, true)
                    }
                })
                .transpose()?;
            return Ok(Expr::Property(key.trim().to_lowercase(), pattern));
        }
        if let Some((prefix, rest)) = self.0.split_once(':') {
            if let Some(&field) = FIELDS.iter().find(|&&f| f == prefix) {
                self.0 = rest;
                if matches!(field, "match-case" | "ignore-case") {
                    return self.atom(field == "match-case", depth + 1);
                }
                if field == "tag" {
                    self.take("#");
                }
                let term = self.atom(case, depth + 1)?;
                if term.has_scope() {
                    return Err("Combine field filters outside the same scope".into());
                }
                return Ok(Expr::Scope(field, Box::new(term)));
            }
        }
        let regex = self.take("/");
        let quoted = !regex && self.take("\"");
        let value = if regex || quoted {
            self.delimited(if regex { '/' } else { '"' })?
        } else {
            let end = self
                .0
                .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
                .unwrap_or(self.0.len());
            let (word, rest) = self.0.split_at(end);
            self.0 = rest;
            word.to_string()
        };
        if value.is_empty() {
            return Err("Expected a search term".into());
        }
        let fuzzy = (!case && !quoted && !regex).then(|| value.to_lowercase());
        Ok(Expr::Pattern(compile(&value, case, regex)?, fuzzy))
    }
}
fn compile(value: &str, case: bool, regex: bool) -> Result<Regex, String> {
    let pattern = if regex {
        value.into()
    } else {
        regex::escape(value)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!case)
        .size_limit(1 << 20)
        .build()
        .map_err(|err| err.to_string())
}
pub(super) fn terms(q: &str) -> Result<Expr, String> {
    if q.len() > 2048 || q.split_whitespace().count() > 96 {
        return Err("Query is too long".into());
    }
    let mut parser = Parser(q);
    let expression = parser.expression(false, 0)?;
    if !parser.0.is_empty() {
        return Err("Unexpected closing )".into());
    }
    Ok(expression)
}
#[derive(Clone, Copy)]
enum Area<'a> {
    Everywhere { fuzzy: bool },
    Field(&'a str, &'a str),
    Body(&'a str, usize),
}
fn text_hits(re: &Regex, text: &str, offset: usize, mode: EvalMode) -> Option<Matches> {
    if matches!(mode, EvalMode::Exists) {
        return re.is_match(text).then(Matches::default);
    }
    let span_limit = match mode {
        EvalMode::Spans(limit) => limit,
        EvalMode::Summary | EvalMode::Exists => 0,
    };
    let mut hits = Matches::default();
    for m in re.find_iter(text) {
        let range = offset + m.start()..offset + m.end();
        if hits.first.is_none() {
            hits.first = Some(range.clone());
        }
        if hits.spans.len() < span_limit {
            hits.spans.push(range);
        }
        hits.count += 1;
    }
    (hits.count > 0).then_some(hits)
}
impl Expr {
    // Nesting document-wide filters inside line/block scopes would repeat an
    // entire document scan per line and produce misleading occurrence counts.
    fn has_scope(&self) -> bool {
        match self {
            Self::Scope(..) | Self::Property(..) => true,
            Self::Not(e) => e.has_scope(),
            Self::Any(terms) | Self::All(terms) => terms.iter().any(Self::has_scope),
            Self::Pattern(..) => false,
        }
    }
    fn evaluate(&self, n: &Node, area: Area<'_>, mode: EvalMode) -> Option<Matches> {
        match self {
            Self::All(terms) | Self::Any(terms) => {
                let cost = if matches!(self, Self::All(_)) {
                    let mut sum = 0i64;
                    for term in terms {
                        sum = sum.saturating_add(term.evaluate(n, area, EvalMode::Exists)?.cost);
                    }
                    sum
                } else {
                    terms
                        .iter()
                        .filter_map(|t| t.evaluate(n, area, EvalMode::Exists))
                        .map(|m| m.cost)
                        .min()?
                };
                let mut result = Matches::penalty(cost);
                let span_limit = match mode {
                    EvalMode::Spans(limit) => limit,
                    EvalMode::Summary | EvalMode::Exists => 0,
                };
                if !matches!(mode, EvalMode::Exists) {
                    // Streams are source-ordered. Count a connected overlap once even past the sample.
                    let mut end = None;
                    for span in self.ranges(n, area) {
                        if end.is_some_and(|e| span.start < e) {
                            end = Some(span.end.max(end.unwrap_or_default()));
                            if result.count == 1 {
                                if let Some(first) = result.first.as_mut() {
                                    first.end = first.end.max(span.end);
                                }
                            }
                            if result.count <= span_limit {
                                if let Some(last) = result.spans.last_mut() {
                                    last.end = last.end.max(span.end);
                                }
                            }
                        } else {
                            end = Some(span.end);
                            if result.first.is_none() {
                                result.first = Some(span.clone());
                            }
                            if result.count < span_limit {
                                result.spans.push(span)
                            }
                            result.count += 1;
                        }
                    }
                }
                Some(result)
            }
            Self::Not(term) => {
                let exact = match area {
                    Area::Everywhere { .. } => Area::Everywhere { fuzzy: false },
                    _ => area,
                };
                term.evaluate(n, exact, EvalMode::Exists)
                    .is_none()
                    .then(Matches::default)
            }
            Self::Scope(field, term) => term.scoped(n, field, mode),
            Self::Property(key, value) => properties(&n.info.source)
                .into_iter()
                .any(|(k, v)| {
                    k.to_lowercase() == *key
                        && value.as_ref().is_none_or(|re| {
                            re.is_match(&v)
                                || v.trim_matches(['[', ']'])
                                    .split(',')
                                    .any(|s| re.is_match(s.trim().trim_matches(['\'', '"'])))
                        })
                })
                .then(Matches::default),
            Self::Pattern(re, fuzzy) => match area {
                Area::Field("tag", tag) => re
                    .find(tag)
                    .filter(|m| {
                        m.start() == 0 && (m.end() == tag.len() || tag[m.end()..].starts_with('/'))
                    })
                    .map(|_| Matches::default()),
                Area::Field(_, text) => re.is_match(text).then(Matches::default),
                Area::Body(text, offset) => text_hits(re, text, offset, mode),
                Area::Everywhere { fuzzy: allow_fuzzy } => {
                    let mut result = text_hits(re, &n.info.source, 0, mode);
                    let cost = if let Some(m) = re.find(&n.title) {
                        if m.start() == 0 {
                            0
                        } else {
                            100
                        }
                    } else if re.is_match(&n.path) {
                        250
                    } else if result.is_some() {
                        500
                    } else {
                        if !allow_fuzzy {
                            return None;
                        }
                        return Some(Matches::penalty(
                            1000 + i64::from(score(&n.search, fuzzy.as_ref()?)?),
                        ));
                    };
                    result.get_or_insert_default().cost = cost;
                    result
                }
            },
        }
    }
    fn scoped(&self, n: &Node, field: &str, mode: EvalMode) -> Option<Matches> {
        let src = n.info.source.as_ref();
        match field {
            "alias" => {
                return super::aliases(src)
                    .iter()
                    .find_map(|v| self.evaluate(n, Area::Field(field, v), mode))
            }
            "file" => return self.evaluate(n, Area::Field(field, &n.title), mode),
            "path" => return self.evaluate(n, Area::Field(field, &n.path), mode),
            "tag" => {
                return n
                    .info
                    .tags
                    .iter()
                    .find_map(|s| self.evaluate(n, Area::Field(field, s), mode))
            }
            "content" => return self.evaluate(n, Area::Body(src, 0), mode),
            _ => {}
        }
        let mut result = Matches::default();
        let mut any = false;
        for area in regions(n, field) {
            if let Some(hits) = self.evaluate(n, area, mode) {
                result.append(hits, mode);
                any = true;
            }
        }
        any.then_some(result)
    }

    fn ranges<'a>(&'a self, n: &'a Node, area: Area<'a>) -> Spans<'a> {
        match self {
            Self::Pattern(re, _) => {
                let (text, base) = match area {
                    Area::Body(text, start) => (text, start),
                    Area::Everywhere { .. } => (n.info.source.as_ref(), 0),
                    Area::Field(..) => return Box::new(std::iter::empty()),
                };
                Box::new(
                    re.find_iter(text)
                        .map(move |m| base + m.start()..base + m.end()),
                )
            }
            Self::Not(_) | Self::Property(..) => Box::new(std::iter::empty()),
            Self::Scope(field, term) => Box::new(
                regions(n, field)
                    .filter(move |a| term.evaluate(n, *a, EvalMode::Exists).is_some())
                    .flat_map(move |a| term.ranges(n, a)),
            ),
            Self::Any(terms) | Self::All(terms) => {
                let mut streams: Vec<_> = terms
                    .iter()
                    .filter(|t| t.evaluate(n, area, EvalMode::Exists).is_some())
                    .map(|t| t.ranges(n, area).peekable())
                    .collect();
                Box::new(std::iter::from_fn(move || {
                    let next = streams
                        .iter_mut()
                        .filter_map(|s| s.peek().cloned())
                        .min_by_key(|s| (s.start, s.end))?;
                    for stream in &mut streams {
                        while stream.peek() == Some(&next) {
                            stream.next();
                        }
                    }
                    Some(next)
                }))
            }
        }
    }
}
type Spans<'a> = Box<dyn Iterator<Item = Range<usize>> + 'a>;
fn regions<'a>(n: &'a Node, field: &'a str) -> Box<dyn Iterator<Item = Area<'a>> + 'a> {
    let src = n.info.source.as_ref();
    match field {
        "file" | "path" | "tag" | "alias" => Box::new(std::iter::empty()),
        "heading" => Box::new(
            n.info
                .headings
                .iter()
                .filter_map(|&start| Some(Area::Body(src.get(start..)?.lines().next()?, start))),
        ),
        "code" => {
            use pulldown_cmark::{Event, Tag, TagEnd};
            let mut inside = false;
            Box::new(
                pulldown_cmark::Parser::new(src)
                    .into_offset_iter()
                    .filter_map(move |(event, range)| {
                        match event {
                            Event::Start(Tag::CodeBlock(_)) => inside = true,
                            Event::End(TagEnd::CodeBlock) => inside = false,
                            Event::Text(_) if inside => {
                                return Some(Area::Body(&src[range.clone()], range.start))
                            }
                            _ => {}
                        }
                        None
                    }),
            )
        }
        "content" => Box::new(std::iter::once(Area::Body(src, 0))),
        "section" => Box::new(
            n.info
                .headings
                .iter()
                .copied()
                .chain([src.len()])
                .scan(0, move |start, end| {
                    let begin = std::mem::replace(start, end);
                    Some((begin < end).then(|| Area::Body(&src[begin..end], begin)))
                })
                .flatten(),
        ),
        "block" => Box::new(
            src.split("\n\n")
                .scan(0, |start, block| {
                    let offset = *start;
                    *start += block.len() + 2;
                    Some(Area::Body(block, offset))
                })
                .filter(|a| matches!(a,Area::Body(block,_) if !block.trim().is_empty())),
        ),
        _ => Box::new(
            n.info
                .lines
                .iter()
                .zip(src.lines())
                .filter_map(move |(&start, line)| {
                    if field != "line" {
                        let item = line.trim_start_matches([' ', '\t', '>']);
                        let (bullet, task) = item.split_once(' ')?;
                        if !matches!(bullet, "-" | "*" | "+")
                            && !bullet
                                .strip_suffix('.')
                                .is_some_and(|n| n.parse::<usize>().is_ok())
                        {
                            return None;
                        }
                        let task = task.trim_start();
                        let done = task.starts_with("[x]") || task.starts_with("[X]");
                        if !(done || task.starts_with("[ ]"))
                            || (field == "task-todo" && done)
                            || (field == "task-done" && !done)
                        {
                            return None;
                        }
                    }

                    Some(Area::Body(line, start))
                }),
        ),
    }
}
#[cfg(test)]
pub(super) fn rank(id: usize, n: &Node, terms: &Result<Expr, String>, query: &str) -> Option<Hit> {
    rank_with_limit(id, n, terms, query, 128)
}
pub(super) fn rank_summary(
    id: usize,
    n: &Node,
    terms: &Result<Expr, String>,
    query: &str,
) -> Option<Hit> {
    rank_with_mode(id, n, terms, query, EvalMode::Summary)
}
pub(super) fn rank_with_limit(
    id: usize,
    n: &Node,
    terms: &Result<Expr, String>,
    query: &str,
    limit: usize,
) -> Option<Hit> {
    let mode = if limit == 0 {
        EvalMode::Exists
    } else {
        EvalMode::Spans(limit)
    };
    rank_with_mode(id, n, terms, query, mode)
}
fn rank_with_mode(
    id: usize,
    n: &Node,
    terms: &Result<Expr, String>,
    query: &str,
    mode: EvalMode,
) -> Option<Hit> {
    let mut matches = terms
        .as_ref()
        .ok()?
        .evaluate(n, Area::Everywhere { fuzzy: true }, mode)?;
    matches.spans.sort_unstable_by_key(|s| s.start);
    if let Some(first) = matches.spans.first() {
        matches.first = Some(first.clone());
    }
    let rank = matches.cost
        + if query == n.title.to_lowercase() || query == n.search {
            -10000
        } else {
            n.title.len() as i64
        };
    Some(Hit {
        id,
        rank,
        offset: matches.first.as_ref().map(|m| m.start),
        matches,
    })
}
