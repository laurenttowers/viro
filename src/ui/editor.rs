//! A source editor owns interaction state only. The caller owns the committed LF buffer.
mod format;
mod links;
mod smart;
#[cfg(test)]
mod tests;
use super::theme::tokens;
use crate::graph::Graph;
use eframe::egui::{
    text::{CCursor, CCursorRange as Selection},
    *,
};
pub(super) use format::owns_shortcut;
use format::Action;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use unicode_segmentation::UnicodeSegmentation;

fn range(a: usize, b: usize) -> Selection {
    Selection::two(CCursor::new(a), CCursor::new(b))
}
fn byte(s: &str, index: usize) -> usize {
    s.char_indices().nth(index).map_or(s.len(), |pair| pair.0)
}

#[derive(Default)]
pub(super) struct EditResult {
    pub changed: bool,
    pub create: Option<String>,
}

type Snapshot = (String, Selection);
#[derive(Default)]
struct History {
    past: VecDeque<Snapshot>,
    future: Vec<Snapshot>,
    typing: Option<(f64, Selection, bool)>,
}

impl History {
    fn record(&mut self, before: Snapshot, after: Selection, typing: Option<(f64, bool)>) {
        let join =
            typing
                .zip(self.typing)
                .is_some_and(|((now, deleting), (last, sel, was_delete))| {
                    now - last < 0.8 && before.1 == sel && deleting == was_delete && sel.is_empty()
                });
        self.future.clear();
        if !join {
            self.past.push_back(before);
            let mut bytes: usize = self.past.iter().map(|s| s.0.len()).sum();
            while self.past.len() > 128 || (bytes > 16 * 1024 * 1024 && self.past.len() > 1) {
                if let Some(old) = self.past.pop_front() {
                    bytes -= old.0.len();
                }
            }
        }
        self.typing = typing.map(|(time, del)| (time, after, del));
    }

    fn restore(&mut self, text: &mut String, sel: &mut Selection, redo: bool) -> bool {
        self.typing = None;
        let Some((value, cursor)) = (if redo {
            self.future.pop()
        } else {
            self.past.pop_back()
        }) else {
            return false;
        };
        let old = (
            std::mem::replace(text, value),
            std::mem::replace(sel, cursor),
        );
        if redo {
            self.past.push_back(old)
        } else {
            self.future.push(old)
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Editor {
    id: Option<Id>,
    sel: Selection,
    history: History,
    links: links::Links,
    // TextEdit writes Preedit into its working string. Keep it off disk and out of undo.
    composition: Option<String>,
    deferred: Vec<Event>,
    reveal: bool,
    restore_focus: bool,
}

fn is_input_event(event: &Event) -> bool {
    matches!(
        event,
        Event::Key { .. }
            | Event::Text(_)
            | Event::Paste(_)
            | Event::Cut
            | Event::Copy
            | Event::Ime(_)
    )
}

impl Editor {
    pub(super) fn caret_index(&self) -> usize {
        self.sel.primary.index
    }

    /// Byte offset in the committed LF buffer, excluding any IME preedit.
    pub(super) fn caret_byte(&self, text: &str) -> usize {
        byte(text, self.caret_index())
    }

    pub(super) fn select_match(&mut self, text: &str, found: std::ops::Range<usize>) -> bool {
        if found.start > found.end
            || found.end > text.len()
            || !text.is_char_boundary(found.start)
            || !text.is_char_boundary(found.end)
        {
            return false;
        }
        let start = text[..found.start].chars().count();
        self.sel = range(start, start + text[found].chars().count());
        self.reveal = true;
        true
    }
    pub(super) fn focused(&self, ctx: &Context) -> bool {
        self.id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    }
    pub(super) fn completing(&self) -> bool {
        self.links.open()
    }
    pub(super) fn composing(&self) -> bool {
        self.composition.is_some()
    }

    pub(super) fn toggle_task(&mut self, text: &mut String, offset: usize) -> bool {
        if self.composition.is_some() {
            return false;
        }
        let mark = match text.get(offset..).and_then(|s| s.get(..3)) {
            Some("[ ]") => "x",
            Some("[x]" | "[X]") => " ",
            _ => return false,
        };
        self.history
            .record((text.clone(), self.sel), self.sel, None);
        text.replace_range(offset + 1..offset + 2, mark);
        true
    }

    /// Replaces the whole buffer as one undo step, e.g. for a property edit
    /// made outside the source pane. Refuses while an IME composition is open.
    pub(super) fn replace_text(&mut self, text: &mut String, next: String) -> bool {
        if self.composition.is_some() || *text == next {
            return false;
        }
        let len = next.chars().count();
        let after = range(
            self.sel.secondary.index.min(len),
            self.sel.primary.index.min(len),
        );
        self.history
            .record((std::mem::replace(text, next), self.sel), after, None);
        self.sel = after;
        true
    }

    #[cfg(test)]
    pub(super) fn undo(&mut self, text: &mut String) -> bool {
        self.apply(text, Action::Undo)
    }

    fn apply(&mut self, text: &mut String, action: Action) -> bool {
        self.reveal = true;
        if matches!(action, Action::Undo | Action::Redo) {
            return self
                .history
                .restore(text, &mut self.sel, action == Action::Redo);
        }
        let before = (text.clone(), self.sel);
        self.sel = format::apply(action, text, self.sel);
        if before.0 == *text {
            return false;
        }
        self.history.record(before, self.sel, None);
        true
    }

    fn accept(&mut self, text: &mut String, out: &mut EditResult) {
        let before = (text.clone(), self.sel);
        if let Some((sel, create)) = self.links.accept(text) {
            self.sel = sel;
            self.reveal = true;
            out.create = create;
            if before.0 != *text {
                self.history.record(before, self.sel, None);
                out.changed = true;
            }
        }
    }

    fn keys(&mut self, ui: &Ui, text: &mut String, out: &mut EditResult) -> bool {
        let events = ui.input_mut(|i| std::mem::take(&mut i.events));
        let mut keep = Vec::with_capacity(events.len());
        let mut pending = false;
        let mut finish_enter = false;
        let mut iter = events.into_iter();
        while let Some(mut event) = iter.next() {
            if let Event::Paste(value) = &mut event {
                if value.contains('\r') {
                    *value = value.replace("\r\n", "\n").replace('\r', "\n");
                }
            }
            let Event::Key {
                pressed: true,
                key,
                modifiers: m,
                ..
            } = event
            else {
                if matches!(event, Event::Paste(_) | Event::Cut | Event::Text(_)) {
                    pending = true;
                }
                keep.push(event);
                continue;
            };
            let is_select_all = key == Key::A && (m.command || m.ctrl) && !m.alt && !m.shift;
            let is_link_nav = self.links.open()
                && m.is_none()
                && matches!(
                    key,
                    Key::ArrowDown | Key::ArrowUp | Key::Enter | Key::Tab | Key::Escape
                );
            let format_action = format::shortcut(key, m);
            let plain_enter = key == Key::Enter && m.is_none();
            if pending && (is_select_all || is_link_nav || format_action.is_some() || plain_enter) {
                // Commit queued native input before interpreting the Enter.
                if plain_enter {
                    finish_enter = true;
                } else {
                    self.deferred.push(event);
                }
                for rest in iter {
                    if is_input_event(&rest) {
                        self.deferred.push(rest);
                    } else {
                        keep.push(rest);
                    }
                }
                ui.ctx().request_repaint();
                break;
            }
            if is_select_all {
                self.sel = range(0, text.chars().count());
                self.reveal = true;
                continue;
            }
            if is_link_nav {
                match key {
                    Key::ArrowDown => self.links.step(1),
                    Key::ArrowUp => self.links.step(-1),
                    Key::Enter | Key::Tab => self.accept(text, out),
                    Key::Escape => self.links.dismiss(),
                    _ => unreachable!(),
                }
                continue;
            }
            if plain_enter && self.enter(text, false) {
                out.changed = true;
                continue;
            }
            if (m.ctrl || m.command)
                && !m.alt
                && !m.shift
                && matches!(key, Key::K | Key::W | Key::Tab)
            {
                // Silence egui's paragraph/word deletion when a global command is unavailable.
                continue;
            }
            if let Some(action) = format_action {
                out.changed |= self.apply(text, action);
                continue;
            }
            if !pending
                && !m.command
                && !m.ctrl
                && !m.alt
                && matches!(
                    key,
                    Key::ArrowLeft | Key::ArrowRight | Key::Backspace | Key::Delete
                )
                && (self.sel.is_empty()
                    || (m.shift && matches!(key, Key::ArrowLeft | Key::ArrowRight)))
            {
                let at = self.sel.primary.index;
                let end = adjacent(text, at, matches!(key, Key::ArrowRight | Key::Delete));
                if at.abs_diff(end) > 1 {
                    if matches!(key, Key::Backspace | Key::Delete) {
                        self.sel = range(at, end);
                        pending = true;
                        keep.push(event);
                        continue;
                    }
                    self.sel = range(
                        if m.shift {
                            self.sel.secondary.index
                        } else {
                            end
                        },
                        end,
                    );
                    self.reveal = true;
                    continue;
                }
            }
            pending = true;
            keep.push(event);
        }
        ui.input_mut(|i| i.events = keep);
        finish_enter
    }

    fn defer_post_ime(&mut self, ui: &Ui) {
        let events = ui.input_mut(|i| std::mem::take(&mut i.events));
        let last_commit = events
            .iter()
            .rposition(|e| matches!(e, Event::Ime(ImeEvent::Commit(_))));
        let Some(commit_idx) = last_commit else {
            ui.input_mut(|i| i.events = events);
            return;
        };
        let split_at = events
            .iter()
            .enumerate()
            .skip(commit_idx + 1)
            .find_map(|(idx, event)| match *event {
                Event::Key {
                    pressed: true,
                    key,
                    modifiers: m,
                    ..
                } if (key == Key::A && (m.command || m.ctrl) && !m.alt && !m.shift)
                    || format::shortcut(key, m).is_some() =>
                {
                    Some(idx)
                }
                _ => None,
            });
        let Some(split) = split_at else {
            ui.input_mut(|i| i.events = events);
            return;
        };
        let mut keep = Vec::with_capacity(events.len());
        for (idx, event) in events.into_iter().enumerate() {
            if idx >= split && is_input_event(&event) {
                self.deferred.push(event);
            } else {
                keep.push(event);
            }
        }
        ui.ctx().request_repaint();
        ui.input_mut(|i| i.events = keep);
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        text: &mut String,
        graph: &Arc<Graph>,
        path: &str,
        focus: bool,
    ) -> EditResult {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = *self
            .id
            .get_or_insert_with(|| Id::new(("source", NEXT.fetch_add(1, Ordering::Relaxed))));
        let mut out = EditResult::default();
        let toolbar = format::toolbar(ui, self.composition.is_none());
        // A modal or a pointer release can still own focus on the frame
        // when a new editor is mounted. Reassert it once after that frame.
        let restore = std::mem::replace(&mut self.restore_focus, focus);
        if restore || focus || toolbar.is_some() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = self.focused(ui.ctx());
        if focused && !self.deferred.is_empty() {
            let mut deferred = std::mem::take(&mut self.deferred);
            ui.input_mut(|i| {
                deferred.append(&mut i.events);
                i.events = deferred;
            });
        }
        let mut commit = false;
        let mut cancel = false;
        let mut ime = false;
        let mut preedit_after_commit = false;
        if focused {
            ui.input(|i| {
                for event in &i.events {
                    if let Event::Ime(e) = event {
                        ime = true;
                        match e {
                            ImeEvent::Preedit(_) => {
                                self.composition.get_or_insert_with(|| text.clone());
                                if commit {
                                    preedit_after_commit = true;
                                }
                            }
                            ImeEvent::Commit(s) => {
                                commit = !s.is_empty();
                                preedit_after_commit = false;
                            }
                            ImeEvent::Disabled => cancel = true,
                            ImeEvent::Enabled => {}
                        }
                    }
                }
            });
            if commit && !preedit_after_commit {
                self.defer_post_ime(ui);
            }
        } else {
            self.composition = None;
            self.deferred.clear();
        }
        if let Some(action) = toolbar {
            out.changed |= self.apply(text, action);
        }
        let finish_enter =
            focused && self.composition.is_none() && !ime && self.keys(ui, text, &mut out);
        let composing = self.composition.is_some();
        let editing = ui.input(|i| {
            i.events.iter().any(|event| {
                matches!(
                    event,
                    Event::Text(_)
                        | Event::Cut
                        | Event::Paste(_)
                        | Event::Ime(ImeEvent::Commit(_))
                        | Event::Key {
                            pressed: true,
                            key: Key::Enter
                                | Key::Delete
                                | Key::Backspace
                                | Key::Tab
                                | Key::K
                                | Key::U
                                | Key::W
                                | Key::H,
                            ..
                        }
                )
            })
        });
        let before = editing.then(|| (text.clone(), self.sel));
        let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        if !composing || state.cursor.is_empty() {
            state.cursor.set_char_range(Some(self.sel));
        }
        state.store(ui.ctx(), id);
        let buffer = self.composition.as_mut().unwrap_or(text);
        let height = ui.available_height();
        let (response, cursor, caret, visible) = ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.visuals_mut().selection.bg_fill = tokens().accent.gamma_multiply(0.32);
                ui.visuals_mut().text_cursor.stroke = Stroke::new(1.6_f32, tokens().lavender);
                let width = ui.available_width();
                let mut result = TextEdit::multiline(buffer)
                    .id(id)
                    .font(TextStyle::Monospace)
                    .frame(false)
                    .margin(Margin::symmetric(12, 8))
                    .lock_focus(true)
                    .cursor_at_end(false)
                    .desired_rows(1)
                    .desired_width(width - 24.)
                    .min_size(vec2(0., (height - 20.).max(0.)))
                    .layouter(&mut format::layout)
                    .show(ui);
                result.state.clear_undoer();
                let cursor = result.state.cursor.char_range().unwrap_or(self.sel);
                result.state.store(ui.ctx(), id);
                let caret = result
                    .galley
                    .pos_from_cursor(cursor.primary)
                    .translate(result.galley_pos.to_vec2());
                if self.reveal {
                    // A new query can land hundreds of sections away while a
                    // previous scroll is in flight. Resolve the last hit now.
                    ui.scroll_to_rect_animation(
                        caret.expand(5.),
                        (!focused).then_some(Align::Center),
                        style::ScrollAnimation::none(),
                    );
                }
                if !focused && !cursor.is_empty() {
                    let anchor = result
                        .galley
                        .pos_from_cursor(cursor.secondary)
                        .translate(result.galley_pos.to_vec2());
                    if (anchor.center().y - caret.center().y).abs() < 1. {
                        ui.painter().rect_filled(
                            anchor.union(caret),
                            2.,
                            tokens().accent.gamma_multiply(0.27),
                        );
                    }
                }
                if result.response.has_focus() {
                    ui.painter().vline(
                        result.galley_pos.x - 9.,
                        caret.y_range(),
                        Stroke::new(1_f32, tokens().lavender.gamma_multiply(0.65)),
                    );
                }
                (
                    result.response,
                    cursor,
                    caret,
                    ui.clip_rect().intersects(caret),
                )
            })
            .inner;
        self.reveal = false;
        if composing && (cancel || !response.has_focus()) && !commit {
            self.composition = None;
            ui.ctx().request_repaint();
        } else if !composing || commit {
            if let Some(draft) = self.composition.take() {
                *text = draft;
            }
            self.sel = cursor;
            if let Some(before) = before.filter(|s| s.0 != *text) {
                let typing = ui.input(|i| {
                    if ime
                        || i.events.iter().any(|e| {
                            matches!(
                                e,
                                Event::Cut
                                    | Event::Paste(_)
                                    | Event::Key {
                                        key: Key::Enter,
                                        pressed: true,
                                        ..
                                    }
                            )
                        })
                    {
                        None
                    } else {
                        Some((i.time, text.len() < before.0.len()))
                    }
                });
                self.history.record(before, self.sel, typing);
                out.changed = true;
            }
            if finish_enter && response.has_focus() {
                self.links.update(text, self.sel, graph, path);
                if self.links.open() {
                    self.accept(text, &mut out);
                } else {
                    out.changed |= self.enter(text, true);
                }
                ui.ctx().request_repaint();
            }
        }
        if response.has_focus() && self.composition.is_none() {
            self.links.update(text, self.sel, graph, path);
        }
        if response.has_focus() && (self.links.open() || self.composition.is_some()) {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        tab: true,
                        vertical_arrows: true,
                        horizontal_arrows: true,
                        escape: true,
                    },
                )
            });
        }
        if self.links.open() && visible && self.links.draw(ui.ctx(), id, caret) {
            self.accept(text, &mut out);
            response.request_focus();
            ui.ctx().request_repaint();
        } else if !response.has_focus() || composing {
            self.links = Default::default();
        }
        out
    }
}

fn adjacent(s: &str, index: usize, right: bool) -> usize {
    let at = byte(s, index);
    if right {
        index
            + s[at..]
                .graphemes(true)
                .next()
                .map_or(0, |g| g.chars().count())
    } else {
        index.saturating_sub(
            s[..at]
                .graphemes(true)
                .next_back()
                .map_or(0, |g| g.chars().count()),
        )
    }
}
