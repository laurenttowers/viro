use super::*;
use eframe::egui::text::LayoutJob;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Wrap(&'static str, &'static str),
    Prefix(&'static str),
    Table,
    Indent,
    Outdent,
    Undo,
    Redo,
}
use Action::*;
const ACTIONS: &[(&str, &str, Action, Option<Key>)] = &[
    ("H", "Heading · Ctrl+1", Prefix("# "), Some(Key::Num1)),
    ("B", "Bold · Ctrl+B", Wrap("**", "**"), Some(Key::B)),
    ("I", "Italic · Ctrl+I", Wrap("*", "*"), Some(Key::I)),
    (
        "<>",
        "Inline code · Ctrl+`",
        Wrap("`", "`"),
        Some(Key::Backtick),
    ),
    (
        "[[ ]]",
        "Internal link · Ctrl+L",
        Wrap("[[", "]]"),
        Some(Key::L),
    ),
    (
        "↗",
        "Markdown link · Ctrl+Shift+K",
        Wrap("[", "](url)"),
        None,
    ),
    ("☐", "Task list · Ctrl+Shift+7", Prefix("- [ ] "), None),
    (
        "•",
        "Bulleted list · Tab to indent, Shift+Tab to outdent",
        Prefix("- "),
        None,
    ),
    ("1.", "Numbered list", Prefix("1. "), None),
    ("❯", "Blockquote", Prefix("> "), None),
    ("```", "Code block", Wrap("```\n", "\n```"), None),
    ("▦", "Insert table", Table, None),
    ("!", "Embed local file", Wrap("![[", "]]"), None),
    ("↶", "Undo · Ctrl+Z", Undo, Some(Key::Z)),
    ("↷", "Redo · Ctrl+Y", Redo, Some(Key::Y)),
];

pub(super) fn toolbar(ui: &mut Ui, enabled: bool) -> Option<Action> {
    let mut action = None;
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(2., 2.);
            ui.spacing_mut().button_padding = vec2(5., 2.);
            for &(label, tip, op, _) in ACTIONS {
                let mut title = RichText::new(label).size(13.).color(tokens().secondary);
                if label == "I" {
                    title = title.italics();
                }
                if label == "B" {
                    title = title.strong();
                }
                if ui
                    .add(
                        Button::new(title)
                            .min_size(vec2(23., 23.))
                            .frame_when_inactive(false),
                    )
                    .on_hover_text(tip)
                    .clicked()
                {
                    action = Some(op);
                }
            }
        });
    });
    action
}

pub(super) fn shortcut(key: Key, m: Modifiers) -> Option<Action> {
    if m.alt {
        return None;
    }
    if !m.command && !m.ctrl {
        return (key == Key::Tab).then_some(if m.shift { Outdent } else { Indent });
    }
    if m.shift {
        return match key {
            Key::Z => Some(Redo),
            Key::K => Some(Wrap("[", "](url)")),
            Key::Num7 => Some(Prefix("- [ ] ")),
            _ => None,
        };
    }
    ACTIONS
        .iter()
        .find(|item| item.3 == Some(key))
        .map(|item| item.2)
}

/// Chords owned by the focused Markdown editor when IME composition is not active.
pub(in crate::ui) fn owns_shortcut(key: Key, m: Modifiers) -> bool {
    let normalized = Modifiers {
        command: m.command || m.ctrl,
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        mac_cmd: m.mac_cmd,
    };
    if shortcut(key, normalized).is_some() {
        return true;
    }
    (normalized.command || normalized.ctrl)
        && !normalized.alt
        && !normalized.shift
        && matches!(key, Key::A | Key::C | Key::X | Key::V)
}

pub(super) fn apply(action: Action, text: &mut String, sel: Selection) -> Selection {
    let chars = sel.as_sorted_char_range();
    let start = byte(text, chars.start);
    let end = byte(text, chars.end);
    let selected = &text[start..end];
    match action {
        Wrap(left, right) => {
            let mut left = left.to_owned();
            let mut right = right.to_owned();
            if left == "```\n" {
                if start > 0 && !text[..start].ends_with('\n') {
                    left.insert(0, '\n');
                }
                if end < text.len() && !text[end..].starts_with('\n') {
                    right.push('\n');
                }
            }
            let n = left.chars().count();
            if matches!(left.as_str(), "*" | "**" | "`")
                && text[..start].ends_with(&left)
                && text[end..].starts_with(&right)
            {
                text.replace_range(end..end + right.len(), "");
                text.replace_range(start - left.len()..start, "");
                return range(chars.start - n, chars.end - n);
            }
            text.insert_str(end, &right);
            text.insert_str(start, &left);
            if right == "](url)" && start != end {
                return range(chars.end + n + 2, chars.end + n + 5);
            }
            range(chars.start + n, chars.end + n)
        }
        Table => {
            let lead = if start == 0 || text[..start].ends_with('\n') {
                ""
            } else {
                "\n"
            };
            let table = format!("{lead}| Column | Value |\n| --- | --- |\n|   |   |\n");
            text.replace_range(start..end, &table);
            let i = chars.start + lead.len() + 2;
            range(i, i + 6)
        }
        Indent if start == end => {
            text.insert_str(start, "    ");
            range(chars.start + 4, chars.start + 4)
        }
        Indent | Outdent | Prefix(_) => {
            let from = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let to = if selected.ends_with('\n') {
                end - 1
            } else {
                end
            };
            let line_end = text[to..].find('\n').map_or(text.len(), |i| to + i);
            let lines = &text[from..line_end];
            let prefix = match action {
                Prefix(s) => s,
                _ => "    ",
            };
            let remove = action == Outdent
                || (action != Indent
                    && lines
                        .split('\n')
                        .all(|s| s.trim_start().starts_with(prefix)));
            let mut out = String::new();
            let mut first_delta = 0;
            let mut total = 0;
            for (i, line) in lines.split('\n').enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                let indent = if matches!(action, Prefix(_)) {
                    line.len() - line.trim_start().len()
                } else {
                    0
                };
                out.push_str(&line[..indent]);
                let rest = &line[indent..];
                let delta = if remove {
                    let reduced = if action == Outdent {
                        rest.strip_prefix('\t').unwrap_or_else(|| {
                            &rest[rest.bytes().take(4).take_while(|b| *b == b' ').count()..]
                        })
                    } else {
                        rest.strip_prefix(prefix).unwrap_or(rest)
                    };
                    out.push_str(reduced);
                    reduced.len() as isize - rest.len() as isize
                } else {
                    out.push_str(prefix);
                    out.push_str(rest);
                    prefix.len() as isize
                };
                if i == 0 {
                    first_delta = delta
                }
                total += delta;
            }
            let begin = text[..from].chars().count();
            text.replace_range(from..line_end, &out);
            let a = chars.start.saturating_add_signed(first_delta).max(begin);
            let b = chars.end.saturating_add_signed(total).max(a);
            if sel.primary.index < sel.secondary.index {
                range(b, a)
            } else {
                range(a, b)
            }
        }
        Undo | Redo => sel,
    }
}

// Color only. The galley must contain every original character in source order.
pub(super) fn layout(ui: &Ui, buf: &dyn TextBuffer, width: f32) -> Arc<Galley> {
    let s = buf.as_str();
    let t = tokens();
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let font = TextStyle::Monospace.resolve(ui.style());
    let mut emit = |text: &str, color, underline| {
        job.append(
            text,
            0.,
            TextFormat {
                font_id: font.clone(),
                color,
                line_height: Some(font.size * 1.62),
                underline,
                ..Default::default()
            },
        );
    };
    if s.len() > 128 * 1024 || s.is_empty() {
        emit(s, t.text, Stroke::NONE);
    } else {
        let mut fence = None;
        for line in s.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if let Some(marker) = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m)) {
                if fence == Some(marker) {
                    fence = None;
                } else if fence.is_none() {
                    fence = Some(marker);
                }
                emit(line, t.accent, Stroke::NONE);
            } else if fence.is_some() {
                emit(line, t.secondary, Stroke::NONE);
            } else if trimmed.starts_with('#') && trimmed.trim_start_matches('#').starts_with(' ') {
                emit(line, t.lavender, Stroke::NONE);
            } else {
                let mut tail = line;
                let mut possible_link = true;
                while let Some(at) = tail.find(['[', '`', '*', '>']) {
                    if at > 0 {
                        emit(&tail[..at], t.text, Stroke::NONE);
                    }
                    tail = &tail[at..];
                    let close = if possible_link && tail.starts_with("[[") {
                        "]]"
                    } else {
                        &tail[..1]
                    };
                    let n = if matches!(close, "]]" | "`") {
                        match tail[close.len()..].find(close) {
                            Some(i) => i + 2 * close.len(),
                            None => {
                                if close == "]]" {
                                    possible_link = false;
                                }
                                close.len()
                            }
                        }
                    } else if tail.starts_with("[ ]")
                        || tail.starts_with("[x]")
                        || tail.starts_with("[X]")
                    {
                        3
                    } else {
                        1
                    };
                    let stroke = if close == "]]" && n > 2 {
                        Stroke::new(1_f32, t.accent.gamma_multiply(0.55))
                    } else {
                        Stroke::NONE
                    };
                    emit(&tail[..n], t.lavender, stroke);
                    tail = &tail[n..];
                }
                if !tail.is_empty() {
                    emit(tail, t.text, Stroke::NONE);
                }
            }
        }
    }
    ui.painter().layout_job(job)
}
