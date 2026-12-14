use percent_encoding::percent_decode_str;
use std::ops::Range;

/// Only the destination path, excluding wrappers, alias, title and fragment.
/// Offsets are bytes in the supplied source, even for CRLF and UTF-8 BOM input.
pub struct LinkSpan {
    pub reference: super::Reference,
    pub span: Range<usize>,
}

pub fn editable_links(source: &str) -> Vec<LinkSpan> {
    use pulldown_cmark::{Event, Parser, Tag};
    // Mask code before scanning so comment markers inside multiline code
    // cannot absorb subsequent prose. Keep every original byte offset.
    let mut masked = std::borrow::Cow::Borrowed(source);
    for (event, range) in Parser::new(source).into_offset_iter() {
        if matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_))) {
            let blank: String = source[range.clone()]
                .bytes()
                .map(|b| if b == b'\n' { '\n' } else { ' ' })
                .collect();
            masked.to_mut().replace_range(range, &blank);
        }
    }
    let mut links = Vec::new();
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
    links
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
    fn escaped_closing_delimiters_and_fragment_characters() {
        let source = r"[[skip\]] [skip\](x.md) [yes](a\#b.md#Heading)";
        let links = editable_links(source);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].reference.target, "a#b.md");
        assert_eq!(&source[links[0].span.clone()], r"a\#b.md");
    }
}
