use percent_encoding::percent_decode_str;
use std::ops::Range;

/// Only the destination path, excluding wrappers, alias, title and fragment.
/// Offsets are bytes in the supplied source, even for CRLF and UTF-8 BOM input.
pub struct LinkSpan {
    pub reference: super::Reference,
    pub span: Range<usize>,
}

pub fn editable_links(source: &str) -> Vec<LinkSpan> {
    move_links(source).0
}

/// Return unspliceable destinations separately so a move can fail closed.
pub fn move_links(source: &str) -> (Vec<LinkSpan>, Vec<super::Reference>) {
    use pulldown_cmark::{Event, Parser, Tag};
    use std::sync::LazyLock;
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?is)<!--.*?(?:-->|\z)|</?([a-z][\w:-]*)(?:\s(?:[^"'>]|"[^"]*"|'[^']*')*)?/?>"#,
        )
        .expect("HTML tag pattern")
    });
    static ATTR: LazyLock<regex::Regex> = LazyLock::new(|| {
        // Consume all values so text inside another quoted attribute is inert.
        regex::Regex::new(r#"\s([^\s=<>]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
            .expect("HTML link attribute pattern")
    });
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
    for (_, def) in parser.reference_definitions().iter() {
        let text = &source[def.span.clone()];
        let start = text
            .match_indices("]:")
            .find(|(i, _)| !escaped_at(text, *i))
            .and_then(|(i, _)| {
                let rest = text[i + 2..].trim_start();
                let rest = rest.strip_prefix('<').unwrap_or(rest);
                rest.starts_with(def.dest.as_ref())
                    .then_some(def.span.end - rest.len())
            });
        report(def.span.start, &def.dest, start);
        mask(&mut masked, def.span.clone());
    }
    // Mask code before scanning so comment markers inside multiline code
    // cannot absorb subsequent prose. Keep every original byte offset.
    let mut html = Vec::new();
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Html(_) | Event::InlineHtml(_) => html.push(range),
            Event::Code(_) | Event::Start(Tag::CodeBlock(_)) => mask(&mut masked, range),
            _ => {}
        }
    }
    // Block HTML events can split a single comment or tag across many lines.
    let mut hidden = Vec::new();
    let mut code = None;
    if !html.is_empty() {
        for tag in TAG.captures_iter(&masked) {
            let full = tag.get(0).unwrap();
            let i = html.partition_point(|r| r.end <= full.start());
            if !html.get(i).is_some_and(|r| r.contains(&full.start())) {
                continue;
            }
            if let Some((start, name)) = code {
                if full.as_str().starts_with("</")
                    && tag
                        .get(1)
                        .is_some_and(|t| t.as_str().eq_ignore_ascii_case(name))
                {
                    hidden.push(start..full.end());
                    code = None;
                }
                continue;
            }
            hidden.push(full.range());
            let Some(name) = tag.get(1) else { continue };
            if !full.as_str().starts_with("</")
                && ["pre", "code", "script", "style"]
                    .iter()
                    .any(|n| name.as_str().eq_ignore_ascii_case(n))
            {
                code = Some((full.start(), name.as_str()));
            }
            for cap in ATTR.captures_iter(full.as_str()) {
                if cap[1].eq_ignore_ascii_case("href") || cap[1].eq_ignore_ascii_case("src") {
                    let dest = cap.iter().skip(2).flatten().next().unwrap();
                    let offset = full.start() + dest.start();
                    report(offset, dest.as_str(), Some(offset));
                }
            }
        }
    }
    if let Some((start, _)) = code {
        hidden.push(start..source.len());
    }
    for range in hidden {
        mask(&mut masked, range);
    }
    let mut comment = Some(false);
    let mut base = 0;
    for line in masked.split_inclusive('\n') {
        scan_line(
            line,
            base,
            |reference, span| {
                if source.get(span.clone()) == Some(&masked[span.clone()]) {
                    links.push(LinkSpan { reference, span });
                }
            },
            None,
            &mut comment,
        );
        base += line.len();
    }
    links.sort_unstable_by_key(|l| l.span.start);
    manual.sort_unstable_by_key(|r| r.offset);
    (links, manual)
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
                                    && !raw.ends_with('/')
                                    && !raw.contains(':')
                                    && !raw.starts_with("//")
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
            "<code><img src='code.md'>[[no]]</code>\n</div>\n\n[[yes]]",
        );
        let (links, manual) = move_links(text);
        assert!(manual.is_empty());
        assert_eq!(
            links
                .iter()
                .map(|l| &text[l.span.clone()])
                .collect::<Vec<_>>(),
            ["old.md", "some%20note.md", "old.md", "old.md", "yes"]
        );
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
