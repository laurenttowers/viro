//! Match immutable normalized UTF-8 offsets. Snapshot::splice maps them back
//! to the original bytes at publication time.
use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag};
use regex::{Regex, RegexBuilder};
use std::ops::Range;

const MAX_FILES: usize = 500;
const MAX_MATCHES: usize = 10_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;
pub(super) const NUL_NOTE: &str = "Contains NUL bytes. Check for UTF-16 or binary data.";

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Scope {
    #[default]
    Vault,
    Folder,
    Subtree,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Query {
    pub find: String,
    pub replacement: String,
    pub ignore_case: bool,
    pub word: bool,
    pub frontmatter: bool,
    pub code: bool,
    pub scope: Scope,
    pub folder: Option<String>,
}

pub(super) struct Hit {
    pub span: Range<usize>,
    pub line: usize,
    pub snippet: String,
    pub link: bool,
    pub selected: bool,
}

pub(super) struct File {
    pub path: String,
    pub base: Snapshot,
    pub hits: Vec<Hit>,
}

#[derive(Default)]
pub(super) struct Preview {
    pub files: Vec<File>,
    pub skipped: Vec<String>,
    pub count: usize,
}

pub(super) fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

impl Query {
    fn includes(&self, path: &str) -> bool {
        if self.scope == Scope::Vault {
            return true;
        }
        self.folder.as_deref().is_some_and(|dir| {
            folder(path) == dir
                || (self.scope == Scope::Subtree
                    && (dir.is_empty()
                        || path.strip_prefix(dir).is_some_and(|s| s.starts_with('/'))))
        })
    }

    fn matcher(&self) -> Result<Regex, String> {
        if self.find.contains('\0') || self.replacement.contains('\0') {
            return Err("Find and replace text cannot contain NUL bytes.".into());
        }
        if self.find.is_empty()
            || self.find.contains(['\r', '\n'])
            || self.replacement.contains(['\r', '\n'])
        {
            return Err("Enter literal text on one line to find and replace.".into());
        }
        let mut pattern = regex::escape(&self.find);
        if self.word {
            pattern = format!(r"\b{{start-half}}{pattern}\b{{end-half}}");
        }
        RegexBuilder::new(&pattern)
            .case_insensitive(self.ignore_case)
            .build()
            .map_err(|e| format!("Cannot search for this text. {e}"))
    }

    pub(super) fn scan(
        &self,
        store: &Store,
        paths: &[String],
        protected: &BTreeSet<String>,
        progress: &batch::Progress,
    ) -> Result<Preview, String> {
        let matcher = self.matcher()?;
        let mut preview = Preview::default();
        let mut bytes = 0usize;
        for (i, path) in paths.iter().enumerate() {
            progress.set(i, paths.len());
            if !self.includes(path) {
                continue;
            }
            if protected.contains(&path.to_lowercase()) {
                preview.skipped.push(protected_message(path));
                continue;
            }
            let base = match store.batch_base(path) {
                Ok(base) => base,
                Err(e) => {
                    preview.skipped.push(format!("{path} · {e}"));
                    continue;
                }
            };
            // BOM-less UTF-16 containing ASCII also decodes as valid UTF-8.
            if base.text.contains('\0') {
                preview.skipped.push(format!("{path} · {NUL_NOTE}"));
                continue;
            }
            let hits = self.hits(&base.text, &matcher, &mut preview.count)?;
            if hits.is_empty() {
                continue;
            }
            if preview.files.len() >= MAX_FILES {
                return Err(format!(
                    "More than {MAX_FILES} files match. Narrow the search or scope."
                ));
            }
            bytes = bytes.saturating_add(base.text.len());
            if bytes.saturating_add(self.replacement.len().saturating_mul(preview.count))
                > MAX_BYTES
            {
                return Err(
                    "Matching notes and replacements exceed 64 MiB. Narrow the search or scope."
                        .into(),
                );
            }
            preview.files.push(File {
                path: path.clone(),
                base,
                hits,
            });
        }
        Ok(preview)
    }

    fn hits(&self, text: &str, matcher: &Regex, count: &mut usize) -> Result<Vec<Hit>, String> {
        let body = crate::parse::frontmatter(text).map_or(text, |(_, body)| body);
        let offset = text.len() - body.len();
        let start = if self.frontmatter { 0 } else { offset };
        let mut hits = Vec::new();
        if !matcher.is_match(&text[start..]) {
            return Ok(hits);
        }
        let mut code = Vec::new();
        if !self.code {
            let parser = Parser::new_ext(
                body,
                Options::ENABLE_WIKILINKS | Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES,
            );
            for (event, range) in parser.into_offset_iter() {
                if matches!(event, Event::Start(Tag::CodeBlock(_)) | Event::Code(_)) {
                    code.push(range);
                }
            }
        }
        // Sorted destination paths only. Masking is confined to link detection,
        // never to the literal search or the bytes used for the edit.
        let mut links = crate::parse::link_target_spans(&text[start..]).peekable();
        let mut link_end = 0;
        let mut code = code.into_iter().peekable();
        let mut line = 1;
        let mut cursor = 0;
        for found in matcher.find_iter(&text[start..]) {
            let span = start + found.start()..start + found.end();
            if text[span.clone()] == self.replacement {
                continue;
            }
            while code.peek().is_some_and(|r| offset + r.end <= span.start) {
                code.next();
            }
            if code.peek().is_some_and(|r| offset + r.start < span.end) {
                continue;
            }
            while let Some(range) = links.next_if(|r| start + r.start < span.end) {
                link_end = link_end.max(start + range.end);
            }
            *count += 1;
            if *count > MAX_MATCHES {
                return Err(format!(
                    "More than {MAX_MATCHES} matches. Narrow the search or scope."
                ));
            }
            line += text[cursor..span.start].matches('\n').count();
            cursor = span.end;
            let left = text[..span.start]
                .chars()
                .rev()
                .take(18)
                .take_while(|c| !matches!(c, '\r' | '\n'))
                .map(char::len_utf8)
                .sum::<usize>();
            let right = text[span.end..]
                .chars()
                .take(18)
                .take_while(|c| !matches!(c, '\r' | '\n'))
                .map(char::len_utf8)
                .sum::<usize>();
            let before = &text[span.start - left..span.start];
            let after = &text[span.end..span.end + right];
            let short = |s: &str| match s.char_indices().nth(32) {
                Some((end, _)) => format!("{}…", &s[..end]),
                None => s.to_owned(),
            };
            let snippet = format!(
                "{before}{}{after} → {before}{}{after}",
                short(found.as_str()),
                short(&self.replacement)
            );
            hits.push(Hit {
                line,
                snippet,
                link: link_end > span.start,
                span,
                selected: true,
            });
        }
        Ok(hits)
    }
}
