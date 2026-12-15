use percent_encoding::percent_decode_str;
use std::ops::Range;
use std::sync::LazyLock;

static ENTITY: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"&(?:#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[a-zA-Z][a-zA-Z0-9]+;)")
        .expect("HTML character reference")
});

/// Only the destination path, excluding wrappers, alias, title and fragment.
/// Offsets are bytes in the supplied source, even for CRLF and UTF-8 BOM input.
pub struct LinkSpan {
    pub reference: super::Reference,
    pub span: Range<usize>,
}

pub fn editable_links(source: &str) -> Vec<LinkSpan> {
    scan_move_links(source).links
}

/// Source ranges for literal edit warnings, including URLs that never
/// participate in vault moves. Keep aliases, titles and fragments out.
pub fn link_target_spans(source: &str) -> impl Iterator<Item = Range<usize>> {
    let mut spans = Vec::new();
    scan_source_links(source, Some(&mut spans));
    spans.sort_unstable_by_key(|r| r.start);
    spans.into_iter()
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Markdown,
    Html,
    Autolink,
}

/// Identify separators in a single pass over the original bytes. Percent
/// escapes are path data, and an expanded entity never starts a new entity.
fn fragment_start(dest: &str, kind: Destination) -> Option<usize> {
    if kind == Destination::Autolink {
        return dest.find('#');
    }
    static TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"&num;|&#(?:[0-9]+|[xX][0-9a-fA-F]+);?|#").expect("fragment token")
    });
    TOKEN.find_iter(dest).find_map(|m| {
        let token = m.as_str();
        let escaped = kind == Destination::Markdown && escaped_at(dest, m.start());
        let Some(number) = token.strip_prefix("&#") else {
            return (!escaped).then_some(m.start());
        };
        let number = number.trim_end_matches(';');
        let (digits, radix, limit) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16, 6),
            None => (number, 10, 7),
        };
        // CommonMark requires a semicolon and limits numeric references.
        // Otherwise the '#' after '&' is a literal fragment separator.
        if kind == Destination::Markdown
            && (escaped || !token.ends_with(';') || digits.len() > limit)
        {
            return Some(m.start() + 1);
        }
        (u32::from_str_radix(digits, radix) == Ok(35)).then_some(m.start())
    })
}

fn warn_target(spans: &mut Vec<Range<usize>>, start: usize, dest: &str, kind: Destination) {
    let end = fragment_start(dest, kind).unwrap_or(dest.len());
    if end != 0 {
        spans.push(start..start + end);
    }
}

/// The parser already bounded the link or definition. Only isolate its
/// destination from optional angle brackets, whitespace and the title.
fn warn_markdown(spans: &mut Vec<Range<usize>>, end: usize, tail: &str, quote_depth: usize) {
    let mut tail = tail.trim_start_matches([' ', '\t']);
    if tail.starts_with(['\n', '\r']) {
        tail = tail.trim_start_matches([' ', '\t', '\n', '\r']);
        for _ in 0..quote_depth {
            let Some(rest) = tail.strip_prefix('>') else {
                break;
            };
            tail = rest.trim_start_matches([' ', '\t']);
        }
    }
    let (rest, len) = if let Some(rest) = tail.strip_prefix('<') {
        let close = rest.match_indices('>').find(|(i, _)| !escaped_at(rest, *i));
        (rest, close.map_or(rest.len(), |(i, _)| i))
    } else {
        (
            tail,
            tail.find([' ', '\t', '\n', '\r']).unwrap_or(tail.len()),
        )
    };
    warn_target(spans, end - rest.len(), &rest[..len], Destination::Markdown);
}

/// Return unspliceable destinations separately so a move can fail closed.
pub fn move_links(source: &str) -> (Vec<LinkSpan>, Vec<super::Reference>) {
    let MoveLinks {
        links,
        mut manual,
        ambiguous,
    } = scan_move_links(source);
    manual.extend(ambiguous);
    manual.sort_unstable_by_key(|r| r.offset);
    (links, manual)
}

/// A manual destination can be resolved but not spliced. Ambiguous HTML
/// requires review if the note could be affected, even when lookup fails.
pub struct MoveLinks {
    pub links: Vec<LinkSpan>,
    pub manual: Vec<super::Reference>,
    pub ambiguous: Vec<super::Reference>,
}

pub fn scan_move_links(source: &str) -> MoveLinks {
    scan_source_links(source, None)
}

fn scan_source_links(source: &str, mut warnings: Option<&mut Vec<Range<usize>>>) -> MoveLinks {
    use pulldown_cmark::{Event, LinkType, Parser, Tag, TagEnd};
    let parser = Parser::new(source);
    let mut manual = Vec::new();
    let mut links = Vec::new();
    let mut report = |offset, dest: &str, start: Option<usize>| {
        let raw = dest.split(['#', '?']).next().unwrap_or_default().trim();
        if !raw.is_empty() && !raw.contains(':') && !raw.starts_with("//") {
            let reference = super::Reference {
                offset,
                wiki: false,
                target: percent_decode_str(raw).decode_utf8_lossy().into_owned(),
            };
            if let Some(start) = start.filter(|_| !raw.contains(['\r', '\n'])) {
                let start = start + dest.len() - dest.trim_start().len();
                links.push(LinkSpan {
                    reference,
                    span: start..start + raw.len(),
                });
            } else {
                manual.push(reference);
            }
        }
    };
    let mut masked = std::borrow::Cow::Borrowed(source);
    let mut definitions = Vec::new();
    for (_, def) in parser.reference_definitions().iter() {
        let text = &source[def.span.clone()];
        let tail = text
            .match_indices("]:")
            .find(|(i, _)| !escaped_at(text, *i))
            .map(|(i, _)| &text[i + 2..]);
        if warnings.is_some() {
            if let Some(tail) = tail {
                definitions.push((def.span.end, tail));
            }
        } else {
            let start = tail.and_then(|tail| {
                let rest = tail.trim_start();
                let rest = rest.strip_prefix('<').unwrap_or(rest);
                rest.starts_with(def.dest.as_ref())
                    .then_some(def.span.end - rest.len())
            });
            report(def.span.start, &def.dest, start);
        }
        mask(&mut masked, def.span.clone());
    }
    // Mask code before scanning so comment markers inside multiline code
    // cannot absorb subsequent prose. Keep every original byte offset.
    let mut html = Vec::new();
    let mut previous_end = 0;
    let mut quote_depth = 0;
    let mut quote_boundaries = Vec::new();
    for (event, range) in parser.into_offset_iter() {
        let end = range.end;
        match (event, warnings.as_deref_mut()) {
            (Event::Start(Tag::BlockQuote(_)), Some(_)) => {
                quote_depth += 1;
                if !definitions.is_empty() {
                    quote_boundaries.push((range.start, quote_depth));
                }
            }
            (Event::End(TagEnd::BlockQuote(_)), Some(_)) => {
                quote_depth -= 1;
                if !definitions.is_empty() {
                    quote_boundaries.push((end, quote_depth));
                }
            }
            // Individual Html events omit container prefixes and CR bytes.
            // Use the whole block range so comments can span those gaps.
            (Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_), _) => html.push(range),
            (
                Event::Start(Tag::Link {
                    link_type: LinkType::Autolink | LinkType::Email,
                    ..
                }),
                Some(spans),
            ) => {
                let start = range.start + 1;
                warn_target(spans, start, &source[start..end - 1], Destination::Autolink);
            }
            (Event::End(TagEnd::Link | TagEnd::Image), Some(spans))
                if source[..end].ends_with(')') =>
            {
                // The last child ends at the close of the label, even when
                // it's another image. Empty labels have only the start event.
                let label = if previous_end == end {
                    range.start
                } else {
                    previous_end
                };
                if let Some(i) = source[label..end - 1].find("](") {
                    let close = label + i;
                    warn_markdown(spans, end - 1, &source[close + 2..end - 1], quote_depth);
                    // Hide both delimiters so the fallback scan skips the title
                    // and doesn't search the rest of the line for a closing ](.
                    let open = range.start + usize::from(source[range].starts_with('!'));
                    mask(&mut masked, open..open + 1);
                    mask(&mut masked, close..end);
                }
            }
            (Event::Code(_) | Event::Start(Tag::CodeBlock(_)), _) => mask(&mut masked, range),
            _ => {}
        }
        previous_end = end;
    }
    // Definitions have source spans but no inline events. Look up their
    // enclosing block quotes using the same parser boundaries as links.
    if let Some(spans) = &mut warnings {
        for (end, tail) in definitions {
            let i = quote_boundaries.partition_point(|&(pos, _)| pos <= end - tail.len());
            let depth = quote_boundaries[..i].last().map_or(0, |&(_, depth)| depth);
            warn_markdown(spans, end, tail, depth);
        }
    }
    let mut ambiguous = Vec::new();
    let hidden = scan_html(&masked, html, |offset, dest, parsed| {
        if let Some(spans) = &mut warnings {
            if parsed {
                let value = dest.trim();
                warn_target(
                    spans,
                    offset + dest.len() - dest.trim_start().len(),
                    value,
                    Destination::Html,
                );
            }
            return;
        }
        if parsed {
            // A numeric entity contains '#'. Decode before splitting off the
            // fragment, but never splice decoded offsets into encoded text.
            let encoded = ENTITY.find(dest).is_some_and(|m| {
                let prefix = dest[..m.start()].trim_start();
                !prefix.contains([':', '?', '#']) && !prefix.starts_with("//")
            });
            if !encoded {
                return report(offset, dest, Some(offset));
            }
            let mut known = true;
            let decoded = ENTITY.replace_all(dest, |cap: &regex::Captures<'_>| {
                let entity = &cap[0];
                let mut value = String::new();
                for event in Parser::new(entity) {
                    if let Event::Text(text) = event {
                        value.push_str(&text);
                    }
                }
                known &= !value.is_empty() && value != entity;
                value
            });
            if known {
                return report(offset, &decoded, None);
            }
        }
        ambiguous.push(super::Reference {
            offset,
            wiki: false,
            target: dest.to_owned(),
        });
    });
    for range in hidden {
        mask(&mut masked, range);
    }
    // Real comments are masked. A literal "<!--" in prose must not start one.
    let mut comment = None;
    let mut base = 0;
    for line in masked.split_inclusive('\n') {
        scan_line(
            line,
            base,
            warnings.is_some(),
            |reference, span| {
                if source.get(span.clone()) == Some(&masked[span.clone()]) {
                    if let Some(spans) = &mut warnings {
                        spans.push(span);
                    } else {
                        links.push(LinkSpan { reference, span });
                    }
                }
            },
            None,
            &mut comment,
        );
        base += line.len();
    }
    links.sort_unstable_by_key(|l| l.span.start);
    manual.sort_unstable_by_key(|r| r.offset);
    MoveLinks {
        links,
        manual,
        ambiguous,
    }
}

// Markdown prose must never consume a later HTML event, but one block tag
// or comment can span several lines.
fn scan_html(
    source: &str,
    html: Vec<Range<usize>>,
    mut report: impl FnMut(usize, &str, bool),
) -> Vec<Range<usize>> {
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?is)<!--.*?(?:-->|\z)|</?([a-z][\w:-]*)(?:\s(?:[^"'<>]|"[^"]*"|'[^']*')*)?/?>"#,
        )
        .expect("HTML tag pattern")
    });
    static ATTR: LazyLock<regex::Regex> = LazyLock::new(|| {
        // Consume all values so text inside another quoted attribute is inert.
        regex::Regex::new(r#"\s([^\s=<>]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
            .expect("HTML link attribute pattern")
    });
    static SUSPECT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:[\w:-]*href|src|srcset|poster|data|formaction)\s*=")
            .expect("HTML link attribute")
    });
    static END: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)</(script|style|textarea|title)\s*>")
            .expect("protected HTML closing tag")
    });
    let mut hidden = Vec::new();
    for range in html {
        let block = &source[range.clone()];
        let mut pos = 0;
        while pos < block.len() {
            let tag = TAG.captures_at(block, pos);
            let full = tag.as_ref().and_then(|cap| cap.get(0));
            let gap = &block[pos..full.map_or(block.len(), |m| m.start())];
            if let Some(attr) = SUSPECT.find(gap) {
                report(range.start + pos + attr.start(), gap.trim(), false);
            }
            let (Some(tag), Some(full)) = (tag, full) else {
                break;
            };
            pos = full.end();
            let start = range.start + full.start();
            let Some(name) = tag.get(1) else {
                if !full.as_str()[4..].ends_with("-->") {
                    report(start, "<!--", false);
                }
                hidden.push(start..range.start + pos);
                continue;
            };
            let mut tail = 0;
            for cap in ATTR.captures_iter(full.as_str()) {
                let attr = cap.get(0).expect("attribute");
                if SUSPECT.is_match(&full.as_str()[tail..attr.start()]) {
                    report(start + tail, full.as_str(), false);
                }
                tail = attr.end();
                if SUSPECT
                    .find(attr.as_str().trim_start())
                    .is_some_and(|m| m.start() == 0)
                {
                    let dest = cap
                        .iter()
                        .skip(2)
                        .flatten()
                        .next()
                        .expect("attribute value");
                    // Lists such as srcset cannot be spliced as a single URL.
                    let single =
                        cap[1].eq_ignore_ascii_case("href") || cap[1].eq_ignore_ascii_case("src");
                    report(start + dest.start(), dest.as_str(), single);
                }
            }
            if SUSPECT.is_match(&full.as_str()[tail..]) {
                report(start + tail, full.as_str(), false);
            }
            // Raw text may contain comment openers and apparent tags. Only
            // a matching close in this parser event can bound it safely.
            if !full.as_str().starts_with("</")
                && ["script", "style", "textarea", "title"]
                    .iter()
                    .any(|n| name.as_str().eq_ignore_ascii_case(n))
            {
                if let Some(end) = END
                    .captures_iter(&block[pos..])
                    .find(|cap| cap[1].eq_ignore_ascii_case(name.as_str()))
                {
                    pos += end.get(0).expect("closing tag").end();
                } else {
                    report(start, full.as_str(), false);
                    pos = block.len();
                }
            }
            hidden.push(start..range.start + pos);
        }
    }
    hidden
}

fn mask(source: &mut std::borrow::Cow<'_, str>, range: Range<usize>) {
    let blank: String = source[range.clone()]
        .bytes()
        .map(|b| if b == b'\n' { '\n' } else { ' ' })
        .collect();
    source.to_mut().replace_range(range, &blank);
}

pub fn line(
    l: &str,
    base: usize,
    out: &mut Vec<super::Reference>,
    tags: &mut Vec<String>,
    comment: &mut Option<bool>,
) {
    scan_line(
        l,
        base,
        false,
        |reference, _| out.push(reference),
        Some(tags),
        comment,
    );
}

fn escaped_at(text: &str, pos: usize) -> bool {
    text.as_bytes()[..pos]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}

fn scan_line(
    l: &str,
    base: usize,
    include_external: bool,
    mut emit: impl FnMut(super::Reference, Range<usize>),
    mut tags: Option<&mut Vec<String>>,
    comment: &mut Option<bool>,
) {
    let b = l.as_bytes();
    let mut i = 0;
    let heading = l.trim_start_matches('#').starts_with(' ');
    while i < b.len() {
        if *comment == Some(true) {
            let Some(end) = b[i..].windows(3).position(|w| w == b"-->") else {
                return;
            };
            i += end + 3;
            *comment = Some(false);
            continue;
        }
        match b[i] {
            b'\\' if b.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                i += 2;
                continue;
            }
            b'<' if comment.is_some() && b[i..].starts_with(b"<!--") => {
                *comment = Some(true);
                i += 4;
                continue;
            }
            b'`' => {
                let n = b[i..].iter().take_while(|&&x| x == 96).count();
                i += n;
                if let Some((j, _)) = l[i..]
                    .match_indices(&"`".repeat(n))
                    .find(|(j, _)| b.get(i + j + n) != Some(&96) && (*j == 0 || b[i + j - 1] != 96))
                {
                    i += j + n
                }
                continue;
            }
            b'[' if b.get(i + 1) == Some(&b'[') => {
                if let Some((raw, _)) = l[i + 2..].split_once("]]") {
                    // A table escapes the alias delimiter. Neither aliases nor subpaths name a file.
                    let target = raw
                        .split(['|', '#', '^'])
                        .next()
                        .unwrap()
                        .trim_end_matches('\\')
                        .trim();
                    if !target.is_empty()
                        && !target.contains(['[', ']'])
                        && !escaped_at(raw, raw.len())
                    {
                        let start = base + i + 2 + raw.len() - raw.trim_start().len();
                        emit(
                            super::Reference {
                                wiki: true,
                                target: target.into(),
                                offset: base + i,
                            },
                            start..start + target.len(),
                        )
                    }
                    i += raw.len() + 4;
                    continue;
                }
            }
            b'[' => {
                if let Some(end) = l[i..].find("](") {
                    let start = i + end + 2;
                    if !escaped_at(l, start - 2) && !l[i + 1..start - 2].contains(['[', ']']) {
                        let mut depth = 1;
                        let mut escaped = false;
                        for j in start..b.len() {
                            if escaped {
                                escaped = false;
                                continue;
                            }
                            match b[j] {
                                b'\\' => escaped = true,
                                b'(' => depth += 1,
                                b')' => depth -= 1,
                                _ => {}
                            }
                            if depth == 0 {
                                let dest = l[start..j].trim();
                                let path = if let Some(inner) = dest.strip_prefix('<') {
                                    let Some((path, _)) = inner.split_once('>') else {
                                        break;
                                    };
                                    path
                                } else {
                                    dest.split(" \"")
                                        .next()
                                        .unwrap_or(dest)
                                        .split(" '")
                                        .next()
                                        .unwrap_or(dest)
                                };
                                let raw = path
                                    .match_indices('#')
                                    .find(|(idx, _)| !escaped_at(path, *idx))
                                    .map_or(path, |(idx, _)| &path[..idx]);
                                if !raw.is_empty()
                                    && (include_external
                                        || (!raw.ends_with('/')
                                            && !raw.contains(':')
                                            && !raw.starts_with("//")))
                                {
                                    let pos = base + start + l[start..j].len()
                                        - l[start..j].trim_start().len()
                                        + usize::from(dest.starts_with('<'));
                                    let unescaped = raw
                                        .replace("\\(", "(")
                                        .replace("\\)", ")")
                                        .replace("\\#", "#");
                                    emit(
                                        super::Reference {
                                            wiki: false,
                                            target: percent_decode_str(&unescaped)
                                                .decode_utf8_lossy()
                                                .into_owned(),
                                            offset: base + i,
                                        },
                                        pos..pos + raw.len(),
                                    )
                                }
                                i = j;
                                break;
                            }
                        }
                    }
                }
            }
            b'#' if tags.is_some() && !heading && (i == 0 || b[i - 1].is_ascii_whitespace()) => {
                let t: String = l[i + 1..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || "-_/".contains(*c))
                    .collect();
                if t.chars().any(|c| !c.is_numeric()) {
                    if let Some(tags) = &mut tags {
                        tags.push(t)
                    }
                }
            }
            _ => {}
        }
        i += 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editable_spans_preserve_markup_and_skip_protected_text() {
        let text = concat!(
            "\u{feff}é [[ A ]] [[A|Alias]] [[A#heading]] ![[A#^block|a]] [[A\\|table]]\r\n",
            "\\[[escaped]] \\[no](no.md) <!-- [[no]]\n[hidden](no.md) -->\n",
            "~~~\n[[no]]\n~~~\n",
            "`[[no]]` and `multiline\n[[no]]`\n\n    [[code]]\n\n",
            "[label](../a%20b.md#part \"title\") [x](<two words.md#frag>) [x](a\\)b.md)"
        );
        let links = editable_links(text);
        assert_eq!(
            links
                .iter()
                .map(|l| &text[l.span.clone()])
                .collect::<Vec<_>>(),
            [
                "A",
                "A",
                "A",
                "A",
                "A",
                "../a%20b.md",
                "two words.md",
                "a\\)b.md"
            ]
        );
        assert_eq!(links[5].reference.target, "../a b.md");
        assert_eq!(links[7].reference.target, "a)b.md");
        for l in links {
            assert_eq!(text.as_bytes()[l.reference.offset], b'[');
        }
    }

    #[test]
    fn definitions_and_html_preserve_wrappers_and_ignore_comments_and_code() {
        let text = concat!(
            "[foo]: old.md#here \"title\"\n\n",
            "[bar]:\n  <some%20note.md>\n\n",
            "`<img src='inline.md'>`\n\n~~~\n[x]: fenced.md\n~~~\n\n",
            "<div>\n<!--\n<a href='comment.md'>\n-->\n",
            "<img alt=\" src='fake.md'\" SRC=old.md?download=1>\n",
            "<a\n href = 'old.md#foo'>ok</a>\n",
            "<code><img src='code.md'>[[live]]</code>\n</div>\n\n[[yes]]",
        );
        let (links, manual) = move_links(text);
        assert!(manual.is_empty());
        assert_eq!(
            links
                .iter()
                .map(|l| &text[l.span.clone()])
                .collect::<Vec<_>>(),
            [
                "old.md",
                "some%20note.md",
                "old.md",
                "old.md",
                "code.md",
                "live",
                "yes"
            ]
        );
    }

    #[test]
    fn pre_and_code_contain_live_markup() {
        for text in [
            "<code>[x](Old.md)</code>",
            "<pre>\n<a href=\"Old.md\">x</a>\n</pre>",
        ] {
            let scan = scan_move_links(text);
            assert!(scan.ambiguous.is_empty());
            assert_eq!(scan.links.len(), 1, "{text}");
            assert_eq!(&text[scan.links[0].span.clone()], "Old.md");
        }
    }

    #[test]
    fn html_mentions_never_mask_links_in_later_parser_events() {
        for name in ["code", "pre", "title", "textarea", "script", "style"] {
            for (prefix, ambiguous) in [
                (
                    format!("Use the <{name}> element."),
                    !matches!(name, "pre" | "code"),
                ),
                (format!("Use the `<{name}>` element."), false),
                (format!("~~~html\n<{name}>\n~~~"), false),
            ] {
                let text = format!(
                    "{prefix}\n\nSee [x](Old.md) and [[Old]] and <a href=\"Old.md\">y</a> \
                     <img src='Old.md'>\n\n[ref]: Old.md"
                );
                let scan = scan_move_links(&text);
                assert_eq!(
                    scan.links
                        .iter()
                        .map(|l| &text[l.span.clone()])
                        .collect::<Vec<_>>(),
                    ["Old.md", "Old", "Old.md", "Old.md", "Old.md"],
                    "{prefix}"
                );
                assert_eq!(!scan.ambiguous.is_empty(), ambiguous, "{prefix}");
            }
        }
    }

    #[test]
    fn unterminated_raw_html_is_ambiguous_only_within_its_block() {
        let scan = scan_move_links("<script>\nlet x = 1;\n\n[[Old]]");
        assert!(scan.links.is_empty());
        assert_eq!(scan.ambiguous.len(), 1);
        assert_eq!(scan.ambiguous[0].offset, 0);

        let text = "> <script>\r\n> [[inside]]\r\n\r\n[[Old]]";
        let scan = scan_move_links(text);
        assert_eq!(scan.ambiguous.len(), 1);
        assert_eq!(scan.links.len(), 1);
        assert_eq!(&text[scan.links[0].span.clone()], "Old");
    }

    #[test]
    fn generated_prefixes_preserve_trailing_wikilink_or_require_review() {
        let prefixes = [
            "",
            "é",
            "Use <code>",
            "<pre>",
            "<sCrIpT>",
            "<style>",
            "<textarea>",
            "<title>",
            "<!--",
            "<div>\n<script>",
            "`<style>`",
            "~~~\n<pre>\n~~~",
            "> <script>",
            "<script><!--</script>",
            "<!-- <title> -->",
        ];
        for a in prefixes {
            for b in prefixes {
                for sep in ["\n\n", "\r\n\r\n"] {
                    let text = format!("{a}{sep}{b}{sep}[[Old]]");
                    let scan = scan_move_links(&text);
                    assert!(
                        !scan.ambiguous.is_empty()
                            || scan.links.iter().any(|l| l.reference.wiki
                                && l.reference.target == "Old"
                                && l.span == (text.len() - 5..text.len() - 2)),
                        "{text:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn prose_openers_do_not_consume_later_html_or_markdown() {
        for prefix in ["if a <b then ", "n <k and ", "literal <!-- here "] {
            let text = format!("{prefix}<a href=\"Old.md\">see</a> <img src='Old.md'> [[Old]]");
            let (links, manual) = move_links(&text);
            assert!(manual.is_empty());
            assert_eq!(
                links
                    .iter()
                    .map(|l| &text[l.span.clone()])
                    .collect::<Vec<_>>(),
                ["Old.md", "Old.md", "Old"],
                "{text}"
            );
        }
    }

    #[test]
    fn multiline_html_comments_ignore_markdown_container_prefixes_and_crlf() {
        let text = "> <!--\r\n> <a href='hidden.md'>[[hidden]]</a>\r\n> -->\r\n\r\n<a href='visible.md'>ok</a>";
        let (links, manual) = move_links(text);
        assert!(manual.is_empty());
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].reference.target, "visible.md");
    }

    #[test]
    fn html_entities_need_review_and_raw_text_is_inert() {
        let unresolved = scan_move_links("<img src='Old&#46md'>");
        assert_eq!(unresolved.ambiguous.len(), 1);
        for element in ["textarea", "title", "script", "style"] {
            let text = format!(
                "<{element}>\n<a href='ignore.md'>[[ignore]]</a>\n</{element}>\n\n\
                 <a href='Old&#46;md'>see</a> <img src='a&amp;b.md'> <img src='ok.md'>"
            );
            let (links, manual) = move_links(&text);
            assert_eq!(links.len(), 1, "{element}");
            assert_eq!(&text[links[0].span.clone()], "ok.md");
            assert_eq!(manual.len(), 2);
            assert_eq!(manual[0].target, "Old.md");
            assert_eq!(manual[1].target, "a&b.md");
        }
    }

    #[test]
    fn nested_fences_and_indented_blocks_are_not_move_targets() {
        let source =
            "> ~~~\n> [[quoted]]\n> ~~~\n\n- item\n\n  ~~~\n  [[fenced]]\n  ~~~\n\n      [[indented]]\n\n[[yes]]";
        let links = editable_links(source);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].reference.target, "yes");
    }

    #[test]
    fn escaped_closing_delimiters_and_fragment_characters() {
        let source = r"[[skip\]] [skip\](x.md) [yes](a\#b.md#Heading)";
        let links = editable_links(source);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].reference.target, "a#b.md");
        assert_eq!(&source[links[0].span.clone()], r"a\#b.md");
    }
}
