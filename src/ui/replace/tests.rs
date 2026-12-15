use super::*;
use crate::{fixture::Fixture, parse};
use std::fs;

fn setup(ctx: &Context, notes: &[(&str, &str)]) -> (Fixture, App) {
    let f = Fixture::new();
    let root = f.0.join("space");
    for (path, text) in notes {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut files = parse::Files::new();
    parse::refresh_index(&root, &mut files, &[], true).unwrap();
    let mut app = App::new(root.clone(), ctx);
    app.author.reopen_from(Store::at(&root, &f.0));
    app.g = Arc::new(Graph::build(&files));
    (f, app)
}

fn query(find: &str, replacement: &str) -> Query {
    Query {
        find: find.into(),
        replacement: replacement.into(),
        ..Default::default()
    }
}

fn scan(app: &App, query: &Query) -> Result<Preview, String> {
    query.scan(
        app.author.batch_store().unwrap(),
        &app.g.files[..app.g.notes],
        &protected(&app.author),
        &batch::Progress::default(),
    )
}

fn submit(app: &mut App, ctx: &Context, request: Request) -> Result<(), String> {
    let mut review = app.replace.review.take().unwrap();
    let result = app.run_replace(ctx, &mut review, request);
    app.replace.review = Some(review);
    app.finish_batch(ctx);
    result
}

fn open(app: &mut App, ctx: &Context, q: Query) {
    app.execute(Action::ReplaceVault, ctx);
    app.finish_batch(ctx);
    app.replace.review.as_mut().unwrap().query = q;
    submit(app, ctx, Request::Preview).unwrap();
}

#[test]
fn leftmost_disjoint_literal_matches_and_unicode_word_boundaries() {
    let ctx = Context::default();
    let (_f, app) = setup(
        &ctx,
        &[("A.md", "aaaaa a.a a\na\nÉté été préété été_ été2 (ÉTÉ)")],
    );
    let spans = |q: &Query| {
        let preview = scan(&app, q).unwrap();
        preview.files[0]
            .hits
            .iter()
            .map(|h| h.span.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(spans(&query("aa", "b")), [0..2, 2..4]);
    let literal = spans(&query("a.a", "$1"));
    assert_eq!(literal.len(), 1);
    assert_eq!(literal[0], 6..9);
    assert!(scan(&app, &query("a\na", "")).is_err());
    assert!(scan(&app, &query("a", "\r")).is_err());
    let mut q = query("été", "date");
    q.word = true;
    assert_eq!(spans(&q).len(), 1);
    q.ignore_case = true;
    let preview = scan(&app, &q).unwrap();
    let file = &preview.files[0];
    assert_eq!(
        file.hits
            .iter()
            .map(|h| &file.base.text[h.span.clone()])
            .collect::<Vec<_>>(),
        ["Été", "été", "ÉTÉ"]
    );
}

#[test]
fn metadata_code_and_links_use_original_line_numbers() {
    let ctx = Context::default();
    let (_f, app) = setup(&ctx, &[("A.md", "---\ntitle: apple\n---\napple \x60apple\x60\n~~~rs\napple\n~~~\n[[apple|pear]] [fruit](apple.md)\n\n[ref]: apple.md\n")]);
    let mut q = query("apple", "plum");
    let preview = scan(&app, &q).unwrap();
    let hits = &preview.files[0].hits;
    assert_eq!(
        hits.iter().map(|h| (h.line, h.link)).collect::<Vec<_>>(),
        [(4, false), (8, true), (8, true), (10, true)]
    );
    assert!(hits[0].snippet.contains("plum"));
    q.code = true;
    assert_eq!(scan(&app, &q).unwrap().count, 6);
    q.frontmatter = true;
    assert_eq!(scan(&app, &q).unwrap().count, 7);
    q.code = false;
    assert_eq!(scan(&app, &q).unwrap().count, 5);
}

#[test]
fn nul_notes_are_skipped_through_apply_and_a_late_encoding_change_aborts() {
    let ctx = Context::default();
    let original = "\u{feff}a\r\né\na";
    let (_f, mut app) = setup(&ctx, &[("A.md", "a\0b\0"), ("B.md", original)]);
    let a = app.root.join("A.md");
    let b = app.root.join("B.md");
    open(&mut app, &ctx, query("a", "xy"));
    let preview = app
        .replace
        .review
        .as_ref()
        .unwrap()
        .preview
        .as_ref()
        .unwrap();
    assert_eq!(preview.count, 2);
    assert_eq!(preview.files.len(), 1);
    assert!(preview
        .skipped
        .iter()
        .any(|s| s.contains("A.md") && s.contains("NUL")));
    submit(&mut app, &ctx, Request::Apply).unwrap();
    assert_eq!(fs::read(&a).unwrap(), b"a\0b\0");
    assert_eq!(fs::read(&b).unwrap(), "\u{feff}xy\r\né\nxy".as_bytes());

    open(&mut app, &ctx, query("x", "z"));
    fs::write(&b, b"x\0y\0").unwrap();
    submit(&mut app, &ctx, Request::Apply).unwrap();
    assert!(app.replace.review.as_ref().unwrap().messages[0].contains("B.md"));
    assert_eq!(fs::read(&b).unwrap(), b"x\0y\0");
    assert!(scan(&app, &query("x", "z\0")).is_err());
}

#[test]
fn link_warnings_track_destination_bytes_in_html_markdown_and_opted_in_yaml() {
    let ctx = Context::default();
    let note = concat!(
        "---\ntitle: apple\nrelated: \"[[apple|apple]]\"\n---\n",
        "é <a title='apple' href=\"apple.md\">apple</a>\n",
        "<img src='img/apple.png' alt='apple'>\n\n",
        "[apple](apple.md \"apple\") [[apple|apple]]\n",
        "<!-- <img src='apple'> -->\n",
        "\n[apple](https://example.org/apple/) <https://example.org/apple>\n",
        "<a href='https://example.org/apple'>apple</a>\n",
    );
    let (_f, app) = setup(&ctx, &[("A.md", note)]);
    let mut q = query("apple", "pear");
    for frontmatter in [false, true] {
        q.frontmatter = frontmatter;
        let preview = scan(&app, &q).unwrap();
        let hits = &preview.files[0].hits;
        let mut expected = Vec::new();
        if frontmatter {
            expected.extend([(2, false), (3, true), (3, false)]);
        }
        expected.extend([
            (5, false),
            (5, true),
            (5, false),
            (6, true),
            (6, false),
            (8, false),
            (8, true),
            (8, false),
            (8, true),
            (8, false),
            (9, false),
            (11, false),
            (11, true),
            (11, true),
            (12, true),
            (12, false),
        ]);
        assert_eq!(
            hits.iter().map(|h| (h.line, h.link)).collect::<Vec<_>>(),
            expected
        );
        assert!(hits.iter().all(|h| &note[h.span.clone()] == "apple"));
    }
    assert!(parse::editable_links(note)
        .iter()
        .all(|link| !note[link.span.clone()].contains("https:")));
}

#[test]
fn preview_warns_only_on_source_destinations_in_nested_and_multiline_links() {
    let ctx = Context::default();
    let note = concat!(
        "é [![icon](icon.png)](https://example.org/apple)\n",
        "[label](\n  https://example.org/apple\n)\n",
        "[nested [apple]](apple.md (apple))\n",
        "[![apple](apple.png \"apple\")](other.md \"apple\")\n",
        "[apple](\n  <two apple.md#apple>\n  'apple')\n",
        "[apple](path (apple)) [](/apple) ![](apple.png)\n",
    );
    let (_f, mut app) = setup(&ctx, &[("A.md", note)]);
    open(&mut app, &ctx, query("apple", "pear"));
    let review = app.replace.review.as_ref().unwrap();
    let hits = &review.preview.as_ref().unwrap().files[0].hits;
    assert_eq!(
        hits.iter().map(|h| (h.line, h.link)).collect::<Vec<_>>(),
        [
            (1, true),
            (3, true),
            (5, false),
            (5, true),
            (5, false),
            (6, false),
            (6, true),
            (6, false),
            (6, false),
            (7, false),
            (8, true),
            (8, false),
            (9, false),
            (10, false),
            (10, false),
            (10, true),
            (10, true),
        ]
    );
}

#[test]
fn preview_warns_through_encoded_destinations_without_making_them_editable() {
    let ctx = Context::default();
    let note = concat!(
        "<img src='apple&amp;pear.png'>\n",
        "<a title='apple' href='pear&#46;apple&#apple'>apple</a>\n\n",
        "[apple][ref]\n\n[ref]: apple&amp;pear.md \"apple\"\n",
    );
    let (_f, mut app) = setup(&ctx, &[("A.md", note)]);
    open(&mut app, &ctx, query("apple", "plum"));
    let review = app.replace.review.as_ref().unwrap();
    let hits = &review.preview.as_ref().unwrap().files[0].hits;
    assert_eq!(
        hits.iter().map(|h| (h.line, h.link)).collect::<Vec<_>>(),
        [
            (1, true),
            (2, false),
            (2, true),
            (2, false),
            (2, false),
            (4, false),
            (6, true),
            (6, false)
        ]
    );
    for literal in ["&amp;", "pear.png", "&#46;"] {
        let preview = scan(&app, &query(literal, "plum")).unwrap();
        assert!(preview.count > 0);
        assert!(preview.files[0].hits.iter().all(|h| h.link));
    }
    let (editable, manual) = parse::move_links(note);
    assert!(editable.is_empty());
    assert_eq!(manual.len(), 3);
}

#[test]
fn preview_excludes_entity_fragments_without_decoding_paths_twice() {
    let ctx = Context::default();
    let note = concat!(
        "é <a href='doc.md&#35;apple'>label</a>\n",
        "<a href='doc.md&#x23;apple'>label</a>\n",
        "[label](doc.md&#35;apple) [label](doc.md&#X023;apple)\n\n",
        "[ref]: doc.md&#35;apple\n\n[label][ref]\n\n",
        "[hex]: doc.md&#x23;apple\n\n[label][hex]\n",
        "[label](doc.md&num;apple) <img src='doc.md&num;apple'>\n",
        "[label](doc%23apple) <img src='doc%23apple'>\n",
        "[label](doc&amp;num;apple) <img src='doc&amp;num;apple'>\n",
        "[label](doc&#46;apple#apple) [label](doc\\#apple)\n",
        "<a href='doc\\#apple'>apple</a> <https://example.org/&#46;apple>\n",
    );
    let (_f, mut app) = setup(&ctx, &[("A.md", note)]);
    open(&mut app, &ctx, query("apple", "pear"));
    let review = app.replace.review.as_ref().unwrap();
    let hits = &review.preview.as_ref().unwrap().files[0].hits;
    assert_eq!(hits.len(), 18);
    let warned = hits
        .iter()
        .filter(|h| h.link)
        .map(|h| h.span.start)
        .collect::<Vec<_>>();
    let expected = [
        "doc%23apple",
        "doc&amp;num;apple",
        "doc&#46;apple",
        "doc\\#apple)",
    ]
    .into_iter()
    .flat_map(|pattern| note.match_indices(pattern))
    .map(|(start, text)| start + text.find("apple").unwrap())
    .collect::<Vec<_>>();
    assert_eq!(warned, expected);
    for (literal, expected) in [("doc.md", true), ("&#35;", false), ("&#x23;", false)] {
        let preview = scan(&app, &query(literal, "pear")).unwrap();
        assert!(preview.count > 0);
        assert!(preview.files[0].hits.iter().all(|h| h.link == expected));
    }
}

#[test]
fn preview_skips_quote_markers_on_destination_continuation_lines() {
    let ctx = Context::default();
    let note = concat!(
        "> [label](\n>   https://example.org/apple\n> )\n\n",
        "> [ref]:\n>   https://example.org/apple\n\n[apple][ref]\n\n",
        "> - > [apple](\r\n>   >   <é&#46;apple#apple>\r\n>   >   \"apple\")\r\n\r\n",
        "> [label](>apple)\n",
    );
    let (_f, mut app) = setup(&ctx, &[("A.md", note)]);
    open(&mut app, &ctx, query("apple", "pear"));
    let review = app.replace.review.as_ref().unwrap();
    let hits = &review.preview.as_ref().unwrap().files[0].hits;
    assert_eq!(
        hits.iter().map(|h| (h.line, h.link)).collect::<Vec<_>>(),
        [
            (2, true),
            (6, true),
            (8, false),
            (10, false),
            (11, true),
            (11, false),
            (12, false),
            (14, true),
        ]
    );
    let preview = scan(&app, &query(">", "x")).unwrap();
    let marked = preview.files[0]
        .hits
        .iter()
        .filter(|h| h.link)
        .collect::<Vec<_>>();
    assert_eq!(marked.len(), 1);
    assert_eq!(
        marked[0].span.start,
        preview.files[0].base.text.rfind(">apple").unwrap()
    );
}

#[test]
fn folder_boundaries_and_caps_do_not_return_partial_batches() {
    let ctx = Context::default();
    let (_f, app) = setup(
        &ctx,
        &[
            ("a/x.md", "one"),
            ("a/sub/y.md", "one"),
            ("ab/z.md", "one"),
            ("root.md", "one"),
        ],
    );
    let mut q = query("one", "");
    q.folder = Some("a".into());
    q.scope = Scope::Folder;
    assert_eq!(scan(&app, &q).unwrap().count, 1);
    q.scope = Scope::Subtree;
    assert_eq!(scan(&app, &q).unwrap().count, 2);
    q.folder = Some(String::new());
    assert_eq!(scan(&app, &q).unwrap().count, 4);
    let store = app.author.batch_store().unwrap();
    let paths = vec!["root.md".to_owned(); 501];
    assert!(q
        .scan(store, &paths, &BTreeSet::new(), &batch::Progress::default())
        .err()
        .unwrap()
        .contains("500 files"));
    fs::write(app.root.join("root.md"), "one".repeat(10_001)).unwrap();
    assert!(scan(&app, &q).err().unwrap().contains("10000 matches"));
}

#[test]
fn stale_raw_bytes_abort_all_selected_files_and_preview_can_retry() {
    let ctx = Context::default();
    let (_f, mut app) = setup(&ctx, &[("A.md", "one"), ("B.md", "one\r\n")]);
    open(&mut app, &ctx, query("one", "two"));
    fs::write(app.root.join("B.md"), "one\n").unwrap();
    submit(&mut app, &ctx, Request::Apply).unwrap();
    assert_eq!(fs::read_to_string(app.root.join("A.md")).unwrap(), "one");
    assert!(app.replace.review.as_ref().unwrap().messages[0].contains("B.md"));
    assert!(app.replace.undo.is_none());
    submit(&mut app, &ctx, Request::Preview).unwrap();
    submit(&mut app, &ctx, Request::Apply).unwrap();
    assert_eq!(fs::read_to_string(app.root.join("B.md")).unwrap(), "two\n");
}

#[test]
fn recovered_draft_excluded_and_protection_checked_again_on_submit() {
    let ctx = Context::default();
    let (f, mut app) = setup(&ctx, &[("A.md", "one"), ("B.md", "one")]);
    open(&mut app, &ctx, query("one", "two"));
    let store = app.author.batch_store().unwrap();
    store
        .checkpoint("A.md", &store.load("A.md").unwrap(), "draft")
        .unwrap();
    app.author.release();
    app.author.reopen_from(Store::at(&app.root, &f.0));
    assert!(submit(&mut app, &ctx, Request::Apply)
        .unwrap_err()
        .contains("Unsaved draft"));
    submit(&mut app, &ctx, Request::Preview).unwrap();
    let preview = app
        .replace
        .review
        .as_ref()
        .unwrap()
        .preview
        .as_ref()
        .unwrap();
    assert_eq!(preview.count, 1);
    assert!(preview.skipped[0].contains("A.md"));
    submit(&mut app, &ctx, Request::Apply).unwrap();
    assert_eq!(fs::read_to_string(app.root.join("A.md")).unwrap(), "one");
    assert_eq!(fs::read_to_string(app.root.join("B.md")).unwrap(), "two");
    assert!(app.author.dirty("A.md"));
}

#[test]
fn undo_checks_every_digest_on_open_and_again_at_publication() {
    let ctx = Context::default();
    let original = "\u{feff}éé\r\nok\né\r\n";
    let (_f, mut app) = setup(&ctx, &[("A.md", original), ("B.md", "é!\n")]);
    open(&mut app, &ctx, query("é", ""));
    submit(&mut app, &ctx, Request::Apply).unwrap();
    let a = app.root.join("A.md");
    let b = app.root.join("B.md");
    let written = "\u{feff}\r\nok\n\r\n";
    assert_eq!(fs::read_to_string(&a).unwrap(), written);
    app.open_replace(&ctx);
    app.finish_batch(&ctx);
    assert!(app.replace.review.as_ref().unwrap().undo_blocked.is_empty());
    fs::write(&b, "!\r\n").unwrap();
    submit(&mut app, &ctx, Request::Undo).unwrap();
    assert!(app.replace.review.as_ref().unwrap().undo_blocked[0].contains("B.md"));
    assert_eq!(fs::read_to_string(&a).unwrap(), written);
    assert_eq!(fs::read_to_string(&b).unwrap(), "!\r\n");
    app.replace.review = None;
    app.open_replace(&ctx);
    app.finish_batch(&ctx);
    assert!(app.replace.review.as_ref().unwrap().undo_blocked[0].contains("B.md"));
    fs::write(&b, "!\n").unwrap();
    app.replace.review = None;
    app.open_replace(&ctx);
    app.finish_batch(&ctx);
    submit(&mut app, &ctx, Request::Undo).unwrap();
    assert!(app.replace.undo.is_none());
    assert_eq!(fs::read_to_string(&a).unwrap(), original);
    assert_eq!(fs::read_to_string(&b).unwrap(), "é!\n");
}

#[test]
fn crowded_minimum_window_keeps_actions_reachable_and_confirmation_scrollable() {
    let ctx = Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(640., 360.));
    let original = "[[apple]]\n".repeat(251);
    let (_f, mut app) = setup(&ctx, &[("A.md", &original), ("B.md", "old")]);
    open(&mut app, &ctx, query("old", "new"));
    submit(&mut app, &ctx, Request::Apply).unwrap();
    fs::write(app.root.join("B.md"), "external").unwrap();
    let mut q = query("apple", "pear");
    q.scope = Scope::Folder;
    q.folder = Some(String::new());
    open(&mut app, &ctx, q.clone());
    let review = app.replace.review.as_ref().unwrap();
    assert!(!review.undo_blocked.is_empty());
    assert_eq!(review.preview.as_ref().unwrap().count, 251);

    let frame = |app: &mut App, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                let _scope = app.apply_appearance(ctx);
                app.batch_dialog(ctx);
            },
        )
    };
    let click = |app: &mut App, label: &str| {
        for _ in 0..3 {
            frame(app, vec![]);
        }
        let pos = frame(app, vec![])
            .shapes
            .iter()
            .find_map(|s| {
                let Shape::Text(t) = &s.shape else {
                    return None;
                };
                let rect = t.visual_bounding_rect();
                (t.galley.text() == label && screen.intersect(s.clip_rect).contains_rect(rect))
                    .then_some(rect.center())
            })
            .unwrap_or_else(|| panic!("Missing or clipped {label}"));
        for pressed in [true, false] {
            frame(
                app,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    };
    click(&mut app, "Close");
    assert!(!app.replace.open());
    open(&mut app, &ctx, q);
    click(&mut app, "Preview");
    assert!(app.batch.is_some());
    app.finish_batch(&ctx);
    click(&mut app, "Undo last replace");
    click(&mut app, "Apply selected");
    assert!(app.batch.is_none());
    frame(
        &mut app,
        vec![
            Event::PointerMoved(pos2(320., 110.)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -500.),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    click(&mut app, "I reviewed this large batch and want to apply it");
    click(&mut app, "Apply selected");
    assert!(app.batch.is_some());
    app.finish_batch(&ctx);
    assert_eq!(
        fs::read_to_string(app.root.join("A.md")).unwrap(),
        "[[pear]]\n".repeat(251)
    );
    assert_eq!(
        fs::read_to_string(app.root.join("B.md")).unwrap(),
        "external"
    );
}

#[test]
fn interrupted_undo_recovers_the_exact_post_replace_bytes() {
    let ctx = Context::default();
    let original = "\u{feff}one\r\none\n";
    let (f, mut app) = setup(&ctx, &[("A.md", original), ("B.md", "one")]);
    open(&mut app, &ctx, query("one", "longer"));
    submit(&mut app, &ctx, Request::Apply).unwrap();
    let store = app.author.batch_store().unwrap();
    let edits: Vec<_> = app
        .replace
        .undo
        .as_ref()
        .unwrap()
        .iter()
        .map(|file| BatchEdit {
            path: file.path.clone(),
            expected_base: Some(file.check(store).unwrap()),
            edits: file.edits.clone(),
        })
        .collect();
    assert!(std::panic::catch_unwind(|| {
        let _ = store.apply_batch(&edits, None, |done, _, _| assert_eq!(done, 0));
    })
    .is_err());
    assert_eq!(
        fs::read(app.root.join("A.md")).unwrap(),
        original.as_bytes()
    );
    app.author.release();
    app.author.reopen_from(Store::at(&app.root, &f.0));
    app.open_replace(&ctx);
    assert!(!app.replace.open());
    let store = app.author.batch_store().unwrap();
    assert!(
        !store
            .rollback_batch(&BTreeSet::new(), |_, _| {})
            .unwrap()
            .retained
    );
    assert_eq!(
        fs::read(app.root.join("A.md")).unwrap(),
        "\u{feff}longer\r\nlonger\n".as_bytes()
    );
    assert_eq!(fs::read(app.root.join("B.md")).unwrap(), b"longer");
    assert!(store.check_intent().is_ok());
}

#[test]
fn interrupted_replace_uses_shared_recovery_and_restores_exact_bytes() {
    let ctx = Context::default();
    let original = "\u{feff}one\r\none\n";
    let (f, mut app) = setup(&ctx, &[("A.md", original), ("B.md", "one")]);
    let edits = scan(&app, &query("one", "new")).unwrap().selected("new");
    let store = app.author.batch_store().unwrap();
    assert!(std::panic::catch_unwind(|| {
        let _ = store.apply_batch(&edits, None, |done, _, _| assert_eq!(done, 0));
    })
    .is_err());
    assert_eq!(
        fs::read_to_string(app.root.join("A.md")).unwrap(),
        "\u{feff}new\r\nnew\n"
    );
    app.author.release();
    app.author.reopen_from(Store::at(&app.root, &f.0));
    app.open_replace(&ctx);
    assert!(!app.replace.open());
    assert!(app.author.batch_recovery.is_some());
    let store = app.author.batch_store().unwrap();
    let report = store.rollback_batch(&BTreeSet::new(), |_, _| {}).unwrap();
    assert!(!report.retained);
    assert_eq!(fs::read_to_string(app.root.join("A.md")).unwrap(), original);
    assert!(store.check_intent().is_ok());
}
