//! Headless egui regression tests for docking, focus, panes and layout at scale.
use super::*;

fn loaded(ctx: &Context) -> App {
    let mut app = App::new(Default::default(), ctx);
    let entries = ["Alpha.md", "Beta.md", "Gamma.md", "Delta.md"];
    let source = "# Optics\n\nA ray of light.\n\n## Sample\n\n[[Beta]]\n\n".repeat(48);
    let files = entries
        .into_iter()
        .map(|path| {
            (
                path.into(),
                crate::parse::File {
                    stamp: (std::time::UNIX_EPOCH, 0),
                    data: Some(crate::parse::scan(&source)),
                },
            )
        })
        .collect();
    app.g = Arc::new(Graph::build(&files));
    app.nav.index(&app.g);
    let (worker, frame) = layout::spawn(
        app.g.clone(),
        Default::default(),
        ctx.clone(),
        app.forces,
        true,
    );
    app.worker = Some(worker);
    app.frame = frame;
    app.ws.right = false;
    app.sidebar = false;
    app.sync();
    app
}

#[test]
fn pointer_drag_docks_a_tab_and_preserves_pin_and_identity() {
    let ctx = Context::default();
    let mut a = loaded(&ctx);
    a.open_note(0, None, 0);
    a.execute(Action::PinTab, &ctx);
    let first = a.ws.current().id;
    a.execute(Action::SplitVertical, &ctx);
    let second = a.ws.current().id;
    let frame = |a: &mut App, events: Vec<Event>| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 740.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| a.desktop(ui));
            },
        );
    };
    let tap = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let p = pos2(54., 28.);
    let q = pos2(654., 28.);
    frame(&mut a, vec![]);
    frame(&mut a, vec![Event::PointerMoved(p), tap(p, true)]);
    frame(&mut a, vec![Event::PointerMoved(pos2(110., 28.))]);
    frame(&mut a, vec![Event::PointerMoved(q)]);
    frame(&mut a, vec![tap(q, false)]);
    assert_eq!(a.ws.current().id, first);
    assert!(a.ws.current().pin);
    assert_eq!(a.ws.tabs.len(), 2);
    assert!(a.ws.tabs.iter().all(|tab| tab.group == 1));
    assert!(a.ws.tabs.iter().any(|tab| tab.id == second));
    assert_eq!(a.ws.other, None);
}
#[test]
fn layout_recovery_never_overwrites_user_names() {
    let ctx = Context::default();
    let mut a = loaded(&ctx);
    a.ws.layouts.insert(
        "Previous layout".into(),
        LayoutState {
            left: false,
            ..Default::default()
        },
    );
    a.open_note(1, None, 0);
    let id = a.ws.current().id;
    a.restore_layout(LayoutState::default());
    assert!(!a.ws.layouts["Previous layout"].left);
    let previous = a.ws.previous_layout.take().unwrap();
    a.restore_layout(previous);
    assert_eq!(a.ws.current().id, id);
    assert_eq!(a.ws.view(), View::Note);
}
fn render(ctx: &Context, app: &mut App, width: f32) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 810.))),
            ..Default::default()
        },
        |ctx| {
            let _scope = app.apply_appearance(ctx);
            app.sync();
            CentralPanel::default().show(ctx, |ui| app.desktop(ui));
            app.palette(ctx);
        },
    )
}
#[test]
fn sidebar_omits_status_row_and_keeps_settings_anchored() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.sidebar = true;
    app.ws.reduced_motion = true;

    for (width, height) in [(1360., 870.), (1360., 680.), (760., 870.)] {
        app.error = if height < 800. {
            "Index unavailable".into()
        } else {
            String::new()
        };
        let mut bottom = height;
        let frame = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                ..Default::default()
            },
            |ctx| {
                let _scope = app.apply_appearance(ctx);
                app.panels(ctx);
                bottom = ctx.available_rect().bottom();
            },
        );
        let row = |label: &str| {
            frame.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos.y),
                _ => None,
            })
        };
        for label in ["Check index", "Indexing\u{2026}", "Watch inactive"] {
            assert!(row(label).is_none());
        }
        assert!(!frame
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().starts_with("Live ") )));
        let settings = row("Settings");

        assert_eq!(settings.is_some(), width >= 820.);
        if let Some(y) = settings {
            assert!(
                (bottom - 46. ..bottom - 12.).contains(&y),
                "Settings at {y} of {bottom}"
            );
        }
    }
}

#[test]
fn nested_note_panes_reflow_independently_and_restore_keyboard_focus() {
    let ctx = Context::default();
    let mut a = loaded(&ctx);
    a.open_note(0, None, 0);
    for (id, action) in [(1, Action::SplitVertical), (2, Action::SplitHorizontal)] {
        a.execute(action, &ctx);
        a.open_note(id, None, 0);
    }
    let selected = a.ws.current().id;
    render(&ctx, &mut a, 1450.);
    assert_eq!(a.platform.readers.iter().flatten().count(), 2);
    assert!(a.reader.doc.is_some());
    a.ws.appearance.font_size = 2;
    render(&ctx, &mut a, 1450.);
    assert!(a
        .platform
        .readers
        .iter()
        .flatten()
        .all(|(_, r)| r.doc.is_some()));
    for _ in 0..3 {
        a.execute(Action::NextPane, &ctx);
        render(&ctx, &mut a, 430.);
    }
    assert_eq!(a.ws.current().id, selected);
    a.execute(Action::PinTab, &ctx);
    a.execute(Action::CloseTab, &ctx);
    assert_eq!(a.ws.current().id, selected);
    a.open_note(3, None, 3);
    a.open_note(0, None, 3);
    assert_eq!(a.ws.tabs.iter().filter(|t| t.preview).count(), 1);
    a.execute(Action::Presentation, &ctx);
    assert!(!a.ws.current().preview);
}
#[test]
fn action_ids_are_unique_and_defaults_round_trip() {
    let mut keys = std::collections::BTreeSet::new();
    for &(label, _, action) in commands::ITEMS {
        let id = serde_json::to_string(&action).unwrap();
        assert!(keys.insert(id.clone()));
        assert_eq!(action, serde_json::from_str(&id).unwrap());
        assert!(!label.is_empty());
    }
    assert!(commands::Keys::default().valid());
}
#[test]
fn nested_panes_and_extension_manager_render_at_scale_extremes() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.open_note(0, None, 0);
    app.execute(Action::SplitVertical, &ctx);
    app.execute(Action::SplitHorizontal, &ctx);
    app.show_view(View::Extensions);
    for w in [1280., 1366., 1600., 1920., 2560., 3840.] {
        for scale in [0.75, 1., 1.25, 1.5, 1.75, 2.] {
            ctx.set_pixels_per_point(scale);
            let output = render(&ctx, &mut app, w / scale);
            assert!(output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Extensions")));
            assert_eq!(app.ws.tabs.len(), 4);
        }
    }
}

#[test]
fn nested_split_keeps_the_rail_after_adding_a_lower_pane() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.sidebar = true;
    app.ws.reduced_motion = true;
    let saved = app.ws.nav_width;
    app.open_note(0, None, 0);
    for action in [Action::SplitVertical, Action::SplitHorizontal] {
        app.execute(action, &ctx);
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(980., 740.))),
                ..Default::default()
            },
            |ctx| {
                app.panels(ctx);
                assert!(ctx.available_rect().width() > 900.);
            },
        );
    }
    assert_eq!(saved, app.ws.nav_width);
    app.execute(Action::Merge, &ctx);
    assert!(!app.ws.dock.has_columns());
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn keyboard_search_keeps_focus_on_empty_enter_and_opens_beside() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.open_note(0, None, 0);
    let step = |app: &mut App, events| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.))),
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.panels(ctx);
            },
        );
    };
    step(&mut app, vec![key_event(Key::K, Modifiers::COMMAND)]);
    step(&mut app, vec![key_event(Key::Enter, Modifiers::NONE)]);
    assert!(ctx.memory(|m| m.has_focus(Id::new("note search"))));
    step(&mut app, vec![Event::Text("Beta".into())]);
    step(&mut app, vec![key_event(Key::Enter, Modifiers::SHIFT)]);
    assert_eq!(app.ws.current().page.path, "Beta.md");
    assert!(app.ws.dock.has_columns());
}

#[test]
fn escape_reaches_the_page_when_no_overlay_is_open() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.show_view(View::Settings);
    let _ = ctx.run(
        RawInput {
            events: vec![key_event(Key::Escape, Modifiers::NONE)],
            ..Default::default()
        },
        |ctx| {
            app.shortcuts(ctx);
            assert!(ctx.input(|i| i.key_pressed(Key::Escape)));
        },
    );
}

#[test]
fn command_palette_rejects_empty_enter_without_losing_typing_focus() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.execute(Action::Palette, &ctx);
    for events in [
        vec![],
        vec![Event::Text("zzzzzz".into())],
        vec![key_event(Key::Enter, Modifiers::NONE)],
    ] {
        let _ = ctx.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| app.palette(ctx),
        );
    }
    assert!(app.commands.is_open());
    assert!(ctx.memory(|m| m.has_focus(Id::new(("palette", 1u8)).with("input"))));
}

#[test]
fn quick_open_footer_predicts_the_actual_target() {
    for (mods, verb, more, split, preview) in [
        (Modifiers::NONE, "Open", 0, false, false),
        (Modifiers::COMMAND, "New tab", 1, false, false),
        (Modifiers::SHIFT, "Split", 1, true, false),
        (Modifiers::ALT, "Preview", 1, false, true),
        (
            Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT,
            "Preview",
            1,
            false,
            true,
        ),
    ] {
        let ctx = Context::default();
        let mut app = loaded(&ctx);
        let before = app.ws.tabs.len();
        app.execute(Action::Open, &ctx);
        let frame = |app: &mut App, modifiers, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 360.))),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| app.palette(ctx),
            )
        };
        let _ = frame(&mut app, Modifiers::NONE, vec![]);
        let _ = frame(&mut app, Modifiers::NONE, vec![Event::Text("Beta".into())]);
        let out = frame(&mut app, mods, vec![]);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == verb && s.clip_rect.contains(t.pos))));
        let _ = frame(&mut app, mods, vec![key_event(Key::Enter, mods)]);
        assert!(!app.commands.is_open());
        assert_eq!(app.ws.current().page.path, "Beta.md");
        assert_eq!(app.ws.tabs.len(), before + more);
        assert_eq!(app.ws.dock.has_columns(), split);
        assert_eq!(app.ws.current().preview, preview);
    }
}

#[test]
fn shell_and_collections_render_across_desktop_sizes_and_scaling() {
    let ctx = Context::default();
    let mut app = loaded(&ctx);
    app.sidebar = true;
    app.ws.reduced_motion = true;
    for (width, height) in [
        (1280., 720.),
        (1366., 768.),
        (1440., 900.),
        (1600., 900.),
        (1920., 1080.),
        (2560., 1440.),
        (3840., 2160.),
    ] {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            ctx.set_pixels_per_point(scale);
            let size = vec2(width, height) / scale;
            for (view, title) in [
                (View::Home, "Home"),
                (View::Library, "Library"),
                (View::Settings, "Settings"),
            ] {
                app.show_view(view);
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        let _scope = app.apply_appearance(ctx);
                        app.panels(ctx);
                        CentralPanel::default().show(ctx, |ui| app.desktop(ui));
                    },
                );
                assert!(out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.text()==title && t.galley.job.sections[0].format.font_id.size>=18. && s.clip_rect.contains(t.pos))),"{title} {size:?} at {scale}");
            }
        }
    }
}

#[test]
fn tag_counts_keep_their_right_edge_when_titles_truncate() {
    let ctx = Context::default();
    let out = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(226., 200.))),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                context_row(ui, Icon::Tag, "Small", "", Some(4), false);
                context_row(
                    ui,
                    Icon::Check,
                    "An especially long tag with a nested/second level",
                    "",
                    Some(2012),
                    true,
                );
            });
        },
    );
    let bounds = |label: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .unwrap()
    };
    let count = bounds("2012");
    assert!((bounds("4").right() - count.right()).abs() <= 1.);
    assert!(bounds("An especially long tag with a nested/second level").right() < count.left());
}

#[test]
fn clear_button_stays_inside_a_populated_filter() {
    let ctx = Context::default();
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(226., 200.))),
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let width = ui.available_width();
                for mut query in [String::new(), "long nested tag".repeat(8)] {
                    let frame = ui.scope(|ui| filter_field(ui, &mut query, "Find tags"));
                    assert!((frame.response.rect.width() - width).abs() <= 1.);
                }
            });
        },
    );
}

#[test]
fn studio_controls_accept_pointer_and_keyboard_input() {
    let ctx = Context::default();
    install(&ctx);
    let mut enabled = false;
    let mut selected = 0;
    let mut number = 2;
    let mut frame = |events: Vec<Event>| {
        let mut centers = [Pos2::ZERO; 3];
        let output = ctx.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    centers[0] = ui_toggle(ui, &mut enabled, "Enabled").rect.center();
                    centers[1] = ui
                        .scope(|ui| {
                            ui_segmented(
                                ui,
                                "test-choices",
                                &mut selected,
                                &[(0, "One"), (1, "Two")],
                            );
                        })
                        .response
                        .rect
                        .right_center()
                        - vec2(14., 0.);
                    centers[2] =
                        ui_slider_u8(ui, &mut number, 0..=10, "").rect.left_center() + vec2(8., 0.);
                });
            },
        );
        assert!(!ctx
            .tessellate(output.shapes, output.pixels_per_point)
            .is_empty());
        (centers, enabled, selected, number)
    };
    let positions = frame(vec![]).0;
    for pos in positions {
        for pressed in [true, false] {
            frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }
    let (_, enabled, selected, number) = frame(vec![key_event(Key::ArrowRight, Modifiers::NONE)]);
    assert!(enabled);
    assert_eq!(selected, 1);
    assert_eq!(number, 1);
}
