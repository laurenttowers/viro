use super::*;
use crate::parse::{File, Info};

fn graph() -> Arc<Graph> {
    let files = [
        "Drafts/Signal.md",
        "Drafts/Light Transport.md",
        "History/Light Transport.md",
        "月.md",
    ]
    .into_iter()
    .map(|path| {
        (
            path.into(),
            File {
                stamp: (std::time::UNIX_EPOCH, 0),
                data: Some((Info::default(), vec![])),
            },
        )
    })
    .collect();
    Arc::new(Graph::build(&files))
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

struct Desk {
    ctx: Context,
    editor: Editor,
    graph: Arc<Graph>,
    text: String,
}

impl Desk {
    fn new() -> Self {
        let mut desk = Self {
            ctx: Context::default(),
            editor: Editor::default(),
            graph: graph(),
            text: String::new(),
        };
        desk.step(vec![]);
        desk
    }

    fn step(&mut self, events: Vec<Event>) -> EditResult {
        let input = RawInput {
            events,
            ..Default::default()
        };
        let focus = self.editor.id.is_none();
        let mut out = EditResult::default();
        let _ = self.ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let res =
                    self.editor
                        .show(ui, &mut self.text, &self.graph, "Drafts/Signal.md", focus);
                out.changed |= res.changed;
                if res.create.is_some() {
                    out.create = res.create
                }
            });
        });
        out
    }
}

#[test]
fn fast_confirmation_and_formatting_keep_event_order() {
    let mut desk = Desk::new();
    desk.step(vec![
        Event::Text("[[Light".into()),
        key(Key::Enter, Modifiers::NONE),
    ]);
    assert_eq!(desk.text, "[[Light Transport]]");
    desk.step(vec![
        key(Key::A, Modifiers::COMMAND),
        key(Key::B, Modifiers::COMMAND),
    ]);
    assert_eq!(desk.text, "**[[Light Transport]]**");
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "[[Light Transport]]");
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "[[Light");
}

#[test]
fn completion_chooses_duplicate_and_groups_undo() {
    let mut desk = Desk::new();
    desk.step(vec![Event::Text("See [[Light".into())]);
    assert!(desk.editor.completing());
    desk.step(vec![
        key(Key::ArrowDown, Modifiers::NONE),
        key(Key::Enter, Modifiers::NONE),
    ]);
    assert_eq!(desk.text, "See [[History/Light Transport]]");
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "See [[Light");
    desk.step(vec![key(Key::Y, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "See [[History/Light Transport]]");
}

#[test]
fn completion_cancellation_and_create_are_explicit() {
    let mut desk = Desk::new();
    desk.step(vec![Event::Text("[[Unknown".into())]);
    desk.step(vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(!desk.editor.completing());
    assert_eq!(desk.text, "[[Unknown");
    desk.step(vec![Event::Text("]] [[Elsewhere".into())]);
    assert!(desk.editor.completing());
    let out = desk.step(vec![
        key(Key::ArrowDown, Modifiers::NONE),
        key(Key::Enter, Modifiers::NONE),
    ]);
    assert_eq!(out.create.as_deref(), Some("Elsewhere"));
    assert_eq!(desk.text, "[[Unknown]] [[Elsewhere]]");
}

#[test]
fn typing_clipboard_and_grapheme_deletion() {
    let mut desk = Desk::new();
    desk.step(vec![Event::Text("a".into())]);
    desk.step(vec![Event::Text("b".into())]);
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "");
    desk.step(vec![Event::Paste("月\r\ne\u{301}👩‍🚀".into())]);
    assert_eq!(desk.text, "月\ne\u{301}👩‍🚀");
    desk.step(vec![key(Key::Backspace, Modifiers::NONE)]);
    assert_eq!(desk.text, "月\ne\u{301}");
    desk.step(vec![key(Key::Backspace, Modifiers::NONE)]);
    assert_eq!(desk.text, "月\n");
    desk.step(vec![key(Key::A, Modifiers::COMMAND), Event::Cut]);
    assert_eq!(desk.text, "");
}

#[test]
fn preedit_never_reaches_document() {
    let mut desk = Desk::new();
    let preview = desk.step(vec![
        Event::Ime(ImeEvent::Enabled),
        Event::Ime(ImeEvent::Preedit("に".into())),
    ]);
    assert!(!preview.changed);
    assert_eq!(desk.text, "");
    let commit = desk.step(vec![
        Event::Ime(ImeEvent::Commit("日".into())),
        Event::Ime(ImeEvent::Disabled),
    ]);
    assert!(commit.changed);
    assert_eq!(desk.text, "日");
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "");
}

#[test]
fn indent_format_task_and_history_preserve_unicode() {
    let mut editor = Editor {
        sel: range(0, 4),
        ..Default::default()
    };
    let mut text = "月\n🌊\nend".to_owned();
    editor.apply(&mut text, Action::Indent);
    assert_eq!(text, "    月\n    🌊\nend");
    editor.apply(&mut text, Action::Outdent);
    assert_eq!(text, "月\n🌊\nend");
    editor.sel = range(2, 3);
    editor.apply(&mut text, Action::Wrap("**", "**"));
    assert_eq!(text, "月\n**🌊**\nend");
    editor.apply(&mut text, Action::Prefix("- [ ] "));
    assert!(editor.toggle_task(&mut text, "月\n- ".len()));
    assert_eq!(text, "月\n- [x] **🌊**\nend");
    editor.apply(&mut text, Action::Undo);
    assert_eq!(text, "月\n- [ ] **🌊**\nend");
    assert!(!editor.toggle_task(&mut text, 1));
    assert!(!editor.toggle_task(&mut text, usize::MAX));
    editor.apply(&mut text, Action::Undo);
    assert_eq!(text, "月\n**🌊**\nend");
}
