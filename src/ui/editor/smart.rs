use super::{byte, range, Editor};
use pulldown_cmark::{Event as Md, Options, Parser, Tag};

fn continuation(text: &str, at: usize) -> Option<(usize, String)> {
    if text.len() > 128 * 1024 || (at != text.len() && text.as_bytes().get(at) != Some(&b'\n')) {
        return None;
    }
    let line = text.get(..at)?.rsplit('\n').next()?;
    let base = at - line.len();
    let mut rest = line.trim_start_matches([' ', '\t']);
    let mut quote = None;
    while let Some(after) = rest.strip_prefix('>') {
        quote = Some(at - rest.len());
        rest = after.trim_start_matches([' ', '\t']);
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let item = matches!(
        (digits, rest.as_bytes().get(digits).copied()),
        (0, Some(b'-' | b'+' | b'*')) | (1..=9, Some(b'.' | b')'))
    ) && matches!(rest.as_bytes().get(digits + 1), Some(b' ' | b'\t'));
    let marker = if item { at - rest.len() } else { quote? };
    if text.starts_with("---\n") {
        let (_, body) = crate::parse::frontmatter(text)?;
        if base < text.len() - body.len() {
            return None;
        }
    }
    let mut confirmed = false;
    let options = Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    for (event, span) in Parser::new_ext(text, options).into_offset_iter() {
        if span.end <= marker || span.start >= at {
            continue;
        }
        match event {
            Md::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Table(_)) | Md::Rule => {
                return None
            }
            Md::Start(Tag::Item) if item && (base..=marker).contains(&span.start) => {
                confirmed = true
            }
            Md::Start(Tag::BlockQuote(_)) if !item && span.contains(&marker) => confirmed = true,
            _ => {}
        }
    }
    if !confirmed {
        return None;
    }
    let mut next = format!("\n{}", &text[base..at - rest.len()]);
    if item {
        if digits > 0 {
            let value = rest[..digits].parse::<u32>().ok()? + 1;
            if value > 999_999_999 {
                return None;
            }
            next.push_str(&format!("{value:0digits$}"));
        }
        next.push(rest.as_bytes()[digits] as char);
        let after = &rest[digits + 1..];
        rest = after.trim_start_matches([' ', '\t']);
        next.push_str(&after[..after.len() - rest.len()]);
        if matches!(rest.get(..3), Some("[ ]" | "[x]" | "[X]"))
            && (rest.len() == 3 || rest[3..].starts_with([' ', '\t']))
        {
            let after = &rest[3..];
            rest = after.trim_start_matches([' ', '\t']);
            next.push_str("[ ]");
            next.push_str(&after[..after.len() - rest.len()]);
        }
    }
    Some(if rest.is_empty() {
        (marker, String::new())
    } else {
        (at, next)
    })
}

impl Editor {
    pub(super) fn enter(&mut self, text: &mut String, after_input: bool) -> bool {
        let sel = self.sel.as_sorted_char_range();
        let end = byte(text, sel.end);
        let edit = if sel.is_empty() {
            continuation(text, end)
        } else {
            None
        };
        let (from, insert) = match edit {
            Some(edit) => edit,
            None if after_input => (byte(text, sel.start), "\n".to_owned()),
            None => return false,
        };
        let caret = text[..from].chars().count() + insert.chars().count();
        let next = range(caret, caret);
        let changed = &text[from..end] != insert.as_str();
        if changed {
            self.history.record((text.clone(), self.sel), next, None);
            text.replace_range(from..end, &insert);
        }
        self.sel = next;
        self.reveal = true;
        changed
    }
}
