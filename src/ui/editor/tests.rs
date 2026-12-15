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
        self.frame(RawInput {
            events,
            ..Default::default()
        })
    }

    fn frame(&mut self, input: RawInput) -> EditResult {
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

#[test]
fn completion_validates_against_all_file_resolver_including_unlinked_attachments() {
    let mut files: crate::parse::Files = [
        ("Drafts/Signal.md", Some((Info::default(), vec![]))),
        ("History/Diagram.md", Some((Info::default(), vec![]))),
        // Unlinked sibling attachment: present in Graph::files, absent from Graph::nodes.
        ("Drafts/Diagram", None),
    ]
    .into_iter()
    .map(|(path, data)| {
        (
            path.into(),
            File {
                stamp: (std::time::SystemTime::UNIX_EPOCH, 0),
                data,
            },
        )
    })
    .collect();
    let graph = Arc::new(Graph::build(&files));
    assert!(graph.path_id("Drafts/Diagram").is_none());
    assert!(graph.files.iter().any(|p| p == "Drafts/Diagram"));

    let mut desk = Desk {
        ctx: Context::default(),
        editor: Editor::default(),
        graph: graph.clone(),
        text: String::new(),
    };
    desk.step(vec![]);
    desk.step(vec![Event::Text("See [[Diagram".into())]);
    assert!(desk.editor.completing());
    desk.step(vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(desk.text, "See [[History/Diagram]]");

    // Re-indexing after saving resolves the emitted link to History/Diagram.md, not the attachment.
    let saved = crate::parse::scan(&desk.text);
    files.get_mut("Drafts/Signal.md").unwrap().data = Some(saved);
    let rebuilt = Graph::build(&files);
    let signal = rebuilt.path_id("Drafts/Signal.md").unwrap();
    let diagram = rebuilt.path_id("History/Diagram.md").unwrap();
    assert_eq!(rebuilt.nodes[signal].outgoing, vec![diagram]);
}

#[test]
fn same_frame_paste_and_undo_or_format_preserve_user_order() {
    // Paste + Undo in the same frame commits the paste first, then undoes it on the next frame.
    let mut desk = Desk::new();
    desk.step(vec![Event::Text("base ".into())]);
    assert_eq!(desk.text, "base ");
    desk.step(vec![
        Event::Paste("pasted".into()),
        key(Key::Z, Modifiers::COMMAND),
    ]);
    assert_eq!(desk.text, "base pasted");
    desk.step(vec![]);
    assert_eq!(desk.text, "base ");
    desk.step(vec![key(Key::Y, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "base pasted");

    // Paste + Select All + Bold in the same frame formats the pasted text too.
    let mut desk = Desk::new();
    desk.step(vec![
        Event::Paste("hello".into()),
        key(Key::A, Modifiers::COMMAND),
        key(Key::B, Modifiers::COMMAND),
    ]);
    assert_eq!(desk.text, "hello");
    desk.step(vec![]);
    assert_eq!(desk.text, "**hello**");

    // Text + Bold + subsequent Text in the same frame preserves exact order.
    let mut desk = Desk::new();
    desk.step(vec![
        Event::Text("hi ".into()),
        key(Key::B, Modifiers::COMMAND),
        Event::Text("bold".into()),
    ]);
    assert_eq!(desk.text, "hi ");
    desk.step(vec![]);
    assert_eq!(desk.text, "hi **bold**");

    // IME Commit + Undo in the same frame commits first, then undoes on the next frame.
    let mut desk = Desk::new();
    desk.step(vec![
        Event::Ime(ImeEvent::Enabled),
        Event::Ime(ImeEvent::Preedit("に".into())),
    ]);
    desk.step(vec![
        Event::Ime(ImeEvent::Commit("日".into())),
        Event::Ime(ImeEvent::Disabled),
        key(Key::Z, Modifiers::COMMAND),
    ]);
    assert_eq!(desk.text, "日");
    desk.step(vec![]);
    assert_eq!(desk.text, "");
}

#[test]
fn smart_enter_repeats_and_exits_one_marker() {
    for (input, expected) in [
        ("- [X] café 月", "- [X] café 月\n- [ ] "),
        ("009) proof", "009) proof\n010) "),
        ("* parent\n  + child", "* parent\n  + child\n  + "),
        ("> > quote", "> > quote\n> > "),
        ("> - [ ] ", "> "),
        ("> > ", "> "),
        ("- ", ""),
    ] {
        let mut desk = Desk::new();
        desk.step(vec![Event::Text(input.into())]);
        desk.step(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(desk.text, expected, "input {input:?}");
        assert_eq!(desk.editor.sel.primary.index, expected.chars().count());
        desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(desk.text, input);
        desk.step(vec![key(Key::Y, Modifiers::COMMAND)]);
        assert_eq!(desk.text, expected);
    }
}

#[test]
fn smart_enter_stays_literal_outside_safe_eol_contexts() {
    for input in [
        "---\ntags:\n- raw",
        "\x60\x60\x60\x60md\n\x60\x60\x60\n- raw",
        "    - code",
        "- - -",
        "<!--\n- raw",
    ] {
        let mut desk = Desk::new();
        desk.step(vec![Event::Paste(input.into())]);
        desk.step(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(desk.text, format!("{input}\n"));
    }
    let mut desk = Desk::new();
    desk.step(vec![Event::Paste("- one\r\n- two".into())]);
    assert_eq!(desk.text, "- one\n- two");
    desk.step(vec![key(Key::Enter, Modifiers::SHIFT)]);
    assert_eq!(desk.text, "- one\n- two\n");
    desk.editor.sel = range(3, 3);
    desk.step(vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(desk.text, "- o\nne\n- two\n");
}

#[test]
fn smart_enter_does_not_finish_after_window_focus_loss() {
    let mut desk = Desk::new();
    desk.step(vec![Event::Text("- draft".into())]);
    desk.frame(RawInput {
        focused: false,
        events: vec![
            key(Key::End, Modifiers::NONE),
            key(Key::Enter, Modifiers::NONE),
        ],
        ..Default::default()
    });
    assert_eq!(desk.text, "- draft");
}

#[test]
fn smart_enter_after_escape_does_not_edit_an_unfocused_buffer() {
    let mut desk = Desk::new();
    desk.step(vec![Event::Text("- draft".into())]);
    let result = desk.step(vec![
        key(Key::Escape, Modifiers::NONE),
        key(Key::Enter, Modifiers::NONE),
    ]);
    assert!(!desk.editor.focused(&desk.ctx));
    assert!(!result.changed);
    assert_eq!(desk.text, "- draft");
}

#[test]
fn smart_enter_preserves_input_order_and_separate_undo() {
    let mut desk = Desk::new();
    desk.step(vec![
        Event::Text("- a".into()),
        key(Key::Enter, Modifiers::NONE),
        Event::Text("月".into()),
    ]);
    desk.step(vec![]);
    assert_eq!(desk.text, "- a\n- 月");
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "- a\n- ");
    desk.step(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(desk.text, "- a");
    desk.step(vec![
        Event::Text(" [[Light".into()),
        key(Key::Enter, Modifiers::NONE),
    ]);
    assert_eq!(desk.text, "- a [[Light Transport]]");
}
