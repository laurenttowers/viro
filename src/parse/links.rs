use percent_encoding::percent_decode_str;
pub fn line(
    l: &str,
    base: usize,
    out: &mut Vec<super::Reference>,
    tags: &mut Vec<String>,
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
                    if !target.is_empty() && !target.contains(['[', ']']) {
                        out.push(super::Reference {
                            wiki: true,
                            target: target.into(),
                            offset: base + i,
                        })
                    }
                    i += raw.len() + 4;
                    continue;
                }
            }
            b'[' => {
                if let Some(end) = l[i..].find("](") {
                    let start = i + end + 2;
                    if !l[i + 1..start - 2].contains(['[', ']']) {
                        let mut depth = 1;
                        for j in start..b.len() {
                            match b[j] {
                                b'(' => depth += 1,
                                b')' => depth -= 1,
                                _ => {}
                            }
                            if depth == 0 {
                                let raw = l[start..j]
                                    .trim()
                                    .split(" \"")
                                    .next()
                                    .unwrap()
                                    .trim_matches(['<', '>'])
                                    .split('#')
                                    .next()
                                    .unwrap();
                                if !raw.is_empty()
                                    && !raw.ends_with('/')
                                    && !raw.contains(':')
                                    && !raw.starts_with("//")
                                {
                                    out.push(super::Reference {
                                        wiki: false,
                                        target: percent_decode_str(raw)
                                            .decode_utf8_lossy()
                                            .into_owned(),
                                        offset: base + i,
                                    })
                                }
                                i = j;
                                break;
                            }
                        }
                    }
                }
            }
            b'#' if !heading && (i == 0 || b[i - 1].is_ascii_whitespace()) => {
                let t: String = l[i + 1..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || "-_/".contains(*c))
                    .collect();
                if t.chars().any(|c| !c.is_numeric()) {
                    tags.push(t)
                }
            }
            _ => {}
        }
        i += 1
    }
}
