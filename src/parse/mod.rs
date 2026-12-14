mod links;
mod resolver;
use rayon::prelude::*;
pub use resolver::Index;
use std::{collections::HashMap, path::Path, sync::Arc, time::SystemTime};
#[derive(Default, Clone)]
pub struct Info {
    // All offsets refer to this immutable LF-normalized snapshot, including on reload.
    pub created: u64,
    pub modified: u64,
    pub words: usize,
    pub source: Arc<str>,
    pub folded: Arc<str>,
    pub headings: Arc<[usize]>,
    pub lines: Arc<[usize]>,
    pub tags: Vec<String>,
    pub conflict: Option<String>,
    pub cuts: usize,
    pub preview: String,
}
pub struct Reference {
    pub wiki: bool,
    pub target: String,
    pub offset: usize,
}
pub struct File {
    pub stamp: (SystemTime, u64),
    pub data: Option<(Info, Vec<Reference>)>,
}
pub type Files = HashMap<String, File>;
#[derive(Default)]
pub struct Refresh {
    pub changed: usize,
    pub warnings: Vec<String>,
    pub media_changed: bool,
}

/// Decodes a note: UTF-8 (with or without a BOM), UTF-16 with a BOM, or
/// otherwise Windows-1252, the usual encoding of older Windows notes. A note
/// is never dropped for its encoding.
pub fn decode(bytes: Vec<u8>) -> String {
    let utf16 = |bytes: &[u8], word: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&c| word(c)).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, u16::from_be_bytes);
    }
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => {
            // Windows-1252 differs from Latin-1 only in 0x80..=0x9F.
            const HIGH: [char; 32] = [
                '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}',
                'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›',
                'œ', '\u{9D}', 'ž', 'Ÿ',
            ];
            e.into_bytes()
                .into_iter()
                .map(|b| match b {
                    0x80..=0x9F => HIGH[usize::from(b - 0x80)],
                    _ => char::from(b),
                })
                .collect()
        }
    }
}

pub fn excluded_directory(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

pub fn refresh_index(
    root: &Path,
    files: &mut Files,
    changed: &[std::path::PathBuf],
    verify_content: bool,
) -> Result<Refresh, String> {
    refresh_index_cancellable(
        root,
        files,
        changed,
        verify_content,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// Scan into a private delta. Cancellation never publishes a partial inventory.
pub fn refresh_index_cancellable(
    root: &Path,
    files: &mut Files,
    changed: &[std::path::PathBuf],
    verify_content: bool,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<Refresh, String> {
    let cancelled = || stop.load(std::sync::atomic::Ordering::Relaxed);
    if !root.is_dir() {
        return Err("Space directory unavailable".into());
    }
    let changed: std::collections::HashSet<_> = changed
        .iter()
        .filter_map(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    let mut report = Refresh::default();
    let mut seen = HashMap::new();
    // Entries under a folder or file that could not be read are kept as they
    // were, rather than treated as deleted. An error without a path keeps all.
    let mut complete = true;
    let mut unknown: Vec<String> = Vec::new();
    let relative_name = |p: &Path| {
        p.strip_prefix(root)
            .ok()
            .and_then(|r| r.to_str())
            .map(|r| r.replace('\\', "/"))
    };
    for entry in walkdir::WalkDir::new(root).into_iter().filter_entry(|e| {
        e.depth() == 0
            || !e.file_type().is_dir()
            || (!excluded_directory(e.file_name()) && !hidden(e))
    }) {
        if cancelled() {
            return Err("Indexing canceled".into());
        }
        let e = match entry {
            Ok(e) => e,
            Err(e) if e.depth() == 0 => return Err("Cannot enumerate space".into()),
            Err(e) => {
                match e.path().and_then(relative_name) {
                    Some(name) => {
                        report.warnings.push(format!("Cannot read {name}: {e}"));
                        unknown.push(name);
                    }
                    None => {
                        complete = false;
                        report
                            .warnings
                            .push(format!("Cannot enumerate an entry: {e}"));
                    }
                }
                continue;
            }
        };
        if !e.file_type().is_file() {
            continue;
        }
        let Ok(relative) = e.path().strip_prefix(root) else {
            continue;
        };
        let Some(name) = relative.to_str() else {
            report.warnings.push("Unsupported file name".into());
            continue;
        };
        let name = name.replace('\\', "/");
        match e
            .metadata()
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())))
        {
            Some(stamp) => {
                seen.insert(name, stamp);
            }
            None => {
                report
                    .warnings
                    .push(format!("Metadata unavailable: {name}"));
                unknown.push(name);
            }
        }
    }
    let delta: Vec<_> = seen
        .par_iter()
        .filter_map(|(n, &stamp)| {
            if cancelled() {
                return None;
            }
            let old = files.get(n);
            let dirty = old.is_none_or(|f| f.stamp != stamp) || changed.contains(n);
            let markdown = n.to_ascii_lowercase().ends_with(".md");
            if !dirty && !(verify_content && markdown) {
                return None;
            }
            let data = if markdown {
                let bytes = match std::fs::read(root.join(n)) {
                    Ok(raw) => decode(raw),
                    Err(e) => return Some((n, Err(format!("{n}: {e}")))),
                };
                if !dirty {
                    if let Some((info, _)) = old.and_then(|f| f.data.as_ref()) {
                        let text = bytes.trim_start_matches('\u{feff}');
                        if text == info.source.as_ref()
                            || (text.contains("\r\n")
                                && text.replace("\r\n", "\n") == info.source.as_ref())
                        {
                            return None;
                        }
                    }
                }
                let template = n
                    .split('/')
                    .any(|part| part.eq_ignore_ascii_case("_templates"));
                let (mut info, refs) = scan_document(&bytes, template);
                let seconds = |t: SystemTime| {
                    t.duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                };
                info.created = root
                    .join(n)
                    .metadata()
                    .and_then(|m| m.created())
                    .map_or(0, seconds);
                info.modified = seconds(stamp.0);
                Some((info, refs))
            } else {
                None
            };
            Some((n, Ok(File { stamp, data })))
        })
        .collect();
    if cancelled() {
        return Err("Indexing canceled".into());
    }
    if complete {
        let under = |n: &str| {
            unknown.iter().any(|p| {
                n.strip_prefix(p.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
        };
        let old = files.len();
        files.retain(|n, file| {
            let present = seen.contains_key(n) || under(n);
            report.media_changed |= !present && file.data.is_none();
            present
        });
        report.changed = old - files.len();
    }
    for (name, result) in delta {
        match result {
            Ok(file) => {
                if file.data.is_none() && files.contains_key(name) {
                    report.media_changed = true
                } else {
                    report.changed += 1
                }
                files.insert(name.clone(), file);
            }
            Err(warning) => {
                report.warnings.push(warning);
                // Quarantine unreadable text. Never expose stale note bodies or classify them as attachments.
                report.changed += usize::from(files.remove(name).is_some());
            }
        }
    }
    Ok(report)
}
pub fn frontmatter(src: &str) -> Option<(&str, &str)> {
    let rest = src.strip_prefix("---\n")?;
    let mut start = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&rest[..start], &rest[start + line.len()..]));
        }
        start += line.len();
    }
    None
}
pub fn scan(s: &str) -> (Info, Vec<Reference>) {
    scan_document(s, false)
}
fn scan_document(s: &str, template: bool) -> (Info, Vec<Reference>) {
    let s = s.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut info = Info {
        cuts: s.matches("(not in Orin)").count(),
        ..Default::default()
    };
    let mut refs = vec![];
    let mut body = s.as_str();
    if let Some((yaml, b)) = frontmatter(&s) {
        body = b.trim_start();
        let mut list = false;
        for l in yaml.lines() {
            if let Some(tags) = l.strip_prefix("tags:") {
                list = true;
                info.tags
                    .extend(tags.trim().trim_matches(['[', ']']).split(',').map(tag));
            } else if list && l.trim().starts_with("- ") {
                info.tags.push(tag(&l.trim()[2..]))
            } else {
                list = false
            }
        }
    }
    info.words = body.split_whitespace().count();
    let preview = body
        .split_once("<!-- tldr:start -->")
        .and_then(|(_, b)| b.split_once("<!-- tldr:end -->"))
        .map(|(a, _)| a.trim())
        .unwrap_or_else(|| {
            body.lines()
                .find(|l| !(l.trim().is_empty() || l.starts_with('#') || l.starts_with("<!--")))
                .and_then(|l| body.find(l).map(|i| &body[i..]))
                .unwrap_or("")
                .split("\n\n")
                .next()
                .unwrap_or("")
        });
    info.preview = preview.chars().take(4000).collect();
    let body_start = frontmatter(&s).map_or(0, |(_, body)| s.len() - body.len());
    // Template comments contain intentional instructions with vault references.
    let mut comment = (!template).then_some(false);
    let mut fence = None;
    let mut headings = Vec::new();
    let mut lines = Vec::new();
    let mut end = 0;
    for line in s.lines() {
        lines.push(end);
        end += line.len() + 1;
        let l = line.trim_start();
        if end - 1 - line.len() < body_start {
            links::line(
                l,
                end - 1 - l.len(),
                &mut refs,
                &mut Vec::new(),
                &mut comment,
            );
            continue;
        }
        if comment == Some(true) {
            links::line(
                l,
                end - 1 - l.len(),
                &mut refs,
                &mut info.tags,
                &mut comment,
            );
            continue;
        }
        if let Some((c, n)) = fence {
            if l.starts_with(c) && l.trim_end().chars().all(|x| x == c) && l.trim_end().len() >= n {
                fence = None
            }
            continue;
        }
        if l.starts_with("```") || l.starts_with("~~~") {
            let c = l.chars().next().unwrap();
            fence = Some((c, l.chars().take_while(|&x| x == c).count()));
            continue;
        }
        if line.starts_with("> [!warning] Orin conflict") {
            info.conflict = Some(line.into())
        }
        let base = end - 1 - l.len();
        if l.starts_with('#') && l.trim_start_matches('#').starts_with(' ') {
            headings.push(base)
        }
        links::line(l, base, &mut refs, &mut info.tags, &mut comment);
    }
    info.headings = headings.into();
    info.lines = lines.into();
    info.folded = s.to_lowercase().into();
    info.source = s.into();
    info.tags.retain(|s| !s.is_empty());
    info.tags.sort();
    info.tags.dedup();
    (info, refs)
}
fn tag(t: &str) -> String {
    t.trim()
        .trim_matches(['\'', '"'])
        .trim_start_matches('#')
        .into()
}
#[cfg(test)]
mod tests;
#[cfg(windows)]
fn hidden(e: &walkdir::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    e.metadata().is_ok_and(|m| m.file_attributes() & 2 != 0)
}
#[cfg(not(windows))]
fn hidden(_: &walkdir::DirEntry) -> bool {
    false
}
