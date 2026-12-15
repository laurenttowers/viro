//! One control implementation for category pages and individual search results.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Setting {
    Scale,
    Motion,
    Spacing,
    UiSize,
    Speed,
    Startup,
    Size,
    Height,
    Paragraph,
    Tracking,
    Heading,
    Weight,
    Full,
    Width,
    Numbers,
    Wrap,
    Compact,
    Hide,
    NavWidth,
    DetailWidth,
    Arrows,
    Delay,
    Mute,
}
use Setting::*;
const ALL: &[(Setting, usize, &str, &str)] = &[
    (
        Scale,
        APPEARANCE,
        "Interface scale",
        "Zoom the entire application relative to Windows DPI",
    ),
    (
        Motion,
        APPEARANCE,
        "Reduce motion",
        "Disable animated transitions and network flights",
    ),
    (
        Spacing,
        APPEARANCE,
        "Item spacing",
        "Adjust gaps between interface controls",
    ),
    (
        UiSize,
        APPEARANCE,
        "Interface text adjustment",
        "Increase labels and menu font size",
    ),
    (
        Speed,
        APPEARANCE,
        "Animation speed",
        "Change the duration of interface motion",
    ),
    (
        Startup,
        APPEARANCE,
        "Open Home on startup",
        "Prefer dashboard over the last active tab",
    ),
    (
        Size,
        READER,
        "Body size",
        "Set Markdown reading text size in points",
    ),
    (
        Height,
        READER,
        "Line height",
        "Set spacing within a paragraph",
    ),
    (
        Weight,
        READER,
        "Body weight",
        "Use the original face or a heavier Segoe UI variant for Markdown text",
    ),
    (
        Paragraph,
        READER,
        "Paragraph spacing",
        "Set vertical gaps between reading blocks",
    ),
    (
        Tracking,
        READER,
        "Letter spacing",
        "Adjust tracking between body characters",
    ),
    (
        Heading,
        READER,
        "Heading scale",
        "Adjust heading hierarchy relative to body text",
    ),
    (
        Full,
        READER,
        "Full width",
        "Expand Markdown text to the pane edges",
    ),
    (
        Width,
        READER,
        "Reading width",
        "Limit the text column when full width is off",
    ),
    (
        Numbers,
        READER,
        "Code line numbers",
        "Number lines in code blocks",
    ),
    (
        Wrap,
        READER,
        "Wrap code",
        "Wrap long source lines inside blocks",
    ),
    (
        Compact,
        NAVIGATION,
        "Compact sidebar",
        "Use dense navigation rows",
    ),
    (
        Hide,
        NAVIGATION,
        "Hide folder counts",
        "Remove totals from the explorer",
    ),
    (
        NavWidth,
        NAVIGATION,
        "Sidebar width",
        "Resize the left navigation panel",
    ),
    (
        DetailWidth,
        NAVIGATION,
        "Inspector width",
        "Resize the right details panel",
    ),
    (
        Arrows,
        GRAPH,
        "Network arrows",
        "Show link direction on edges",
    ),
    (
        Delay,
        SEARCH,
        "Preview delay",
        "Set the tooltip hover wait in seconds",
    ),
    (
        Mute,
        APPEARANCE,
        "Do not disturb",
        "Mute transient notification popups",
    ),
];
impl App {
    fn changed_setting(&self, k: Setting) -> bool {
        match k {
            Scale => self.ws.scale.unwrap_or(1.) != 1.,
            Motion => self.ws.reduced_motion,
            Spacing => self.ws.appearance.spacing != 0,
            UiSize => self.ws.appearance.font_size != 0,
            Speed => self.ws.appearance.speed != 0,
            Startup => self.ws.start_home,
            Size => self.prefs.size != 16.,
            Height => self.prefs.line != 1.6,
            Paragraph => self.prefs.gap != 12.,
            Tracking => self.prefs.tracking != 0.,
            Heading => self.prefs.heading_scale != 1.,
            Weight => self.prefs.weight != 0,
            Full => self.prefs.full,
            Width => self.prefs.width != 808.,
            Numbers => self.prefs.numbers,
            Wrap => self.prefs.wrap,
            Compact => self.ws.dense,
            Hide => self.ws.hide_counts,
            NavWidth => self.ws.nav_width != 252.,
            DetailWidth => self.ws.inspector_width != 316.,
            Arrows => self.ws.graph.style.arrows,
            Delay => self.ws.delay.unwrap_or(0.15) != 0.15,
            Mute => self.ws.dnd,
        }
    }
    fn reset_setting(&mut self, k: Setting) {
        match k {
            Scale => self.ws.scale = None,
            Motion => self.ws.reduced_motion = false,
            Spacing => self.ws.appearance.spacing = 0,
            UiSize => self.ws.appearance.font_size = 0,
            Speed => self.ws.appearance.speed = 0,
            Startup => self.ws.start_home = false,
            Size => self.prefs.size = 16.,
            Height => self.prefs.line = 1.6,
            Paragraph => self.prefs.gap = 12.,
            Tracking => self.prefs.tracking = 0.,
            Heading => self.prefs.heading_scale = 1.,
            Weight => self.prefs.weight = 0,
            Full => self.prefs.full = false,
            Width => self.prefs.width = 808.,
            Numbers => self.prefs.numbers = false,
            Wrap => self.prefs.wrap = false,
            Compact => self.ws.dense = false,
            Hide => self.ws.hide_counts = false,
            NavWidth => self.ws.nav_width = 252.,
            DetailWidth => self.ws.inspector_width = 316.,
            Arrows => self.ws.graph.style.arrows = false,
            Delay => self.ws.delay = None,
            Mute => self.ws.dnd = false,
        }
    }
    pub(super) fn reset_preferences(&mut self, ctx: &Context) {
        for &(k, _, _, _) in ALL {
            self.reset_setting(k);
        }
        self.prefs = Default::default();
        self.ws.keys = Default::default();
        self.ws.startup_layout = None;
        self.ws.navigation = Default::default();
        let copies = std::mem::take(&mut self.ws.appearance.copies);
        self.ws.appearance = Default::default();
        self.ws.appearance.copies = copies;
        self.ws.search_order = Default::default();
        self.platform.bookmarks_only = false;
        self.platform.theme = Default::default();
        theme::install(ctx);
        self.platform.refine = Default::default();
        self.reset_graph();
        self.frozen = false;
        self.send(Cmd::Freeze(false));
        ctx.set_zoom_factor(1.);
        ctx.style_mut(|s| s.interaction.tooltip_delay = 0.15);
        self.platform.notify(
            "Preferences reset. Layouts and personal data retained.",
            false,
        );
    }
    pub(super) fn individual_settings(
        &mut self,
        ui: &mut Ui,
        category: Option<usize>,
        query: &str,
        return_focus: Option<Id>,
    ) -> bool {
        let modified = category.is_none() && changed_only(query);
        let hold_id = ui.id().with("settings-slider-at-default");
        let held = ui
            .data_mut(|d| d.remove_temp::<Option<Setting>>(hold_id))
            .flatten();
        let rows: Vec<_> = ALL
            .iter()
            .copied()
            .filter(|&(k, c, title, help)| {
                if let Some(category) = category {
                    return category == c;
                }
                if modified && held != Some(k) && !self.changed_setting(k) {
                    return false;
                }
                let terms = format!("{} {title} {help} {k:?}", CATEGORIES[c].0).to_lowercase();
                query
                    .split_whitespace()
                    .all(|q| q.eq_ignore_ascii_case("@modified") || terms.contains(q))
            })
            .collect();
        if rows.is_empty() {
            return false;
        }
        let count_label;
        let heading = match category {
            Some(APPEARANCE) => "Interface",
            Some(READER) => "Reading preferences",
            Some(NAVIGATION) => "Panel layout",
            Some(GRAPH) => "Connections",
            Some(SEARCH) => "Search preferences",
            None if modified => {
                count_label = format!("Changed controls ({})", rows.len());
                count_label.as_str()
            }
            _ => "Matching settings",
        };
        ui_section_card(
            ui,
            heading,
            None,
            |_| {},
            |ui| {
                for (i, (k, c, title, help)) in rows.into_iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    ui.push_id(k, |ui| {
                        if category.is_none()
                            && ui_chip_button(ui, CATEGORIES[c].0, false).clicked()
                        {
                            self.category = c;
                            self.platform.filter.clear();
                        }
                        let mut reset = false;
                        ui_setting_row(
                            ui,
                            title,
                            help,
                            self.changed_setting(k),
                            &mut reset,
                            |ui| {
                                match k {
                                    Weight => {
                                        let options =
                                            [(0, "Original"), (1, "Semibold"), (2, "Bold")];
                                        if ui.available_width() < 255. {
                                            ui_select(
                                                ui,
                                                "weight",
                                                options[self.prefs.weight as usize].1,
                                                ui.available_width().min(200.),
                                                &mut self.prefs.weight,
                                                &options,
                                            );
                                        } else {
                                            ui_segmented(
                                                ui,
                                                "weight",
                                                &mut self.prefs.weight,
                                                &options,
                                            );
                                        }
                                        return;
                                    }
                                    Scale => ui_slider_f32(
                                        ui,
                                        self.ws.scale.get_or_insert(1.),
                                        0.75..=2.,
                                        "×",
                                    ),
                                    Motion => ui_toggle(ui, &mut self.ws.reduced_motion, ""),
                                    Spacing => ui_slider_i8(
                                        ui,
                                        &mut self.ws.appearance.spacing,
                                        -2..=6,
                                        " px",
                                    ),
                                    UiSize => ui_slider_i8(
                                        ui,
                                        &mut self.ws.appearance.font_size,
                                        -2..=6,
                                        " pt",
                                    ),
                                    Speed => {
                                        ui_slider_i8(ui, &mut self.ws.appearance.speed, -5..=8, "")
                                    }
                                    Startup => ui_toggle(ui, &mut self.ws.start_home, ""),
                                    Size => {
                                        ui_slider_f32(ui, &mut self.prefs.size, 10.0..=36., " pt")
                                    }
                                    Height => {
                                        ui_slider_f32(ui, &mut self.prefs.line, 1.0..=2., "×")
                                    }
                                    Paragraph => {
                                        ui_slider_f32(ui, &mut self.prefs.gap, 0.0..=40., " px")
                                    }
                                    Tracking => ui_slider_f32(
                                        ui,
                                        &mut self.prefs.tracking,
                                        -0.5..=2.,
                                        " px",
                                    ),
                                    Heading => ui_slider_f32(
                                        ui,
                                        &mut self.prefs.heading_scale,
                                        0.8..=1.5,
                                        "×",
                                    ),
                                    Full => ui_toggle(ui, &mut self.prefs.full, ""),
                                    Width => ui_slider_f32(
                                        ui,
                                        &mut self.prefs.width,
                                        400.0..=1600.,
                                        " px",
                                    ),
                                    Numbers => ui_toggle(ui, &mut self.prefs.numbers, ""),
                                    Wrap => ui_toggle(ui, &mut self.prefs.wrap, ""),
                                    Compact => ui_toggle(ui, &mut self.ws.dense, ""),
                                    Hide => ui_toggle(ui, &mut self.ws.hide_counts, ""),
                                    NavWidth => ui_slider_f32(
                                        ui,
                                        &mut self.ws.nav_width,
                                        226.0..=440.,
                                        " px",
                                    ),
                                    DetailWidth => ui_slider_f32(
                                        ui,
                                        &mut self.ws.inspector_width,
                                        268.0..=520.,
                                        " px",
                                    ),
                                    Arrows => ui_toggle(ui, &mut self.ws.graph.style.arrows, ""),
                                    Delay => ui_slider_f32(
                                        ui,
                                        self.ws.delay.get_or_insert(0.15),
                                        0.0..=1.5,
                                        " s",
                                    ),
                                    Mute => ui_toggle(ui, &mut self.ws.dnd, ""),
                                }
                                .on_hover_text(title);
                            },
                        );
                        if reset {
                            self.reset_setting(k);
                        }
                    });
                    if modified && !self.changed_setting(k) {
                        // Crossing the default while dragging must not remove the slider.
                        if ui.input(|i| i.pointer.any_down()) {
                            ui.data_mut(|d| d.insert_temp(hold_id, Some(k)));
                        } else {
                            if let Some(id) = return_focus {
                                ui.memory_mut(|m| m.request_focus(id));
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                    if k == Scale
                        && (ui.ctx().zoom_factor() - self.ws.scale.unwrap_or(1.)).abs() > 0.001
                    {
                        ui.ctx().set_zoom_factor(self.ws.scale.unwrap_or(1.));
                    }
                    if k == Delay {
                        ui.ctx().style_mut(|s| {
                            s.interaction.tooltip_delay = self.ws.delay.unwrap_or(0.15)
                        });
                    }
                }
            },
        );
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_categories_render_in_compact_and_desktop_shells() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        for width in [390., 1200.] {
            for (category, (title, _, _)) in CATEGORIES.iter().enumerate() {
                app.category = category;
                let output = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1200.))),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| app.settings(ui));
                    },
                );
                assert!(output.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()==*title && t.galley.job.sections[0].format.font_id.size>=18.)), "{title} at {width}");
            }
        }
    }
    #[test]
    fn individual_search_and_reset_retain_private_content() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.ws = Workspace::decode(include_bytes!("../../../tests/fixtures/schema1-split.json"))
            .unwrap();
        app.prefs.line = 1.9;
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                assert!(app.individual_settings(ui, None, "spacing paragraph", None));
                assert!(!app.individual_settings(ui, None, "not-a-setting", None));
            });
        });
        app.prefs.weight = 2;
        assert!(app.changed_setting(Weight));
        assert!(app.prefs.valid());
        app.reset_setting(Weight);
        assert_eq!(app.prefs.weight, 0);
        assert!(app.changed_setting(Height));
        app.reset_setting(Height);
        assert!(!app.changed_setting(Height));
        app.reset_preferences(&ctx);
        assert!(app.ws.layouts.contains_key("Original"));
        assert_eq!(app.ws.annotations["First.md"], "do not reset");
    }
    #[test]
    fn changed_only_is_a_whole_token_and_preserves_other_terms() {
        let mut q = String::from("Reader height");
        toggle_changed_only(&mut q);
        assert_eq!(q, "@modified Reader height");
        q.push_str("  @MODIFIED");
        toggle_changed_only(&mut q);
        assert_eq!(q, "Reader height");
        assert!(!changed_only("x@modified @modified:yes"));
        assert!(changed_only("reader\t@MODIFIED height"));
    }

    #[test]
    fn changed_only_results_update_after_reset_at_both_widths() {
        for width in [390., 1200.] {
            let ctx = Context::default();
            let mut app = App::new(Default::default(), &ctx);
            app.prefs.line = 1.9;
            app.ws.dnd = true;
            app.platform.filter = "reader @MODIFIED height".into();
            let render = |app: &mut App| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 900.))),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| app.settings(ui));
                    },
                )
            };
            let contains = |out: &FullOutput, text: &str| {
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains(text)))
            };
            let out = render(&mut app);
            assert!(contains(&out, "Changed controls (1)"));
            assert!(contains(&out, "Line height"));
            assert!(!contains(&out, "Do not disturb"));
            app.reset_setting(Height);
            assert!(contains(&render(&mut app), "No changed controls match"));
            assert!(app.ws.dnd);
            app.platform.filter = "@modified".into();
            assert!(contains(&render(&mut app), "Do not disturb"));
        }
    }
}
