//! Byte-preserving edits of simple YAML frontmatter scalars.
//!
//! Nothing here reserializes YAML. A property is writable only when its value is
//! a single-line plain, single-quoted or double-quoted scalar whose exact byte
//! span is known. Every other byte of the file (comments, order, spacing, line
//! endings, an optional BOM and the body) is copied through unchanged. Anything
//! that cannot be span-replaced safely is reported as read-only with a reason.
//!
//! The block opens with `---` and closes at the first `---` line, exactly as the
//! index reads it (`parse::frontmatter`), so a write always targets the field
//! that collections and the inspector show.
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Fields Viro computes itself. Collections resolve these names before
/// frontmatter, so writing them to a file would never change what is shown.
const COMPUTED: [&str; 12] = [
    "Title",
    "Path",
    "Domain",
    "Tags",
    "Words",
    "Incoming",
    "Outgoing",
    "Degree",
    "Conflict",
    "Created",
    "Modified",
    "Properties",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quote {
    Plain,
    Single,
    Double,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Scalar {
    /// Exact bytes replaced by an edit. An empty value has a zero-length span
    /// at the end of its line, so the separator bytes after the colon stay.
    pub span: Range<usize>,
    pub quote: Quote,
    /// The decoded value.
    pub text: String,
    /// The value needs one space after the colon (`key:` with nothing after it).
    pad: bool,
    empty: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    WritableScalar(Scalar),
    ReadOnly(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Property {
    pub key: String,
    pub kind: Kind,
    /// Byte offset of this property's `key:` line, its identity in the source.
    pub line: usize,
    /// The value as written after the colon, without surrounding blanks.
    pub raw: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FrontmatterScan {
    /// The file opens with a `---` frontmatter delimiter.
    pub present: bool,
    /// Top-level properties in file order, duplicates included.
    pub properties: Vec<Property>,
    /// A problem that makes every write to this file unsafe.
    pub issue: Option<&'static str>,
    /// Byte offset after an optional UTF-8 BOM.
    start: usize,
    /// Byte offset of the closing delimiter line.
    close: usize,
    /// Line ending used by the file's first line.
    newline: &'static str,
    /// Names that appear as nested keys: indented, list items or flow maps.
    nested: HashSet<String>,
    /// First property index for each decoded key.
    index: HashMap<String, usize>,
    /// Top-level names with invisible or unusual spacing, as they look on
    /// screen. A new key that looks the same is never added beside them.
    lookalike: HashSet<String>,
}

/// A property value as it was when an edit started or a lane action was offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Expected {
    Absent,
    Text(String),
}

/// What a Kanban lane sees for one note's lane property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LaneField {
    /// No top-level property with this name.
    Absent,
    /// A writable scalar holding this decoded text.
    Text(String),
    /// A value that is shown but never written or offered as a destination.
    Other {
        label: Option<String>,
        reason: &'static str,
    },
}

impl LaneField {
    /// The value an action must still find before it may write.
    pub(super) fn expected(&self) -> Result<Expected, &'static str> {
        match self {
            Self::Absent => Ok(Expected::Absent),
            Self::Text(text) => Ok(Expected::Text(text.clone())),
            Self::Other { reason, .. } => Err(reason),
        }
    }
}

/// Reported when a value no longer matches what the user started from.
pub(super) const CHANGED: &str = "This property changed since you started editing.";

impl FrontmatterScan {
    fn find(&self, key: &str) -> Option<&Property> {
        self.index.get(key).map(|&i| &self.properties[i])
    }

    /// The property whose `key:` line starts at byte `line`.
    pub(super) fn at_line(&self, line: usize) -> Option<usize> {
        self.properties.binary_search_by_key(&line, |p| p.line).ok()
    }

    fn usable(&self) -> Result<(), &'static str> {
        if let Some(issue) = self.issue {
            return Err(issue);
        }
        if !self.present {
            return Err("This note has no frontmatter.");
        }
        Ok(())
    }

    /// The writable scalar for `key`, or the reason it cannot be written.
    pub(super) fn writable(&self, key: &str) -> Result<&Scalar, &'static str> {
        self.usable()?;
        match self.find(key).map(|p| &p.kind) {
            Some(Kind::WritableScalar(s)) => Ok(s),
            Some(Kind::ReadOnly(reason)) => Err(reason),
            None if self.nested.contains(key) => Err(NESTED),
            None => Err("This property is not in the note's frontmatter."),
        }
    }

    /// The writable scalar of property `i`, or the reason it cannot be written.
    pub(super) fn writable_at(&self, i: usize) -> Result<&Scalar, &'static str> {
        self.usable()?;
        match self.properties.get(i).map(|p| &p.kind) {
            Some(Kind::WritableScalar(s)) => Ok(s),
            Some(Kind::ReadOnly(reason)) => Err(reason),
            None => Err("This property is not in the note's frontmatter."),
        }
    }

    /// The top-level lane property `key`, never a nested key of the same name.
    pub(super) fn lane_field(&self, key: &str) -> LaneField {
        let label = || {
            self.find(key)
                .map(|p| p.raw.clone())
                .filter(|raw| !raw.is_empty())
        };
        if let Some(reason) = self.issue {
            return LaneField::Other {
                label: label(),
                reason,
            };
        }
        match self.find(key).map(|p| &p.kind) {
            None => LaneField::Absent,
            Some(Kind::WritableScalar(s)) => LaneField::Text(s.text.clone()),
            Some(Kind::ReadOnly(reason)) => LaneField::Other {
                label: label(),
                reason,
            },
        }
    }
}

pub(super) const NESTED: &str = "Nested or multi-line values are edited in the Markdown source.";
const LIST: &str = "Lists are edited in the Markdown source.";
const COMMENT: &str = "Values with an inline comment are edited in the Markdown source.";
const AMBIGUOUS: &str = "This value uses YAML syntax that can't be edited safely here.";
// Later lines may belong to the string, so no line after it can be trusted.
const UNCLOSED: &str =
    "A quoted value continues past its line, so this frontmatter is edited in the Markdown source.";
const DOTS: &str =
    "The frontmatter uses a `...` end marker, so it is edited in the Markdown source.";
const ESCAPED_KEY: &str = "A property name uses escapes Viro can't read, so this frontmatter is edited in the Markdown source.";
// A tag, anchor or other decoration hides a key's identity, so neither its
// absence nor its uniqueness can be proven.
const DECORATED: &str = "A property name uses YAML tags, anchors or other syntax Viro can't read, so this frontmatter is edited in the Markdown source.";
const ROOT_FLOW: &str =
    "The frontmatter is written as a flow map or list, so it is edited in the Markdown source.";
// Later lines may hold keys at any level, so nothing after it can be trusted.
const OPEN_FLOW: &str =
    "A list or map continues past its line, so this frontmatter is edited in the Markdown source.";
const COMPLEX: &str = "Complex YAML keys are edited in the Markdown source.";
const DUPLICATE: &str = "This property is listed more than once in the frontmatter.";
// `1`, `01` and `0x1` may all name the same key, so neither the identity nor
// the absence of such a name can be proven.
const TYPED_KEY: &str = "Property names that YAML may read as a number, date or other value are edited in the Markdown source.";
const UNCLEAR_KEY: &str = "Property names with invisible characters or unusual spacing are edited in the Markdown source.";
const LOOKALIKE: &str =
    "Another property name looks the same as this one, so it is edited in the Markdown source.";

fn line_body(raw: &str) -> &str {
    let line = raw.strip_suffix('\n').unwrap_or(raw);
    line.strip_suffix('\r').unwrap_or(line)
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// A decoded key, whether it was plain, and the byte index of its colon.
type KeyAt = (String, bool, usize);

/// Reads a `key:` at the start of `line`. `Err` marks a quoted key whose
/// escapes cannot be decoded, so its identity is unknown.
fn split_key(line: &str) -> Result<Option<KeyAt>, ()> {
    if let Some(quote) = line.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let Some(close) = closing_quote(line, quote) else {
            return Ok(None);
        };
        let rest = &line[close + 1..];
        if !rest.starts_with(':') || !rest[1..].chars().next().is_none_or(is_blank) {
            return Ok(None);
        }
        let key = decode_key(&line[1..close], quote).ok_or(())?;
        return Ok(Some((key, false, close + 1)));
    }
    let bytes = line.as_bytes();
    let colon = (0..bytes.len())
        .find(|&i| bytes[i] == b':' && bytes.get(i + 1).is_none_or(|&b| b == b' ' || b == b'\t'));
    // Only spaces and tabs separate a key from its colon; any other
    // character, even one that looks blank, is part of the name.
    Ok(colon.map(|colon| {
        (
            line[..colon].trim_end_matches(is_blank).to_owned(),
            true,
            colon,
        )
    }))
}

/// Byte index of the quote closing a scalar that opens at index 0.
fn closing_quote(s: &str, quote: char) -> Option<usize> {
    let mut chars = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        if quote == '"' && c == '\\' {
            chars.next();
        } else if c == quote {
            if quote == '\'' && chars.peek().is_some_and(|&(_, n)| n == '\'') {
                chars.next();
            } else {
                return Some(i);
            }
        }
    }
    None
}

/// Decodes the inside of a quoted scalar value. Only escapes that map to a
/// single printable character are accepted.
fn decode(inner: &str, quote: char) -> Option<String> {
    if quote == '\'' {
        return Some(inner.replace("''", "'"));
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '/' => out.push('/'),
            _ => return None,
        }
    }
    Some(out)
}

fn hex_char(chars: &mut std::str::Chars, n: usize) -> Option<char> {
    let digits: String = chars.by_ref().take(n).collect();
    if digits.len() != n {
        return None;
    }
    u32::from_str_radix(&digits, 16)
        .ok()
        .and_then(char::from_u32)
}

/// Decodes a quoted key with every YAML 1.2 double-quoted escape, so names
/// that YAML treats as equal compare equal. `None` for an invalid escape.
fn decode_key(inner: &str, quote: char) -> Option<String> {
    if quote == '\'' {
        return Some(inner.replace("''", "'"));
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '0' => '\0',
            'a' => '\u{7}',
            'b' => '\u{8}',
            't' | '\t' => '\t',
            'n' => '\n',
            'v' => '\u{b}',
            'f' => '\u{c}',
            'r' => '\r',
            'e' => '\u{1b}',
            ' ' => ' ',
            '"' => '"',
            '/' => '/',
            '\\' => '\\',
            'N' => '\u{85}',
            '_' => '\u{a0}',
            'L' => '\u{2028}',
            'P' => '\u{2029}',
            'x' => hex_char(&mut chars, 2)?,
            'u' => hex_char(&mut chars, 4)?,
            'U' => hex_char(&mut chars, 8)?,
            _ => return None,
        });
    }
    Some(out)
}

fn flow_indicator(c: char) -> bool {
    matches!(c, ',' | '{' | '}' | '[' | ']')
}

/// End of a plain scalar inside a flow collection.
fn plain_end(rest: &str) -> usize {
    let mut was_blank = false;
    for (i, c) in rest.char_indices() {
        let after = rest[i + c.len_utf8()..].chars().next();
        if flow_indicator(c)
            || (c == ':' && after.is_none_or(|n| is_blank(n) || flow_indicator(n)))
            || (c == '#' && was_blank)
        {
            return i;
        }
        was_blank = is_blank(c);
    }
    rest.len()
}

/// A key name whose identity is hidden by a tag, anchor or alias.
fn decorated(key: &str) -> bool {
    key.starts_with(['!', '&', '*'])
}

/// Skips the tags and anchors in front of a node (`&a !!map {`), so the
/// collection they decorate is read like an undecorated one.
fn undecorated(mut s: &str) -> &str {
    while s.starts_with(['&', '!']) {
        let end = if s.starts_with("!<") {
            s.find('>').map_or(s.len(), |i| i + 1)
        } else {
            s.find(|c: char| is_blank(c) || flow_indicator(c))
                .unwrap_or(s.len())
        };
        s = s[end..].trim_start_matches(is_blank);
    }
    s
}

/// A character that is invisible or looks like a plain space, so a name
/// holding it can't be told apart from another on screen.
fn unclear_char(c: char) -> bool {
    (c.is_whitespace() && c != ' ')
        || c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
        )
}

/// How a name with unclear characters looks: invisible ones dropped, other
/// spacing shown as a plain space.
fn looks_like(key: &str) -> String {
    let shown: String = key
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some(' '),
            c if unclear_char(c) => None,
            c => Some(c),
        })
        .collect();
    shown.trim_matches(' ').to_owned()
}

/// A property name for display, with each unclear character spelled out
/// (`status⟨U+00A0⟩`), or `None` when the name has none.
pub(super) fn visible_name(key: &str) -> Option<String> {
    key.chars().any(unclear_char).then(|| {
        key.chars()
            .map(|c| {
                if unclear_char(c) {
                    format!("⟨U+{:04X}⟩", u32::from(c))
                } else {
                    c.to_string()
                }
            })
            .collect()
    })
}

/// A plain key that every supported schema reads as this exact string.
fn plain_text_key(key: &str) -> bool {
    plain_keeps_type(key, None)
}

/// Collects every key of a flow collection (`{a: 1}`, `[b: 2]`, `{c}`) that
/// starts on this line. Over-approximates keys but never records a value.
/// Fails for a key whose identity is unknown and for a collection that is
/// not closed on this line.
fn flow_keys(text: &str, nested: &mut HashSet<String>) -> Result<(), &'static str> {
    // Open collections, each with whether its current entry passed its `:`.
    let mut stack: Vec<(char, bool)> = Vec::new();
    // The last scalar read, and whether it was plain: only a plain `&a` or
    // `!t` is a decoration, a quoted "&a" is just that text.
    let mut token: Option<(String, bool)> = None;
    let mut rest = text;
    let mut prev_blank = true;
    let mut key = |(t, plain): (String, bool)| {
        if plain && decorated(&t) {
            return Err(DECORATED);
        }
        nested.insert(t);
        Ok(())
    };
    while let Some(c) = rest.chars().next() {
        let after = rest[c.len_utf8()..].chars().next();
        match c {
            '"' | '\'' => {
                let Some(close) = closing_quote(rest, c) else {
                    // The scalar continues on later, indented lines.
                    return Err(OPEN_FLOW);
                };
                token = Some((decode_key(&rest[1..close], c).ok_or(ESCAPED_KEY)?, false));
                rest = &rest[close + 1..];
                prev_blank = false;
                continue;
            }
            '#' if prev_blank => break,
            // `? key` names an entry whose key may be any node.
            '?' if after.is_none_or(|n| is_blank(n) || flow_indicator(n)) => return Err(COMPLEX),
            ':' => {
                if let Some(t) = token.take() {
                    key(t)?;
                }
                if let Some(top) = stack.last_mut() {
                    top.1 = true;
                }
            }
            '{' | '[' => {
                stack.push((c, false));
                token = None;
            }
            '}' | ']' | ',' => {
                // A bare entry of a map (`{c}`) is a key; after `:` it is a value.
                if let Some(t) = token.take().filter(|_| stack.last() == Some(&('{', false))) {
                    key(t)?;
                }
                if c == ',' {
                    if let Some(top) = stack.last_mut() {
                        top.1 = false;
                    }
                } else {
                    stack.pop();
                }
            }
            ' ' | '\t' => {}
            _ => {
                let end = plain_end(rest);
                token = Some((rest[..end].trim_end_matches(is_blank).to_owned(), true));
                rest = &rest[end..];
                prev_blank = false;
                continue;
            }
        }
        prev_blank = is_blank(c);
        rest = &rest[c.len_utf8()..];
    }
    if stack.is_empty() {
        Ok(())
    } else {
        Err(OPEN_FLOW)
    }
}

/// Records the key names a nested or list line defines.
fn nested_keys(mut text: &str, nested: &mut HashSet<String>) -> Result<(), &'static str> {
    loop {
        text = text.trim_start_matches(is_blank);
        match text.strip_prefix('-') {
            Some(r) if r.is_empty() || r.starts_with(is_blank) => text = r,
            _ => break,
        }
    }
    // A tag or anchor before a key may change its identity, so only a
    // decorated collection is read through; a decorated key is refused below.
    let collection = undecorated(text);
    if collection.starts_with(['{', '[']) {
        return flow_keys(collection, nested);
    }
    if text == "?" || text.starts_with("? ") || text.starts_with("?\t") {
        return Err(COMPLEX);
    }
    if let Some((key, plain, colon)) = split_key(text).map_err(|()| ESCAPED_KEY)? {
        if plain && decorated(&key) {
            return Err(DECORATED);
        }
        nested.insert(key);
        let rest = undecorated(text[colon + 1..].trim_start_matches(is_blank));
        if rest.starts_with(['{', '[']) {
            flow_keys(rest, nested)?;
        }
    }
    Ok(())
}

fn starts_with_indicator(s: &str) -> bool {
    s.starts_with([
        '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@',
        '`',
    ])
}

fn has_comment(s: &str) -> bool {
    s.contains(" #") || s.contains("\t#")
}

fn has_mapping_colon(s: &str) -> bool {
    s.contains(": ") || s.contains(":\t") || s.ends_with(':')
}

/// Classifies the value of a `key:` line. `base` is the line's byte offset and
/// `after` the byte index right after the colon within `line`.
fn classify(line: &str, base: usize, after: usize) -> Kind {
    let rest = &line[after..];
    let lead = rest.len() - rest.trim_start_matches(is_blank).len();
    let value = rest[lead..].trim_end_matches(is_blank);
    let start = base + after + lead;
    if value.is_empty() {
        let end = base + line.len();
        return Kind::WritableScalar(Scalar {
            span: end..end,
            quote: Quote::Plain,
            text: String::new(),
            pad: rest.is_empty(),
            empty: true,
        });
    }
    let first = value.chars().next().unwrap_or_default();
    match first {
        '|' | '>' => return Kind::ReadOnly("Block scalars are edited in the Markdown source."),
        '[' | '{' => return Kind::ReadOnly(LIST),
        '&' => return Kind::ReadOnly("Anchored values are edited in the Markdown source."),
        '*' => return Kind::ReadOnly("Aliases are edited in the Markdown source."),
        '!' => return Kind::ReadOnly("Tagged values are edited in the Markdown source."),
        '#' => return Kind::ReadOnly(COMMENT),
        '"' | '\'' => {
            let Some(close) = closing_quote(value, first) else {
                return Kind::ReadOnly(UNCLOSED);
            };
            let tail = &value[close + 1..];
            if !tail.is_empty() {
                return Kind::ReadOnly(if tail.starts_with(is_blank) && has_comment(tail) {
                    COMMENT
                } else {
                    AMBIGUOUS
                });
            }
            let Some(text) = decode(&value[1..close], first) else {
                return Kind::ReadOnly("Escaped values are edited in the Markdown source.");
            };
            return Kind::WritableScalar(Scalar {
                span: start..start + value.len(),
                quote: if first == '"' {
                    Quote::Double
                } else {
                    Quote::Single
                },
                text,
                pad: false,
                empty: false,
            });
        }
        _ => {}
    }
    if has_comment(value) {
        return Kind::ReadOnly(COMMENT);
    }
    if starts_with_indicator(value) || has_mapping_colon(value) {
        return Kind::ReadOnly(AMBIGUOUS);
    }
    Kind::WritableScalar(Scalar {
        span: start..start + value.len(),
        quote: Quote::Plain,
        text: value.to_owned(),
        pad: false,
        empty: false,
    })
}

fn mark(scan: &mut FrontmatterScan, current: Option<usize>, reason: &'static str) {
    match current {
        Some(i) => {
            if matches!(scan.properties[i].kind, Kind::WritableScalar(_)) {
                scan.properties[i].kind = Kind::ReadOnly(reason);
            }
        }
        None => {
            scan.issue
                .get_or_insert("The frontmatter starts with an indented line or list.");
        }
    }
}

/// Inspects a document's frontmatter without changing it, in time linear in
/// its size. Accepts an optional UTF-8 BOM and LF or CRLF line endings.
pub(super) fn inspect(source: &str) -> FrontmatterScan {
    let start = if source.starts_with('\u{feff}') { 3 } else { 0 };
    let rest = &source[start..];
    let first_end = rest.find('\n');
    let first_raw = first_end.map_or(rest, |e| &rest[..e + 1]);
    let mut scan = FrontmatterScan {
        start,
        newline: if first_raw.ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        },
        ..Default::default()
    };
    let first = line_body(first_raw);
    if first != "---" {
        if first.trim_end() == "---" {
            scan.present = true;
            scan.issue = Some("The frontmatter delimiter has trailing spaces.");
        }
        return scan;
    }
    scan.present = true;
    let mut pos = start + first_raw.len();
    let mut current: Option<usize> = None;
    let mut close = None;
    while first_end.is_some() && pos < source.len() {
        let end = source[pos..]
            .find('\n')
            .map_or(source.len(), |e| pos + e + 1);
        let line = line_body(&source[pos..end]);
        let base = pos;
        pos = end;
        let fence = line.trim_end();
        if fence == "---" {
            close = Some(base);
            break;
        }
        if fence == "..." {
            // The index keeps reading until `---`, so a write could disagree.
            scan.issue.get_or_insert(DOTS);
            continue;
        }
        let trimmed = line.trim_start_matches(is_blank);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indented = line.starts_with(is_blank);
        if indented || line == "-" || line.starts_with("- ") || line.starts_with("-\t") {
            if let Err(issue) = nested_keys(line, &mut scan.nested) {
                scan.issue.get_or_insert(issue);
            }
            mark(&mut scan, current, if indented { NESTED } else { LIST });
            continue;
        }
        if line.starts_with('?') {
            scan.issue.get_or_insert(COMPLEX);
            continue;
        }
        if line.starts_with(['{', '[']) {
            scan.issue.get_or_insert(ROOT_FLOW);
            continue;
        }
        let (key, plain, colon) = match split_key(line) {
            Ok(Some(found)) => found,
            Ok(None) => {
                scan.issue
                    .get_or_insert("A frontmatter line is not a simple `key: value` pair.");
                current = None;
                continue;
            }
            Err(()) => {
                scan.issue.get_or_insert(ESCAPED_KEY);
                current = None;
                continue;
            }
        };
        let value = line[colon + 1..].trim_matches(is_blank);
        let collection = undecorated(value);
        if collection.starts_with(['{', '[']) {
            if let Err(issue) = flow_keys(collection, &mut scan.nested) {
                scan.issue.get_or_insert(issue);
            }
        }
        // A multiline quote can hide later keys even when this key itself
        // is read-only (for example, a number or a quoted name).
        if let Some(q @ ('\'' | '"')) = collection.chars().next() {
            if closing_quote(collection, q).is_none() {
                scan.issue.get_or_insert(UNCLOSED);
            }
        }
        let unclear = key.chars().any(unclear_char);
        if unclear {
            scan.lookalike.insert(looks_like(&key));
        }
        let kind = if key == "<<" {
            Kind::ReadOnly("Merge keys are edited in the Markdown source.")
        } else if !plain {
            Kind::ReadOnly("Quoted property names are edited in the Markdown source.")
        } else if key.is_empty() || starts_with_indicator(&key) || has_comment(&key) {
            // `!!str status:` or `&a status:` may name a key written elsewhere.
            scan.issue.get_or_insert(DECORATED);
            Kind::ReadOnly(AMBIGUOUS)
        } else if !plain_text_key(&key) {
            Kind::ReadOnly(TYPED_KEY)
        } else if unclear {
            Kind::ReadOnly(UNCLEAR_KEY)
        } else if COMPUTED.contains(&key.as_str()) {
            Kind::ReadOnly("Viro computes this field.")
        } else {
            classify(line, base, colon + 1)
        };
        current = Some(scan.properties.len());
        scan.properties.push(Property {
            key,
            kind,
            line: base,
            raw: value.to_owned(),
        });
    }
    match close {
        Some(at) => scan.close = at,
        None => {
            scan.issue = Some("The frontmatter is not closed.");
            scan.close = source.len();
        }
    }
    let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
    for (i, p) in scan.properties.iter().enumerate() {
        counts.entry(p.key.clone()).or_insert((i, 0)).1 += 1;
    }
    for p in &mut scan.properties {
        if counts[&p.key].1 > 1 {
            p.kind = Kind::ReadOnly(DUPLICATE);
        }
    }
    scan.index = counts.into_iter().map(|(k, (i, _))| (k, i)).collect();
    scan
}

/// Over-matches plain scalars that some YAML 1.1 or 1.2 parser might read as
/// null, a boolean, a number or a timestamp.
fn might_be_typed(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "~" | "null" | "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n"
    ) {
        return true;
    }
    let b = lower.as_bytes();
    if b.len() >= 8 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' {
        return true;
    }
    let digits = lower.trim_start_matches(['+', '-']);
    if matches!(digits, ".inf" | ".nan") {
        return true;
    }
    let numeric_start = digits.starts_with(|c: char| c.is_ascii_digit())
        || (digits.starts_with('.') && digits[1..].starts_with(|c: char| c.is_ascii_digit()));
    numeric_start
        && digits
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '+' | '-'))
}

/// What a plain scalar is read as in one YAML schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Text,
    Null,
    Bool,
    Number,
    Time,
    /// Parsers of this schema may disagree, so it is never assumed.
    Unknown,
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn unsigned(s: &str) -> &str {
    s.strip_prefix(['-', '+']).unwrap_or(s)
}

fn is_null(v: &str) -> bool {
    matches!(v, "~" | "null" | "Null" | "NULL")
}

fn special_float(v: &str) -> bool {
    matches!(unsigned(v), ".inf" | ".Inf" | ".INF") || matches!(v, ".nan" | ".NaN" | ".NAN")
}

/// The YAML 1.2 core schema, exactly as the specification resolves it.
fn core(v: &str) -> Class {
    if is_null(v) {
        return Class::Null;
    }
    if matches!(v, "true" | "True" | "TRUE" | "false" | "False" | "FALSE") {
        return Class::Bool;
    }
    let u = unsigned(v);
    let (mantissa, exponent) = match u.find(['e', 'E']) {
        Some(i) => (&u[..i], Some(&u[i + 1..])),
        None => (u, None),
    };
    let mantissa = match mantissa.split_once('.') {
        Some(("", fraction)) => all_digits(fraction),
        Some((whole, fraction)) => {
            all_digits(whole) && fraction.bytes().all(|b| b.is_ascii_digit())
        }
        None => all_digits(mantissa),
    };
    let number = (mantissa && exponent.is_none_or(|e| all_digits(unsigned(e))))
        || v.strip_prefix("0o")
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| matches!(b, b'0'..=b'7')))
        || v.strip_prefix("0x")
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_hexdigit()))
        || special_float(v);
    if number {
        Class::Number
    } else {
        Class::Text
    }
}

/// YAML 1.1 as its common parsers read it: a class only where they all
/// agree, `Unknown` where any of them might differ.
fn legacy(v: &str) -> Class {
    if is_null(v) {
        return Class::Null;
    }
    // Single-letter `y` and `n` are booleans in the YAML 1.1 spec but text
    // to PyYAML, so they fall through to `Unknown`.
    if matches!(
        v,
        "yes"
            | "Yes"
            | "YES"
            | "no"
            | "No"
            | "NO"
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | "on"
            | "On"
            | "ON"
            | "off"
            | "Off"
            | "OFF"
    ) {
        return Class::Bool;
    }
    let u = unsigned(v);
    let int = u == "0" || (all_digits(u) && !u.starts_with('0'));
    let float = u
        .split_once('.')
        .is_some_and(|(whole, fraction)| all_digits(whole) && all_digits(fraction));
    if int || float || special_float(v) {
        return Class::Number;
    }
    let b = v.as_bytes();
    if b.len() == 10
        && [0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
        && b[4] == b'-'
        && b[7] == b'-'
    {
        return Class::Time;
    }
    if might_be_typed(v) || core(v) != Class::Text {
        Class::Unknown
    } else {
        Class::Text
    }
}

/// Whether `value` may be written as a plain scalar: every schema reads it as
/// text, or as the same type the plain value it replaces (`old`) already had.
/// Uncertain cases are quoted, which always keeps them text.
fn plain_keeps_type(value: &str, old: Option<&str>) -> bool {
    let schemas: [fn(&str) -> Class; 2] = [legacy, core];
    schemas.into_iter().all(|read| {
        let class = read(value);
        class == Class::Text || (class != Class::Unknown && old.is_some_and(|o| read(o) == class))
    })
}

fn needs_quotes(value: &str) -> bool {
    value.is_empty()
        || value.trim() != value
        || starts_with_indicator(value)
        || has_mapping_colon(value)
        || has_comment(value)
}

/// Encodes `value` as text. A plain value that YAML would type is quoted,
/// unless it replaces a plain value (`old`) of the same type in every schema,
/// such as a number edited to another number.
fn encode(value: &str, quote: Quote, old: Option<&str>) -> Result<String, &'static str> {
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'))
    {
        return Err("Property values must be a single line without control characters.");
    }
    Ok(match quote {
        Quote::Double => format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")),
        Quote::Single => format!("'{}'", value.replace('\'', "''")),
        Quote::Plain if needs_quotes(value) || !plain_keeps_type(value, old) => {
            encode(value, Quote::Single, None)?
        }
        Quote::Plain => value.to_owned(),
    })
}

/// Re-reads an edited document and confirms the property now holds `value`
/// with the intended type.
fn verified(
    out: String,
    key: &str,
    value: &str,
    old: Option<&str>,
) -> Result<String, &'static str> {
    match inspect(&out).writable(key) {
        Ok(s) if s.text == value && (s.quote != Quote::Plain || plain_keeps_type(&s.text, old)) => {
            Ok(out)
        }
        _ => Err("Viro could not write this value safely."),
    }
}

fn replace_in(
    scan: &FrontmatterScan,
    source: &str,
    key: &str,
    new_value: &str,
) -> Result<String, &'static str> {
    let scalar = scan.writable(key)?;
    let old = (scalar.quote == Quote::Plain && !scalar.empty).then_some(scalar.text.as_str());
    let encoded = encode(new_value, scalar.quote, old)?;
    let mut out = String::with_capacity(source.len() + encoded.len() + 1);
    out.push_str(&source[..scalar.span.start]);
    if scalar.pad {
        out.push(' ');
    }
    out.push_str(&encoded);
    out.push_str(&source[scalar.span.end..]);
    verified(out, key, new_value, old)
}

fn insert_in(
    scan: &FrontmatterScan,
    source: &str,
    key: &str,
    new_value: &str,
) -> Result<String, &'static str> {
    if let Some(issue) = scan.issue {
        return Err(issue);
    }
    if scan.nested.contains(key) {
        return Err(NESTED);
    }
    if scan.lookalike.contains(key) {
        return Err(LOOKALIKE);
    }
    if !is_writable_lane_key(key) {
        return Err("This property name can't be written safely.");
    }
    let encoded = encode(new_value, Quote::Plain, None)?;
    let nl = scan.newline;
    let at = if scan.present { scan.close } else { scan.start };
    let line = if scan.present {
        format!("{key}: {encoded}{nl}")
    } else {
        format!("---{nl}{key}: {encoded}{nl}---{nl}{nl}")
    };
    let mut out = String::with_capacity(source.len() + line.len());
    out.push_str(&source[..at]);
    out.push_str(&line);
    out.push_str(&source[at..]);
    verified(out, key, new_value, None)
}

/// Replaces only the value bytes of an existing writable scalar.
#[cfg(test)]
pub(super) fn replace_scalar(
    source: &str,
    key: &str,
    new_value: &str,
) -> Result<String, &'static str> {
    replace_in(&inspect(source), source, key, new_value)
}

/// Updates a writable scalar, or adds `key: value` as the last frontmatter line,
/// or prepends a new frontmatter block when the note has none.
pub(super) fn set_or_insert_scalar(
    source: &str,
    key: &str,
    new_value: &str,
) -> Result<String, &'static str> {
    let scan = inspect(source);
    if let Some(issue) = scan.issue {
        return Err(issue);
    }
    if scan.present && scan.find(key).is_some() {
        return replace_in(&scan, source, key, new_value);
    }
    insert_in(&scan, source, key, new_value)
}

/// Like [`set_or_insert_scalar`], but only while the top-level property still
/// holds `expected`. Anything else is a conflict and nothing is written.
pub(super) fn set_expected(
    source: &str,
    key: &str,
    expected: &Expected,
    new_value: &str,
) -> Result<String, &'static str> {
    let scan = inspect(source);
    if let Some(issue) = scan.issue {
        return Err(issue);
    }
    let current = match scan.find(key).filter(|_| scan.present) {
        Some(_) => Expected::Text(scan.writable(key)?.text.clone()),
        None => Expected::Absent,
    };
    if current != *expected {
        return Err(CHANGED);
    }
    match current {
        Expected::Text(text) if text == new_value => Ok(source.to_owned()),
        Expected::Text(_) => replace_in(&scan, source, key, new_value),
        Expected::Absent => insert_in(&scan, source, key, new_value),
    }
}

/// Whether `key` can be added to frontmatter as a plain YAML property name.
/// Only names every supported schema reads as this exact string qualify, so
/// no other spelling (`1`, `01`, `0x1`) can name the same key.
pub(super) fn is_writable_lane_key(key: &str) -> bool {
    !key.is_empty()
        && key.trim() == key
        && plain_text_key(key)
        && !COMPUTED.contains(&key)
        && key
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writable(source: &str, key: &str) -> Scalar {
        match inspect(source).writable(key) {
            Ok(s) => s.clone(),
            Err(e) => panic!("{key} should be writable: {e}"),
        }
    }

    fn reason(source: &str, key: &str) -> &'static str {
        inspect(source).writable(key).unwrap_err()
    }

    #[test]
    fn replaces_only_the_value_span_with_bom_crlf_comments_and_order_intact() {
        let src = "\u{feff}---\r\n# lead comment\r\ntitle: Old\r\nstatus: todo   \r\n  # indented comment\r\nzeta: 'a'\r\n---\r\n\r\n# Body\r\nstatus: not frontmatter\r\n";
        let s = writable(src, "status");
        assert_eq!(&src[s.span.clone()], "todo");
        let out = replace_scalar(src, "status", "doing").unwrap();
        assert_eq!(out, src.replacen("status: todo   ", "status: doing   ", 1));
        assert!(out.starts_with('\u{feff}'));
        assert_eq!(out.matches("\r\n").count(), src.matches("\r\n").count());
        assert!(out.ends_with("status: not frontmatter\r\n"));
    }

    #[test]
    fn dot_end_marker_is_refused_because_the_index_reads_past_it() {
        for src in [
            "---\nstatus: todo\n...\nbody",
            "---\nstatus: todo\n...\nbody\n---\nmore",
        ] {
            assert!(inspect(src).issue.is_some(), "{src:?}");
            assert!(replace_scalar(src, "status", "done").is_err());
            assert!(set_or_insert_scalar(src, "status", "done").is_err());
            // The reader never ends the block at `...`.
            let read = crate::parse::frontmatter(src).map(|(front, _)| front);
            assert!(read.is_none_or(|front| front.contains("...")), "{src:?}");
        }
    }

    #[test]
    fn preserves_quote_style_and_escapes() {
        let src = "---\na: 'it''s'\nb: \"say \\\"hi\\\"\"\n---\n";
        assert_eq!(writable(src, "a").text, "it's");
        assert_eq!(writable(src, "a").quote, Quote::Single);
        assert_eq!(writable(src, "b").text, "say \"hi\"");
        let out = replace_scalar(src, "a", "don't").unwrap();
        assert_eq!(out, "---\na: 'don''t'\nb: \"say \\\"hi\\\"\"\n---\n");
        let out = replace_scalar(src, "b", "c:\\path \"x\"").unwrap();
        assert_eq!(out, "---\na: 'it''s'\nb: \"c:\\\\path \\\"x\\\"\"\n---\n");
        assert_eq!(writable(&out, "b").text, "c:\\path \"x\"");
    }

    #[test]
    fn quotes_plain_values_only_when_yaml_needs_it() {
        let src = "---\nk: v\n---\n";
        for (value, expected) in [
            ("plain text", "k: plain text"),
            ("a: b", "k: 'a: b'"),
            ("x #y", "k: 'x #y'"),
            ("#tag", "k: '#tag'"),
            ("[x]", "k: '[x]'"),
            ("{x}", "k: '{x}'"),
            ("- item", "k: '- item'"),
            (" pad", "k: ' pad'"),
            ("pad ", "k: 'pad '"),
            ("it's", "k: it's"),
            ("ends:", "k: 'ends:'"),
            ("", "k: ''"),
            ("v2 draft", "k: v2 draft"),
        ] {
            let out = replace_scalar(src, "k", value).unwrap();
            assert_eq!(out, format!("---\n{expected}\n---\n"), "{value:?}");
            assert_eq!(writable(&out, "k").text, value);
        }
    }

    /// Literals that YAML 1.1 (PyYAML, js-yaml legacy) or the 1.2 core schema
    /// resolve to null, bool, int, float or timestamp instead of a string.
    const TYPED: [&str; 28] = [
        "true",
        "True",
        "FALSE",
        "null",
        "Null",
        "~",
        "yes",
        "No",
        "on",
        "OFF",
        "y",
        "N",
        "0",
        "-17",
        "+3",
        "1e3",
        "6.02e+23",
        "0x1F",
        "0o17",
        "0b101",
        "1_000",
        "3.14",
        ".5",
        "-.inf",
        ".NaN",
        "1:20",
        "2026-01-01",
        "2026-01-01 10:00:00",
    ];

    #[test]
    fn text_that_yaml_would_type_is_quoted_when_written() {
        for value in TYPED {
            let quoted = format!("'{value}'");
            // Inserted into an absent field or a new block.
            let out = set_or_insert_scalar("---\na: b\n---\n", "status", value).unwrap();
            assert_eq!(
                out,
                format!("---\na: b\nstatus: {quoted}\n---\n"),
                "{value}"
            );
            let out = set_or_insert_scalar("# N\n", "status", value).unwrap();
            assert_eq!(
                out,
                format!("---\nstatus: {quoted}\n---\n\n# N\n"),
                "{value}"
            );
            // Replacing plain text or an empty field keeps it text.
            for src in ["---\nstatus: todo\n---\n", "---\nstatus:\n---\n"] {
                let out = replace_scalar(src, "status", value).unwrap();
                assert_eq!(out, format!("---\nstatus: {quoted}\n---\n"), "{value}");
                assert_eq!(writable(&out, "status").quote, Quote::Single);
            }
            // A quoted lane value moved to a plain field stays quoted text.
            let out = set_expected(
                "---\nstatus: todo\n---\n",
                "status",
                &Expected::Text("todo".into()),
                value,
            )
            .unwrap();
            assert_eq!(out, format!("---\nstatus: {quoted}\n---\n"), "{value}");
        }
    }

    #[test]
    fn typed_plain_values_keep_their_type_when_edited_to_the_same_type() {
        for (src, value, expected) in [
            ("---\nnum: 3\n---\n", "5", "num: 5"),
            ("---\nnum: 3\n---\n", "2.5", "num: 2.5"),
            ("---\nnum: 3\n---\n", "five", "num: five"),
            ("---\nnum: 3\n---\n", "true", "num: 'true'"),
            ("---\nflag: true\n---\n", "false", "flag: false"),
            ("---\nflag: true\n---\n", "null", "flag: 'null'"),
            (
                "---\ndue: 2026-01-01\n---\n",
                "2026-02-01",
                "due: 2026-02-01",
            ),
            ("---\ns: '3'\n---\n", "4", "s: '4'"),
        ] {
            let out = replace_scalar(src, src[4..].split(':').next().unwrap(), value).unwrap();
            assert_eq!(out, format!("---\n{expected}\n---\n"), "{src:?} -> {value}");
        }
    }

    #[test]
    fn rejects_newlines_and_control_characters_in_new_values() {
        let src = "---\nk: v\n---\n";
        for bad in ["a\nb", "a\rb", "tab\there", "nul\0", "ls\u{2028}"] {
            assert!(replace_scalar(src, "k", bad).is_err(), "{bad:?}");
            assert!(set_or_insert_scalar(src, "k", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn empty_values_keep_their_separator_bytes() {
        let src = "---\nstatus:\nnext:   \t  \nlast: \n---\n";
        assert_eq!(
            replace_scalar(src, "status", "todo").unwrap(),
            "---\nstatus: todo\nnext:   \t  \nlast: \n---\n"
        );
        assert_eq!(
            replace_scalar(src, "next", "x").unwrap(),
            "---\nstatus:\nnext:   \t  x\nlast: \n---\n"
        );
        assert_eq!(
            replace_scalar(src, "last", "w").unwrap(),
            "---\nstatus:\nnext:   \t  \nlast: w\n---\n"
        );
        let crlf = "---\r\nnext: \t\r\n---\r\n";
        assert_eq!(
            replace_scalar(crlf, "next", "z").unwrap(),
            "---\r\nnext: \tz\r\n---\r\n"
        );
    }

    #[test]
    fn rejects_block_scalars_lists_flows_and_multiline_values() {
        let src = "---\nblock: |\n  line\nfold: >-\n  text\nlist:\n  - a\nlist0:\n- b\nflow: [a, b]\nmap: {a: 1}\nmulti: first\n  second\nok: fine\n---\n";
        let scan = inspect(src);
        assert!(scan.issue.is_none());
        assert_eq!(writable(src, "ok").text, "fine");
        for key in ["block", "fold", "list", "list0", "flow", "map", "multi"] {
            assert!(scan.writable(key).is_err(), "{key}");
        }
        assert!(replace_scalar(src, "block", "x").is_err());
        assert!(set_or_insert_scalar(src, "list", "x").is_err());
    }

    #[test]
    fn rejects_anchors_aliases_merges_tags_comments_and_duplicates() {
        let src = "---\nbase: &b value\nref: *b\n<<: *b\ntyped: !str x\ncommented: todo # later\nquoted: 'x' # later\ndup: a\ndup: b\nTitle: Shown\nWords: 4\n---\n";
        for key in [
            "base",
            "ref",
            "<<",
            "typed",
            "commented",
            "quoted",
            "dup",
            "Title",
            "Words",
        ] {
            assert!(inspect(src).writable(key).is_err(), "{key}");
            assert!(set_or_insert_scalar(src, key, "x").is_err(), "{key}");
        }
        assert_eq!(reason(src, "commented"), COMMENT);
    }

    #[test]
    fn nested_keys_are_never_shadowed_by_a_new_top_level_key() {
        for src in [
            "---\nmeta:\n  status: todo\n---\n",
            "---\nmeta: {status: inner}\n---\n",
            "---\nmeta: {a: 1, status}\n---\n",
            "---\nmeta: [{x: 1}, {status: inner}]\n---\n",
            "---\nmeta: {\"st\\u0061tus\": inner}\n---\n",
            "---\nitems:\n- status: inner\n---\n",
            "---\nitems:\n- - status: inner\n---\n",
            "---\nitems:\n- {status: inner}\n---\n",
            "---\nmeta:\n  - status: inner\n---\n",
        ] {
            let scan = inspect(src);
            assert!(scan.issue.is_none(), "{src:?}");
            assert_eq!(scan.writable("status"), Err(NESTED), "{src:?}");
            assert_eq!(scan.lane_field("status"), LaneField::Absent, "{src:?}");
            assert!(
                set_or_insert_scalar(src, "status", "done").is_err(),
                "{src:?}"
            );
            assert!(
                set_expected(src, "status", &Expected::Absent, "done").is_err(),
                "{src:?}"
            );
        }
        // Ordinary lists and maps without the name still allow insertion.
        for src in [
            "---\ntags: [a, b]\n---\n",
            "---\nmeta: {owner: me}\n---\n",
            "---\nlinks:\n- http://x\n---\n",
        ] {
            assert!(
                set_or_insert_scalar(src, "status", "done").is_ok(),
                "{src:?}"
            );
        }
    }

    /// Every spelling YAML decodes to `status`, in both orders and positions.
    #[test]
    fn escaped_key_spellings_are_one_key_for_absence_and_duplicates() {
        let spellings = [
            "\"st\\u0061tus\"",
            "\"\\x73tatus\"",
            "\"stat\\U00000075s\"",
            "'status'",
            "\"status\"",
        ];
        for spelling in spellings {
            let only = format!("---\n{spelling}: old\n---\n");
            let scan = inspect(&only);
            assert!(scan.issue.is_none(), "{spelling}");
            assert_eq!(scan.properties[0].key, "status", "{spelling}");
            assert!(
                set_or_insert_scalar(&only, "status", "new").is_err(),
                "{spelling}"
            );
            assert!(
                set_expected(&only, "status", &Expected::Absent, "new").is_err(),
                "{spelling}"
            );
            for both in [
                format!("---\n{spelling}: old\nstatus: plain\n---\n"),
                format!("---\nstatus: plain\n{spelling}: old\n---\n"),
            ] {
                assert_eq!(reason(&both, "status"), DUPLICATE, "{both:?}");
                assert!(replace_scalar(&both, "status", "x").is_err(), "{both:?}");
                assert!(
                    set_or_insert_scalar(&both, "status", "x").is_err(),
                    "{both:?}"
                );
            }
        }
        // Names that cannot be decoded make absence unprovable: refuse writes.
        for src in [
            "---\n\"st\\qatus\": old\nother: x\n---\n",
            "---\n\"st\\u00\": old\nother: x\n---\n",
            "---\nmeta:\n  \"\\q\": 1\nother: x\n---\n",
            "---\nmeta: {\"\\q\": 1}\nother: x\n---\n",
        ] {
            assert_eq!(inspect(src).issue, Some(ESCAPED_KEY), "{src:?}");
            assert!(set_or_insert_scalar(src, "status", "x").is_err(), "{src:?}");
            assert!(replace_scalar(src, "other", "y").is_err(), "{src:?}");
        }
    }

    #[test]
    fn ambiguous_documents_refuse_every_write() {
        for src in [
            "---\nstatus: todo\n",
            "---\nnot a pair\nstatus: todo\n---\n",
            "---\n  indented: x\nstatus: todo\n---\n",
            "---\n? complex\nstatus: todo\n---\n",
            "--- \nstatus: todo\n---\n",
            "---\nopen: \"start\nstatus: todo\nend\"\n---\n",
            "---\nopen: 'start\n  more'\nstatus: todo\n---\n",
        ] {
            assert!(inspect(src).issue.is_some(), "{src:?}");
            assert!(replace_scalar(src, "status", "x").is_err(), "{src:?}");
            assert!(set_or_insert_scalar(src, "status", "x").is_err(), "{src:?}");
        }
    }

    #[test]
    fn inserts_at_the_end_of_existing_frontmatter_preserving_line_endings() {
        let src = "\u{feff}---\r\ntitle: A\r\n# keep\r\n---\r\nbody\r\n";
        let out = set_or_insert_scalar(src, "status", "Doing now").unwrap();
        assert_eq!(
            out,
            "\u{feff}---\r\ntitle: A\r\n# keep\r\nstatus: Doing now\r\n---\r\nbody\r\n"
        );
        let lf = set_or_insert_scalar("---\na: b\n---\n", "status", "x: y").unwrap();
        assert_eq!(lf, "---\na: b\nstatus: 'x: y'\n---\n");
        // An existing value keeps its quote style.
        let updated = set_or_insert_scalar(&lf, "status", "z").unwrap();
        assert_eq!(updated, "---\na: b\nstatus: 'z'\n---\n");
    }

    #[test]
    fn prepends_frontmatter_when_missing() {
        assert_eq!(
            set_or_insert_scalar("", "status", "Todo").unwrap(),
            "---\nstatus: Todo\n---\n\n"
        );
        assert_eq!(
            set_or_insert_scalar("\u{feff}# Note\r\nbody\r\n", "status", "Todo").unwrap(),
            "\u{feff}---\r\nstatus: Todo\r\n---\r\n\r\n# Note\r\nbody\r\n"
        );
        assert_eq!(
            set_or_insert_scalar("# Note\n", "due date", "2026-01-01").unwrap(),
            "---\ndue date: '2026-01-01'\n---\n\n# Note\n"
        );
    }

    #[test]
    fn expected_values_guard_every_write() {
        let src = "---\nstatus: todo\nother: x\n---\nbody";
        let todo = Expected::Text("todo".into());
        assert_eq!(
            set_expected(src, "status", &todo, "done").unwrap(),
            "---\nstatus: done\nother: x\n---\nbody"
        );
        // Unchanged values write nothing at all.
        assert_eq!(set_expected(src, "status", &todo, "todo").unwrap(), src);
        // Newer values, removals and insertions by someone else are conflicts.
        let newer = src.replace("todo", "blocked");
        assert_eq!(set_expected(&newer, "status", &todo, "done"), Err(CHANGED));
        let removed = "---\nother: x\n---\nbody";
        assert_eq!(set_expected(removed, "status", &todo, "done"), Err(CHANGED));
        assert_eq!(
            set_expected(src, "status", &Expected::Absent, "done"),
            Err(CHANGED)
        );
        assert_eq!(
            set_expected(removed, "status", &Expected::Absent, "done").unwrap(),
            "---\nother: x\nstatus: done\n---\nbody"
        );
        // An empty field is not an absent one.
        let empty = "---\nstatus:\n---\n";
        assert_eq!(
            set_expected(empty, "status", &Expected::Absent, "x"),
            Err(CHANGED)
        );
        assert_eq!(
            set_expected(empty, "status", &Expected::Text(String::new()), "x").unwrap(),
            "---\nstatus: x\n---\n"
        );
    }

    #[test]
    fn lane_fields_decode_scalars_and_never_offer_complex_values() {
        let field = |src: &str| inspect(src).lane_field("status");
        assert_eq!(
            field("---\nstatus: 'don''t'\n---\n"),
            LaneField::Text("don't".into())
        );
        assert_eq!(
            field("---\nstatus: \"a\\\"b\"\n---\n"),
            LaneField::Text("a\"b".into())
        );
        assert_eq!(field("# none\n"), LaneField::Absent);
        assert_eq!(
            field("---\nmeta:\n  status: inner\nstatus: outer\n---\n"),
            LaneField::Text("outer".into())
        );
        for (src, label) in [
            ("---\nstatus: todo # later\n---\n", "todo # later"),
            ("---\nstatus: [a, b]\n---\n", "[a, b]"),
        ] {
            match field(src) {
                LaneField::Other { label: Some(l), .. } => assert_eq!(l, label),
                other => panic!("{src:?} gave {other:?}"),
            }
            assert!(field(src).expected().is_err());
        }
    }

    #[test]
    fn lane_keys_must_be_plain_user_properties() {
        for ok in ["status", "Stage", "due date", "a_b-c.d", "état"] {
            assert!(is_writable_lane_key(ok), "{ok}");
        }
        for bad in [
            "", " status", "status ", "Title", "Tags", "Modified", "a:b", "a #b", "-x", "<<", "&a",
            "null", "True", "x\ny",
        ] {
            assert!(!is_writable_lane_key(bad), "{bad:?}");
        }
        assert!(set_or_insert_scalar("", "Title", "x").is_err());
    }

    #[test]
    fn multibyte_values_keep_exact_spans() {
        let src = "---\nété: café ☕\nnext: ok\n---\nbody";
        let s = writable(src, "été");
        assert_eq!(&src[s.span.clone()], "café ☕");
        assert_eq!(
            replace_scalar(src, "été", "naïve").unwrap(),
            "---\nété: naïve\nnext: ok\n---\nbody"
        );
    }

    #[test]
    fn identity_is_the_key_line_offset() {
        let src = "---\nmeta:\n  status: inner\nstatus: outer\n---\n";
        let scan = inspect(src);
        let outer = src.find("status: outer").unwrap();
        let i = scan.at_line(outer).unwrap();
        assert_eq!(scan.writable_at(i).unwrap().text, "outer");
        assert_eq!(scan.at_line(src.find("  status").unwrap()), None);
    }

    /// Tags, anchors and root flow maps hide which keys exist, so absence and
    /// uniqueness can't be proven: nothing is inserted or replaced.
    #[test]
    fn decorated_keys_and_root_flows_refuse_every_write() {
        for (src, issue) in [
            (
                "---\n!!str \"st\\u0061tus\": old\nother: x\n---\n",
                DECORATED,
            ),
            ("---\n&id status: old\nother: x\n---\n", DECORATED),
            ("---\n!!str status: old\nother: x\n---\n", DECORATED),
            ("---\nother: x\n*a : old\n---\n", DECORATED),
            (
                "---\nmeta:\n  !!str status: inner\nother: x\n---\n",
                DECORATED,
            ),
            ("---\nmeta: {&k status: inner}\nother: x\n---\n", DECORATED),
            (
                "---\nmeta:\n  ? status\n  : inner\nother: x\n---\n",
                COMPLEX,
            ),
            ("---\n{status: todo}\n---\n", ROOT_FLOW),
            ("---\n[status, todo]\n---\n", ROOT_FLOW),
        ] {
            let scan = inspect(src);
            assert_eq!(scan.issue, Some(issue), "{src:?}");
            assert!(scan.lane_field("status").expected().is_err(), "{src:?}");
            assert!(
                set_expected(src, "status", &Expected::Absent, "done").is_err(),
                "{src:?}"
            );
            assert!(
                set_or_insert_scalar(src, "status", "done").is_err(),
                "{src:?}"
            );
            assert!(replace_scalar(src, "other", "y").is_err(), "{src:?}");
            assert!(set_or_insert_scalar(src, "other", "y").is_err(), "{src:?}");
        }
    }

    #[test]
    fn flow_values_are_not_keys_and_open_flows_refuse_writes() {
        // A flow value spelled like the name does not block a new field.
        for src in [
            "---\nmeta: {other: status}\n---\n",
            "---\nmeta: [{a: status}, b]\n---\n",
        ] {
            assert_eq!(inspect(src).issue, None, "{src:?}");
            assert_eq!(
                set_expected(src, "status", &Expected::Absent, "done").unwrap(),
                format!("{}status: done\n---\n", &src[..src.len() - 4]),
            );
        }
        // A map or list that continues on later lines hides their keys.
        for src in [
            "---\nmeta: {a: 1,\n  x: y, status: inner}\nother: x\n---\n",
            "---\nmeta: {a: 1,\n  \"st\\u0061tus\": inner}\nother: x\n---\n",
            "---\nmeta: {a: 1,\n  \"\\q\": inner}\nother: x\n---\n",
            "---\nmeta:\n  - {a: 1,\n    status: inner}\nother: x\n---\n",
            "---\ntags: [a,\n  b]\nother: x\n---\n",
            "---\nmeta: {a: 'x\n  y', b: 2}\nother: x\n---\n",
        ] {
            assert_eq!(inspect(src).issue, Some(OPEN_FLOW), "{src:?}");
            assert!(
                set_expected(src, "status", &Expected::Absent, "done").is_err(),
                "{src:?}"
            );
            assert!(replace_scalar(src, "other", "y").is_err(), "{src:?}");
        }
    }

    /// The same type check is made per schema with strict literals, so text
    /// that only looks typed is quoted instead of being retyped.
    #[test]
    fn existing_text_is_never_retyped_by_a_plain_write() {
        for (src, value, expected) in [
            ("---\nv: 1st\n---\n", "42", "v: '42'"),
            ("---\nv: 1.0.0\n---\n", "42", "v: '42'"),
            ("---\nv: 1.0.0\n---\n", "2.5", "v: '2.5'"),
            (
                "---\nv: 2025-roadmap\n---\n",
                "2026-12-14",
                "v: '2026-12-14'",
            ),
            ("---\nv: 007\n---\n", "8", "v: '8'"),
            ("---\nv: 1e3\n---\n", "2e3", "v: '2e3'"),
            ("---\nv: yes\n---\n", "true", "v: 'true'"),
            ("---\nv: 3\n---\n", "0x1F", "v: '0x1F'"),
            // Text stays plain, and so does a value of the same type in
            // both YAML 1.1 and 1.2.
            ("---\nv: 1st\n---\n", "first", "v: first"),
            ("---\nv: yes\n---\n", "no", "v: no"),
            ("---\nv: 2026-01-01\n---\n", "2026-12-14", "v: 2026-12-14"),
            ("---\nv: 3\n---\n", "4.5", "v: 4.5"),
        ] {
            let out = replace_scalar(src, "v", value).unwrap();
            assert_eq!(out, format!("---\n{expected}\n---\n"), "{src:?} -> {value}");
            assert_eq!(writable(&out, "v").text, value);
        }
        // A lane move into a numeric-looking lane keeps the card's text type.
        assert_eq!(
            set_expected(
                "---\nstatus: 1st\n---\n",
                "status",
                &Expected::Text("1st".into()),
                "42"
            )
            .unwrap(),
            "---\nstatus: '42'\n---\n"
        );
    }

    /// `1`, `01` and `0x1` may all be the integer 1, so a plain name that any
    /// schema might type is never written, inserted or proven absent.
    #[test]
    fn typed_or_uncertain_key_names_are_never_written() {
        for key in [
            "1",
            "01",
            "0x1",
            "0o1",
            "1.0",
            "1e3",
            "1_0",
            "y",
            "Y",
            "n",
            "N",
            "~",
            "Null",
            "TRUE",
            "2026-01-01",
            "1st",
        ] {
            assert!(!is_writable_lane_key(key), "{key}");
            let has = format!("---\n{key}: old\nother: x\n---\n");
            assert_eq!(inspect(&has).writable(key), Err(TYPED_KEY), "{key}");
            assert!(
                set_expected(&has, key, &Expected::Text("old".into()), "new").is_err(),
                "{key}"
            );
            for spelling in ["1", "01", "0x1"] {
                let other = format!("---\n{spelling}: old\n---\n");
                assert!(
                    set_expected(&other, key, &Expected::Absent, "new").is_err(),
                    "{key} beside {spelling}"
                );
                assert!(set_or_insert_scalar(&other, key, "new").is_err());
            }
        }
        // Plain text names beside typed ones stay writable.
        let hidden = "---\n01: \"multiline\nstatus: hidden\n  end\"\n---\n";
        assert_eq!(inspect(hidden).issue, Some(UNCLOSED));
        let src = "---\n1: old\nstatus: todo\n---\n";
        assert_eq!(
            set_expected(src, "status", &Expected::Text("todo".into()), "done").unwrap(),
            "---\n1: old\nstatus: done\n---\n"
        );
    }

    /// YAML separates a key from its colon only with spaces and tabs; a
    /// no-break or zero-width character is part of a different name, which
    /// is never edited, relabeled or shadowed by a look-alike.
    #[test]
    fn unclear_key_names_are_never_confused_with_plain_ones() {
        for (src, name) in [
            ("---\nstatus\u{a0}: todo\n---\n", "status\u{a0}"),
            ("---\nsta\u{200b}tus: todo\n---\n", "sta\u{200b}tus"),
            ("---\n\u{3000}status: todo\n---\n", "\u{3000}status"),
        ] {
            let scan = inspect(src);
            assert_eq!(scan.issue, None, "{src:?}");
            assert_eq!(scan.properties[0].key, name);
            assert_eq!(scan.writable(name), Err(UNCLEAR_KEY), "{src:?}");
            assert!(scan.writable("status").is_err(), "{src:?}");
            assert_eq!(
                set_expected(src, "status", &Expected::Text("todo".into()), "done"),
                Err(CHANGED)
            );
            assert_eq!(
                set_expected(src, "status", &Expected::Absent, "done"),
                Err(LOOKALIKE)
            );
            assert!(set_or_insert_scalar(src, "status", "done").is_err());
            assert!(visible_name(name).unwrap().contains("⟨U+"), "{name:?}");
        }
        assert_eq!(
            visible_name("status\u{a0}").as_deref(),
            Some("status⟨U+00A0⟩")
        );
        assert_eq!(visible_name("due date"), None);
        // A plain sibling is its own key; only its line changes.
        let src = "---\nstatus\u{a0}: todo\nstatus: x\n---\n";
        assert_eq!(
            set_expected(src, "status", &Expected::Text("x".into()), "done").unwrap(),
            "---\nstatus\u{a0}: todo\nstatus: done\n---\n"
        );
        // Blanks before the colon are not part of the name.
        let src = "---\nstatus \t: todo\n---\n";
        assert_eq!(inspect(src).properties[0].key, "status");
        assert_eq!(
            replace_scalar(src, "status", "done").unwrap(),
            "---\nstatus \t: done\n---\n"
        );
    }

    /// PyYAML reads `Y` and `n` as text while the YAML 1.1 spec reads them as
    /// booleans, so neither direction may write a plain boolean.
    #[test]
    fn single_letter_booleans_never_authorize_a_plain_boolean() {
        for (old, value) in [
            ("Y", "on"),
            ("n", "yes"),
            ("N", "false"),
            ("y", "True"),
            ("on", "Y"),
            ("yes", "n"),
            ("false", "N"),
        ] {
            let src = format!("---\nv: {old}\n---\n");
            let quoted = format!("---\nv: '{value}'\n---\n");
            assert_eq!(replace_scalar(&src, "v", value).unwrap(), quoted, "{old}");
            assert_eq!(
                set_expected(&src, "v", &Expected::Text(old.into()), value).unwrap(),
                quoted,
                "{old}"
            );
        }
    }

    /// Tags and anchors before a collection, and explicit `?` keys inside
    /// one, never hide the keys it holds.
    #[test]
    fn decorated_collections_and_explicit_flow_keys_hide_no_keys() {
        for src in [
            "---\nmeta: !!map {status: inner}\nother: x\n---\n",
            "---\nmeta: &a {status: inner}\nother: x\n---\n",
            "---\nmeta: &a !!map {x: 1, status: inner}\nother: x\n---\n",
            "---\nmeta: !<tag:yaml.org,2002:map> {status: inner}\nother: x\n---\n",
            "---\nmeta:\n  sub: &x {status: inner}\nother: x\n---\n",
            "---\nitems:\n- !!map {status: inner}\nother: x\n---\n",
            "---\nmeta: [a, &x {status: inner}]\nother: x\n---\n",
        ] {
            let scan = inspect(src);
            assert_eq!(scan.issue, None, "{src:?}");
            assert_eq!(scan.writable("status"), Err(NESTED), "{src:?}");
            assert!(set_expected(src, "status", &Expected::Absent, "done").is_err());
            assert!(set_or_insert_scalar(src, "status", "done").is_err());
            assert!(replace_scalar(src, "other", "y").is_ok(), "{src:?}");
        }
        for (src, issue) in [
            (
                "---\nmeta: &a {a: 1,\n  x: y, status: inner}\nother: x\n---\n",
                OPEN_FLOW,
            ),
            ("---\nmeta: { ? status : inner }\nother: x\n---\n", COMPLEX),
            ("---\nmeta: [{a: 1}, {? status}]\nother: x\n---\n", COMPLEX),
            (
                "---\nmeta:\n  - {? status: inner}\nother: x\n---\n",
                COMPLEX,
            ),
        ] {
            assert_eq!(inspect(src).issue, Some(issue), "{src:?}");
            assert!(set_expected(src, "status", &Expected::Absent, "done").is_err());
            assert!(replace_scalar(src, "other", "y").is_err(), "{src:?}");
        }
    }

    /// A quoted name is plain text even when it starts with an indicator;
    /// only an unquoted tag, anchor or alias hides a key's identity.
    #[test]
    fn quoted_indicator_names_are_text_and_bare_ones_are_decorations() {
        for src in [
            "---\nmeta: {\"*\": important}\nother: x\n---\n",
            "---\nmeta: {'&team': inner}\nother: x\n---\n",
            "---\nmeta:\n  \"!x\": 1\nother: x\n---\n",
            "---\nitems:\n- '&a': 1\nother: x\n---\n",
        ] {
            assert_eq!(inspect(src).issue, None, "{src:?}");
            assert!(replace_scalar(src, "other", "y").is_ok(), "{src:?}");
        }
        for src in [
            "---\nmeta: {*a : important}\nother: x\n---\n",
            "---\nmeta: {&team inner: 1}\nother: x\n---\n",
            "---\nmeta:\n  !x key: 1\nother: x\n---\n",
            "---\nitems:\n- &a key: 1\nother: x\n---\n",
        ] {
            assert_eq!(inspect(src).issue, Some(DECORATED), "{src:?}");
            assert!(replace_scalar(src, "other", "y").is_err(), "{src:?}");
        }
    }

    /// Duplicate detection and lookups are linear: tens of thousands of keys,
    /// half of them duplicated, scan far faster than a quadratic pass could.
    #[test]
    fn large_frontmatter_scans_in_linear_time() {
        let scan_time = |n: usize| {
            let mut src = String::from("---\n");
            for k in 0..n {
                src.push_str(&format!("key{k}: v\nkey{k}: w\n"));
            }
            src.push_str("---\n");
            let started = std::time::Instant::now();
            let scan = inspect(&src);
            for k in (0..n).step_by(7) {
                assert_eq!(scan.writable(&format!("key{k}")), Err(DUPLICATE));
            }
            (started.elapsed(), scan.properties.len())
        };
        let (elapsed, count) = scan_time(12_000);
        assert_eq!(count, 24_000);
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "24k properties took {elapsed:?}"
        );
    }
}
