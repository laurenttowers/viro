//! Byte-preserving edits of simple YAML frontmatter scalars.
//!
//! Nothing here reserializes YAML. A property is writable only when its value is
//! a single-line plain, single-quoted or double-quoted scalar whose exact byte
//! span is known. Every other byte of the file (comments, order, spacing, line
//! endings, an optional BOM and the body) is copied through unchanged. Anything
//! that cannot be span-replaced safely is reported as read-only with a reason.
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
    /// Exact bytes replaced by an edit. For an empty value this starts right
    /// after the colon and also covers any trailing spaces.
    pub span: Range<usize>,
    pub quote: Quote,
    /// The decoded value.
    pub text: String,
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
    /// Names that appear as nested (indented) keys.
    nested: Vec<String>,
}

impl FrontmatterScan {
    fn find(&self, key: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.key == key)
    }

    /// The writable scalar for `key`, or the reason it cannot be written.
    pub(super) fn writable(&self, key: &str) -> Result<&Scalar, &'static str> {
        if let Some(issue) = self.issue {
            return Err(issue);
        }
        if !self.present {
            return Err("This note has no frontmatter.");
        }
        match self.find(key).map(|p| &p.kind) {
            Some(Kind::WritableScalar(s)) => Ok(s),
            Some(Kind::ReadOnly(reason)) => Err(reason),
            None if self.nested.iter().any(|k| k == key) => Err(NESTED),
            None => Err("This property is not in the note's frontmatter."),
        }
    }
}

const NESTED: &str = "Nested or multi-line values are edited in the Markdown source.";
const LIST: &str = "Lists are edited in the Markdown source.";
const COMMENT: &str = "Values with an inline comment are edited in the Markdown source.";
const AMBIGUOUS: &str = "This value uses YAML syntax that can't be edited safely here.";
// Later lines may belong to the string, so no line after it can be trusted.
const UNCLOSED: &str =
    "A quoted value continues past its line, so this frontmatter is edited in the Markdown source.";

fn line_body(raw: &str) -> &str {
    let line = raw.strip_suffix('\n').unwrap_or(raw);
    line.strip_suffix('\r').unwrap_or(line)
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// Reads a top-level `key:` and returns the decoded key, whether it is plain,
/// and the byte index of the colon.
fn split_key(line: &str) -> Option<(String, bool, usize)> {
    if let Some(quote) = line.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let close = closing_quote(line, quote)?;
        let rest = &line[close + 1..];
        if !rest.starts_with(':') || !rest[1..].chars().next().is_none_or(is_blank) {
            return None;
        }
        let key = decode(&line[1..close], quote).unwrap_or_else(|| line[1..close].to_owned());
        return Some((key, false, close + 1));
    }
    let bytes = line.as_bytes();
    let colon = (0..bytes.len())
        .find(|&i| bytes[i] == b':' && bytes.get(i + 1).is_none_or(|&b| b == b' ' || b == b'\t'))?;
    Some((line[..colon].trim_end().to_owned(), true, colon))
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

/// Decodes the inside of a quoted scalar. Only escapes that map to a single
/// printable character are accepted.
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
        return Kind::WritableScalar(Scalar {
            span: base + after..base + line.len(),
            quote: Quote::Plain,
            text: String::new(),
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

/// Inspects a document's frontmatter without changing it. Accepts an optional
/// UTF-8 BOM and LF or CRLF line endings; the block closes with `---` or `...`.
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
        if matches!(line.trim_end(), "---" | "...") {
            close = Some(base);
            break;
        }
        let trimmed = line.trim_start_matches(is_blank);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with(is_blank) {
            let item = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            if let Some((key, _, _)) = split_key(item) {
                scan.nested.push(key);
            }
            mark(&mut scan, current, NESTED);
            continue;
        }
        if line == "-" || line.starts_with("- ") || line.starts_with("-\t") {
            mark(&mut scan, current, LIST);
            continue;
        }
        if line.starts_with('?') {
            scan.issue
                .get_or_insert("Complex YAML keys are edited in the Markdown source.");
            continue;
        }
        let Some((key, plain, colon)) = split_key(line) else {
            scan.issue
                .get_or_insert("A frontmatter line is not a simple `key: value` pair.");
            current = None;
            continue;
        };
        let kind = if key == "<<" {
            Kind::ReadOnly("Merge keys are edited in the Markdown source.")
        } else if !plain {
            Kind::ReadOnly("Quoted property names are edited in the Markdown source.")
        } else if key.is_empty() || starts_with_indicator(&key) || has_comment(&key) {
            Kind::ReadOnly(AMBIGUOUS)
        } else if COMPUTED.contains(&key.as_str()) {
            Kind::ReadOnly("Viro computes this field.")
        } else {
            classify(line, base, colon + 1)
        };
        if kind == Kind::ReadOnly(UNCLOSED) {
            scan.issue.get_or_insert(UNCLOSED);
        }
        current = Some(scan.properties.len());
        scan.properties.push(Property { key, kind });
    }
    match close {
        Some(at) => scan.close = at,
        None => {
            scan.issue = Some("The frontmatter is not closed.");
            scan.close = source.len();
        }
    }
    let duplicated: Vec<bool> = scan
        .properties
        .iter()
        .map(|p| scan.properties.iter().filter(|q| q.key == p.key).count() > 1)
        .collect();
    for (p, dup) in scan.properties.iter_mut().zip(duplicated) {
        if dup {
            p.kind = Kind::ReadOnly("This property is listed more than once in the frontmatter.");
        }
    }
    scan
}

fn needs_quotes(value: &str) -> bool {
    value.is_empty()
        || value.trim() != value
        || starts_with_indicator(value)
        || has_mapping_colon(value)
        || has_comment(value)
}

fn encode(value: &str, quote: Quote) -> Result<String, &'static str> {
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'))
    {
        return Err("Property values must be a single line without control characters.");
    }
    Ok(match quote {
        Quote::Double => format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")),
        Quote::Single => format!("'{}'", value.replace('\'', "''")),
        Quote::Plain if needs_quotes(value) => encode(value, Quote::Single)?,
        Quote::Plain => value.to_owned(),
    })
}

/// Re-reads an edited document and confirms the property now holds `value`.
fn verified(out: String, key: &str, value: &str) -> Result<String, &'static str> {
    match inspect(&out).writable(key) {
        Ok(s) if s.text == value => Ok(out),
        _ => Err("Viro could not write this value safely."),
    }
}

/// Replaces only the value bytes of an existing writable scalar.
pub(super) fn replace_scalar(
    source: &str,
    key: &str,
    new_value: &str,
) -> Result<String, &'static str> {
    let scan = inspect(source);
    let scalar = scan.writable(key)?;
    let encoded = encode(new_value, scalar.quote)?;
    let mut out = String::with_capacity(source.len() + encoded.len() + 1);
    out.push_str(&source[..scalar.span.start]);
    if scalar.empty {
        out.push(' ');
    }
    out.push_str(&encoded);
    out.push_str(&source[scalar.span.end..]);
    verified(out, key, new_value)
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
    if scan.present && (scan.find(key).is_some() || scan.nested.iter().any(|k| k == key)) {
        return replace_scalar(source, key, new_value);
    }
    if !is_writable_lane_key(key) {
        return Err("This property name can't be written safely.");
    }
    let encoded = encode(new_value, Quote::Plain)?;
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
    verified(out, key, new_value)
}

/// Whether `key` can be added to frontmatter as a plain YAML property name.
pub(super) fn is_writable_lane_key(key: &str) -> bool {
    let reserved = ["true", "false", "null", "yes", "no", "on", "off", "~"];
    !key.is_empty()
        && key.trim() == key
        && !COMPUTED.contains(&key)
        && !reserved.iter().any(|r| r.eq_ignore_ascii_case(key))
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
    fn lf_and_dot_terminated_frontmatter() {
        let src = "---\nstatus: todo\n...\nbody";
        let out = replace_scalar(src, "status", "done").unwrap();
        assert_eq!(out, "---\nstatus: done\n...\nbody");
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
        ] {
            let out = replace_scalar(src, "k", value).unwrap();
            assert_eq!(out, format!("---\n{expected}\n---\n"), "{value:?}");
            assert_eq!(writable(&out, "k").text, value);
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
    fn empty_values_are_writable_and_gain_one_space() {
        let src = "---\nstatus:\nnext:   \n---\n";
        assert_eq!(
            replace_scalar(src, "status", "todo").unwrap(),
            "---\nstatus: todo\nnext:   \n---\n"
        );
        assert_eq!(
            replace_scalar(src, "next", "x").unwrap(),
            "---\nstatus:\nnext: x\n---\n"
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
        let src = "---\nmeta:\n  status: todo\n---\n";
        assert_eq!(reason(src, "status"), NESTED);
        assert!(set_or_insert_scalar(src, "status", "done").is_err());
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
            "---\ndue date: 2026-01-01\n---\n\n# Note\n"
        );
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
}
