//! An on-demand comparison of one immutable disk snapshot with the current draft.
use super::*;
use std::ops::Range;

const CONTEXT: usize = 2;
const MAX_BYTES: usize = 1024 * 1024;
const MAX_LINES: usize = 8192;
const MAX_LINE_BYTES: usize = 4096;
const MAX_CELLS: usize = 1_000_000;
const MAX_EDIT_DISTANCE: usize = 256;
const DISK_PAGE_BYTES: usize = 8192;

#[derive(Default)]
pub(super) struct View {
    // Replacing the reviewed snapshot replaces this entire view.
    cached: Option<(u64, Comparison)>,
    full_disk: bool,
    page: usize,
}

enum Comparison {
    Matches,
    MetadataOnly,
    TooLarge,
    Changes(Changes),
}

struct Changes {
    rows: Vec<Row>,
    starts: Vec<usize>,
    added: usize,
    removed: usize,
    active: usize,
}

enum Row {
    Header(usize),
    Context(String),
    Removed(String),
    Added(String),
}

enum Edit {
    Same(usize, usize),
    Remove(usize),
    Add(usize),
}

impl Comparison {
    fn new(disk: &Snapshot, base: &Snapshot, draft: &str) -> Self {
        if disk.text == draft {
            // Snapshot equality also checks raw bytes. With identical normalized
            // text, only BOMs and CRLF normalization can explain a mismatch.
            return if disk.text == base.text && disk != base {
                Self::MetadataOnly
            } else {
                Self::Matches
            };
        }
        match changes(&disk.text, draft, CONTEXT) {
            Some(changes) => Self::Changes(changes),
            None => Self::TooLarge,
        }
    }

    fn summary(&self) -> String {
        match self {
            Self::Matches => "Draft and disk text match".into(),
            Self::MetadataOnly => "Text matches — only file encoding or line endings differ".into(),
            Self::TooLarge => {
                "Text differs — too large for a line comparison. Showing full disk text.".into()
            }
            Self::Changes(c) => format!(
                "{} {}  ·  +{} draft / -{} disk lines",
                c.starts.len(),
                if c.starts.len() == 1 {
                    "difference"
                } else {
                    "differences"
                },
                c.added,
                c.removed,
            ),
        }
    }
}

fn lines(text: &str) -> Option<Vec<&str>> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let mut lines = Vec::new();
    for line in text.split_inclusive('\n') {
        if lines.len() == MAX_LINES {
            return None;
        }
        lines.push(line);
    }
    Some(lines)
}

// Trim common edges before budgeting the longest-common-subsequence table.
fn edits(disk: &[&str], draft: &[&str]) -> Option<Vec<Edit>> {
    let prefix = disk.iter().zip(draft).take_while(|(a, b)| a == b).count();
    let suffix = disk[prefix..]
        .iter()
        .rev()
        .zip(draft[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &disk[prefix..disk.len() - suffix];
    let b = &draft[prefix..draft.len() - suffix];
    // Intern once so even long, nearly identical lines cost one integer
    // comparison per cell. IDs are assigned in input order.
    let mut ids = std::collections::HashMap::new();
    let keys: Vec<_> = a
        .iter()
        .chain(b)
        .map(|line| {
            let next = ids.len();
            *ids.entry(*line).or_insert(next)
        })
        .collect();
    let (left, right) = keys.split_at(a.len());
    let mut out = Vec::with_capacity(disk.len() + draft.len());
    out.extend((0..prefix).map(|i| Edit::Same(i, i)));
    if (left.len() + 1) * (right.len() + 1) <= MAX_CELLS {
        lcs_edits(left, right, prefix, &mut out);
    } else {
        myers_edits(left, right, prefix, &mut out)?;
    }
    out.extend((0..suffix).map(|k| Edit::Same(disk.len() - suffix + k, draft.len() - suffix + k)));
    Some(out)
}

// Prefer removing disk lines on ties, so replacements always read '-' then '+'.
fn lcs_edits(left: &[usize], right: &[usize], prefix: usize, out: &mut Vec<Edit>) {
    let stride = right.len() + 1;
    let cells = (left.len() + 1) * stride;
    let mut lcs = vec![0u16; cells];
    for (i, x) in left.iter().enumerate().rev() {
        for (j, y) in right.iter().enumerate().rev() {
            let k = i * stride + j;
            lcs[k] = if x == y {
                1 + lcs[k + stride + 1]
            } else {
                lcs[k + stride].max(lcs[k + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < left.len() || j < right.len() {
        let k = i * stride + j;
        if i < left.len() && j < right.len() && left[i] == right[j] {
            out.push(Edit::Same(prefix + i, prefix + j));
            i += 1;
            j += 1;
        } else if j == right.len() || (i < left.len() && lcs[k + stride] >= lcs[k + 1]) {
            out.push(Edit::Remove(prefix + i));
            i += 1;
        } else {
            out.push(Edit::Add(prefix + j));
            j += 1;
        }
    }
}

// For large spans, bound work by edit distance instead of the distance
// between edits. Each trace row stores the furthest disk index reachable
// with d edits, indexed by the number of removals (one entry per diagonal).
fn myers_edits(left: &[usize], right: &[usize], prefix: usize, out: &mut Vec<Edit>) -> Option<()> {
    fn predecessor(previous: &[usize], removed: usize) -> usize {
        if removed > 0 && (removed == previous.len() || previous[removed - 1] >= previous[removed])
        {
            removed - 1
        } else {
            removed
        }
    }

    // The common prefix has already been consumed. Keeping only d + 1
    // positions per row bounds the entire traceback to about 33k entries.
    let mut trace = vec![vec![0]];
    let mut removed = 'search: {
        for d in 1..=MAX_EDIT_DISTANCE {
            let previous = &trace[d - 1];
            let mut row = Vec::with_capacity(d + 1);
            for removed in 0..=d {
                let prev = predecessor(previous, removed);
                let mut x = previous[prev] + (removed - prev);
                // x - y = removals - additions on this diagonal.
                let mut y = x + d - 2 * removed;
                while x < left.len() && y < right.len() && left[x] == right[y] {
                    x += 1;
                    y += 1;
                }
                if x == left.len() && y == right.len() {
                    break 'search removed;
                }
                row.push(x);
            }
            trace.push(row);
        }
        return None;
    };

    // Walk back over each run of matching lines and the edit preceding it.
    let start = out.len();
    let (mut x, mut y) = (left.len(), right.len());
    for (d, previous) in trace.iter().enumerate().rev() {
        let prev = predecessor(previous, removed);
        let px = previous[prev];
        let py = px + d - 2 * prev;
        while x > px && y > py {
            x -= 1;
            y -= 1;
            out.push(Edit::Same(prefix + x, prefix + y));
        }
        out.push(if removed == prev {
            Edit::Add(prefix + py)
        } else {
            Edit::Remove(prefix + px)
        });
        (x, y, removed) = (px, py, prev);
    }
    out[start..].reverse();
    Some(())
}

fn display_line(line: &str) -> String {
    let body = line.strip_suffix('\n').unwrap_or(line);
    let end = body.floor_char_boundary(MAX_LINE_BYTES);
    let mut text = body[..end].to_owned();
    if end < body.len() {
        text.push_str(&format!("… (+{} bytes)", body.len() - end));
    }
    if !line.ends_with('\n') {
        text.push_str("  [no final newline]");
    }
    text
}

fn changes(disk: &str, draft: &str, context: usize) -> Option<Changes> {
    let disk = lines(disk)?;
    let draft = lines(draft)?;
    let edits = edits(&disk, &draft)?;
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for (i, edit) in edits.iter().enumerate() {
        match edit {
            Edit::Same(..) => continue,
            Edit::Remove(_) => removed += 1,
            Edit::Add(_) => added += 1,
        }
        let start = i.saturating_sub(context);
        let end = (i + 1).saturating_add(context).min(edits.len());
        if let Some(last) = ranges.last_mut().filter(|last| start <= last.end) {
            last.end = end;
        } else {
            ranges.push(start..end);
        }
    }
    let mut rows = Vec::new();
    let mut starts = Vec::with_capacity(ranges.len());
    for range in ranges {
        rows.push(Row::Header(starts.len()));
        starts.push(rows.len() - 1);
        for edit in &edits[range] {
            rows.push(match *edit {
                Edit::Same(i, j) => Row::Context(format!(
                    "  {:>4} {:>4}  {}",
                    i + 1,
                    j + 1,
                    display_line(disk[i])
                )),
                Edit::Remove(i) => {
                    Row::Removed(format!("- {:>4}       {}", i + 1, display_line(disk[i])))
                }
                Edit::Add(j) => {
                    Row::Added(format!("+      {:>4}  {}", j + 1, display_line(draft[j])))
                }
            });
        }
    }
    Some(Changes {
        rows,
        starts,
        added,
        removed,
        active: 0,
    })
}

impl View {
    fn update(&mut self, disk: &Snapshot, base: &Snapshot, draft: &str, revision: u64) -> bool {
        if self
            .cached
            .as_ref()
            .is_some_and(|(rev, _)| *rev == revision)
        {
            return false;
        }
        self.cached = Some((revision, Comparison::new(disk, base, draft)));
        true
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        disk: &Snapshot,
        base: &Snapshot,
        draft: &str,
        revision: u64,
    ) {
        let mut reset = self.update(disk, base, draft, revision);
        let Some((_, comparison)) = &mut self.cached else {
            return;
        };
        ui.strong(comparison.summary());
        let oversized = matches!(comparison, Comparison::TooLarge);
        if !oversized {
            ui.horizontal_wrapped(|ui| {
                if ui_chip_button(ui, "Changes", !self.full_disk).clicked() {
                    self.full_disk = false;
                    reset = true;
                }
                if ui_chip_button(ui, "Full disk text", self.full_disk).clicked() {
                    self.full_disk = true;
                }
                if let Comparison::Changes(c) = comparison {
                    if !self.full_disk {
                        reset |= c.navigation(ui);
                    }
                }
            });
        }
        if self.full_disk || oversized {
            show_disk(ui, &disk.text, &mut self.page);
        } else if let Comparison::Changes(c) = comparison {
            c.show(ui, reset);
        }
    }
}

impl Changes {
    fn step(&mut self, by: isize) -> bool {
        let next = self
            .active
            .saturating_add_signed(by)
            .min(self.starts.len().saturating_sub(1));
        let changed = next != self.active;
        self.active = next;
        changed
    }

    fn navigation(&mut self, ui: &mut Ui) -> bool {
        let previous = ui_button_enabled(
            ui,
            self.active > 0,
            "Previous difference",
            ButtonVariant::Ghost,
        )
        .clicked();
        ui.label(format!("{} / {}", self.active + 1, self.starts.len()));
        let next = ui_button_enabled(
            ui,
            self.active + 1 < self.starts.len(),
            "Next difference",
            ButtonVariant::Ghost,
        )
        .clicked();
        self.step(next as isize - previous as isize)
    }

    fn show(&self, ui: &mut Ui, jump: bool) {
        let height = ui.text_style_height(&TextStyle::Monospace);
        let pitch = height + ui.spacing().item_spacing.y;
        let t = tokens();
        ScrollArea::both()
            .id_salt("changes")
            .max_height(160.)
            .auto_shrink([false, true])
            .show_rows(ui, height, self.rows.len(), |ui, range| {
                // Request a scroll only on a navigation event. The target can
                // be outside the rows currently materialized by show_rows.
                if jump {
                    let y = (self.starts[self.active] as f32 - range.start as f32) * pitch;
                    let pos = ui.max_rect().min + vec2(0., y);
                    ui.scroll_to_rect(Rect::from_min_size(pos, vec2(1., height)), Some(Align::Min));
                }
                for row in &self.rows[range] {
                    let text = match row {
                        Row::Header(i) => {
                            RichText::new(format!("  Disk Draft   Difference {}", i + 1)).color(
                                if *i == self.active {
                                    t.accent
                                } else {
                                    t.secondary
                                },
                            )
                        }
                        Row::Context(s) => RichText::new(s).color(t.secondary),
                        Row::Removed(s) => {
                            RichText::new(s).background_color(t.error.gamma_multiply(0.16))
                        }
                        Row::Added(s) => {
                            RichText::new(s).background_color(t.success.gamma_multiply(0.16))
                        }
                    };
                    ui.add(Label::new(text.monospace()).extend());
                }
            });
    }
}

// Bound layout even for a single huge line. Adjacent pages share the same
// UTF-8 boundary, so no character is skipped or duplicated.
fn disk_page(text: &str, page: usize) -> &str {
    let start = text.floor_char_boundary(page * DISK_PAGE_BYTES);
    let end = text.floor_char_boundary((page + 1) * DISK_PAGE_BYTES);
    &text[start..end]
}

fn show_disk(ui: &mut Ui, text: &str, page: &mut usize) {
    let count = text.len().div_ceil(DISK_PAGE_BYTES);
    if count > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui_button_enabled(ui, *page > 0, "Previous page", ButtonVariant::Ghost).clicked() {
                *page -= 1;
            }
            ui.label(format!("Page {} of {count}", *page + 1));
            if ui_button_enabled(ui, *page + 1 < count, "Next page", ButtonVariant::Ghost).clicked()
            {
                *page += 1;
            }
        });
    }
    ScrollArea::vertical()
        .id_salt(("disk", *page))
        .max_height(160.)
        .show(ui, |ui| {
            if text.is_empty() {
                ui.weak("The disk file is empty.");
            } else {
                ui.monospace(disk_page(text, *page));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::super::tests::store;
    use super::*;

    #[test]
    fn insert_delete_and_replace_have_context_and_independent_line_numbers() {
        let disk = "a\nb\nc\nd\nremove\ne\nf\ng\nold\n";
        let draft = "new\na\nb\nc\nd\ne\nf\ng\nedited\n";
        let c = changes(disk, draft, 1).unwrap();
        assert_eq!((c.added, c.removed), (2, 2));
        assert_eq!(c.starts, [0, 3, 7]);
        assert!(matches!(&c.rows[1], Row::Added(s) if s == "+         1  new"));
        assert!(matches!(&c.rows[2], Row::Context(s) if s == "     1    2  a"));
        assert!(matches!(&c.rows[5], Row::Removed(s) if s == "-    5       remove"));
        assert!(matches!(&c.rows[9], Row::Removed(s) if s.ends_with("old")));
        assert!(matches!(&c.rows[10], Row::Added(s) if s.ends_with("edited")));
        assert_eq!(changes(disk, draft, 2).unwrap().starts, [0]);
    }

    #[test]
    fn empty_files_and_missing_final_newlines_are_distinct() {
        let c = changes("", "\nα", 0).unwrap();
        assert_eq!((c.added, c.removed), (2, 0));
        assert!(matches!(&c.rows[2], Row::Added(s) if s.ends_with("α  [no final newline]")));
        let c = changes("one\n", "", 0).unwrap();
        assert_eq!((c.added, c.removed), (0, 1));
        let c = changes("one", "one\n", 2).unwrap();
        assert_eq!((c.added, c.removed), (1, 1));
    }

    #[test]
    fn only_raw_encoding_or_line_break_changes_get_the_metadata_notice() {
        let (_fixture, store) = store();
        let base = store.create("base.md", "same\n").unwrap();
        let crlf = store.create("crlf.md", "same\r\n").unwrap();
        let bom = store.create("bom.md", "\u{feff}same\n").unwrap();
        for disk in [crlf, bom] {
            assert_eq!(
                Comparison::new(&disk, &base, "same\n").summary(),
                "Text matches — only file encoding or line endings differ"
            );
        }
        assert!(matches!(
            Comparison::new(&base, &base, "same\n"),
            Comparison::Matches
        ));
        let old = store.create("old.md", "old\n").unwrap();
        assert!(matches!(
            Comparison::new(&base, &old, "same\n"),
            Comparison::Matches
        ));
    }

    #[test]
    fn large_comparisons_stop_at_the_limits_but_keep_every_disk_character() {
        let many = "\n".repeat(MAX_LINES + 1);
        assert!(changes(&many, "", 2).is_none());
        assert!(changes(&"a\n".repeat(1000), &"b\n".repeat(1000), 2).is_none());
        let long = format!("{}🍎tail", "a".repeat(DISK_PAGE_BYTES - 1));
        assert!(changes(&"a".repeat(MAX_BYTES + 1), "draft", 2).is_none());
        assert_eq!(
            format!("{}{}", disk_page(&long, 0), disk_page(&long, 1)),
            long
        );
        let common = "common\n".repeat(4000);
        let c = changes(
            &format!("{common}old\n{common}"),
            &format!("{common}new\n{common}"),
            2,
        )
        .unwrap();
        assert_eq!(c.rows.len(), 7);
    }

    #[test]
    fn long_lines_compare_in_full_and_only_the_display_is_shortened() {
        let prefix = "a".repeat(MAX_LINE_BYTES - 1);
        let common = format!("{prefix}🍎{}", "b".repeat(1200));
        let disk = format!("{common}x\n");
        let draft = format!("{common}y\n");
        let c = changes(&disk, &draft, CONTEXT).unwrap();
        assert_eq!((c.added, c.removed), (1, 1));
        let display = format!("{prefix}… (+1205 bytes)");
        assert!(matches!(&c.rows[1], Row::Removed(s) if s == &format!("-    1       {display}")));
        assert!(matches!(&c.rows[2], Row::Added(s) if s == &format!("+         1  {display}")));
    }

    #[test]
    fn distant_edits_produce_two_exact_hunks() {
        let middle = "unchanged\n".repeat(1487);
        let tail = "tail\n".repeat(20);
        let disk = format!("first\nold title\n{middle}old footer\n{tail}");
        let draft = format!("first\nnew title\n{middle}new footer\n{tail}");
        let c = changes(&disk, &draft, CONTEXT).unwrap();
        assert_eq!((c.added, c.removed), (2, 2));
        assert_eq!(c.starts, [0, 6]);
        assert!(matches!(&c.rows[2], Row::Removed(s) if s == "-    2       old title"));
        assert!(matches!(&c.rows[3], Row::Added(s) if s == "+         2  new title"));
        assert!(matches!(&c.rows[9], Row::Removed(s) if s == "- 1490       old footer"));
        assert!(matches!(&c.rows[10], Row::Added(s) if s == "+      1490  new footer"));
    }

    #[test]
    fn distant_insertions_and_deletions_keep_independent_line_numbers() {
        let middle = "body\n".repeat(1500);
        let disk = format!("{middle}end\n");
        let draft = format!("one\ntwo\n{middle}");
        let c = changes(&disk, &draft, 1).unwrap();
        assert_eq!((c.added, c.removed), (2, 1));
        assert_eq!(c.starts, [0, 4]);
        assert!(matches!(&c.rows[3], Row::Context(s) if s == "     1    3  body"));
        assert!(matches!(&c.rows[5], Row::Context(s) if s == "  1500 1502  body"));
        assert!(matches!(&c.rows[6], Row::Removed(s) if s == "- 1501       end"));
    }

    #[test]
    fn cursor_stops_at_first_and_last_hunk() {
        let mut c = changes("a\nkeep\nb\n", "A\nkeep\nB\n", 0).unwrap();
        assert!(!c.step(-1));
        assert!(c.step(1));
        assert_eq!(c.active, 1);
        assert!(!c.step(1));
        assert!(c.step(-1));
        assert_eq!(c.active, 0);
        assert!(!changes("", "", 0).unwrap().step(1));
    }

    #[test]
    fn cache_updates_do_not_confirm_a_new_draft_or_survive_refresh() {
        let (fixture, store) = store();
        let path = "review.md";
        let mut doc = Copy::new(store.create(path, "disk").unwrap());
        doc.begin_review(&store, path);
        let update = |doc: &mut Copy| {
            let review = doc.review.as_mut().unwrap();
            review.comparison.update(
                review.snapshot.as_ref().unwrap(),
                &doc.base,
                &doc.text,
                doc.revision,
            )
        };
        assert!(update(&mut doc));
        assert!(!update(&mut doc));
        doc.text = "edited".into();
        doc.changed();
        assert!(update(&mut doc));
        assert!(matches!(
            doc.review.as_ref().unwrap().comparison.cached,
            Some((1, Comparison::Changes(_)))
        ));
        assert_eq!(
            doc.discard_reviewed(&store, path).unwrap(),
            DiscardOutcome::ReviewAgain
        );
        assert_eq!(doc.text, "edited");
        assert!(update(&mut doc));
        std::fs::write(fixture.0.join("space").join(path), "edited").unwrap();
        doc.begin_review(&store, path);
        assert!(update(&mut doc));
        assert!(matches!(
            doc.review.as_ref().unwrap().comparison.cached,
            Some((1, Comparison::Matches))
        ));
    }

    #[test]
    fn rendered_navigation_reveals_offscreen_changes_and_switches_to_disk() {
        let (_fixture, store) = store();
        let old = format!("{}{}last\n", "old\n".repeat(20), "same\n".repeat(10));
        let draft = format!("{}{}end\n", "new\n".repeat(20), "same\n".repeat(10));
        let disk = store.create("nav.md", &old).unwrap();
        let ctx = Context::default();
        theme::install(&ctx);
        let mut view = View::default();
        let mut frame = |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850., 480.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| view.show(ui, &disk, &disk, &draft, 1));
                },
            )
        };
        let find = |out: &FullOutput, label: &str| {
            out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label && s.clip_rect.contains(t.pos) => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let click = |pos| {
            let tap = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            vec![Event::PointerMoved(pos), tap(true), tap(false)]
        };
        let first = frame(vec![]);
        let target = "  Disk Draft   Difference 2";
        assert!(find(&first, target).is_none());
        frame(click(find(&first, "Next difference").unwrap()));
        for _ in 0..40 {
            frame(vec![]);
        }
        let second = frame(vec![]);
        assert!(find(&second, target).is_some());
        assert_eq!(
            second.viewport_output[&ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
        let full = frame(click(find(&second, "Full disk text").unwrap()));
        assert!(find(&full, &old).is_some());
    }
}
