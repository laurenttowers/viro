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
    Status,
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
        Status,
        NAVIGATION,
        "Hide index status",
        "Hide the live watcher indicator",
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
            Status => self.ws.navigation.hide_status,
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
            Status => self.ws.navigation.hide_status = false,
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
    ) -> bool {
        let mut found = false;
        for &(k, c, title, help) in ALL {
            let show = if let Some(category) = category {
                category == c
            } else {
                let terms = format!("{} {title} {help} {k:?}", CATEGORIES[c].0).to_lowercase();
                query.split_whitespace().all(|q| terms.contains(q))
            };
            if !show {
                continue;
            }
            found = true;
            ui.push_id(k, |ui| {
                let changed = self.changed_setting(k);
                ui.horizontal_wrapped(|ui| {
                    if category.is_none()
                        && ui
                            .small_button(CATEGORIES[c].0)
                            .on_hover_text("Open category")
                            .clicked()
                    {
                        self.category = c;
                        self.platform.filter.clear();
                    }
                    let text = RichText::new(title).color(tokens().text);
                    let label = if category.is_some() && ui.available_width() > 410. {
                        ui.allocate_ui_with_layout(
                            vec2(184., CONTROL),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_min_width(184.);
                                ui.add(Label::new(text).wrap())
                            },
                        )
                        .inner
                    } else {
                        ui.label(text)
                    }
                    .on_hover_text(help);
                    match k {
                        Scale => {
                            ui.add(Slider::new(self.ws.scale.get_or_insert(1.), 0.75..=2.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Motion => {
                            ui.checkbox(&mut self.ws.reduced_motion, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Spacing => {
                            ui.add(Slider::new(&mut self.ws.appearance.spacing, -2..=6))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        UiSize => {
                            ui.add(Slider::new(&mut self.ws.appearance.font_size, -2..=6))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Speed => {
                            ui.add(Slider::new(&mut self.ws.appearance.speed, -5..=8))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Startup => {
                            ui.checkbox(&mut self.ws.start_home, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Size => {
                            ui.add(Slider::new(&mut self.prefs.size, 10.0..=36.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Height => {
                            ui.add(Slider::new(&mut self.prefs.line, 1.0..=2.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Paragraph => {
                            ui.add(Slider::new(&mut self.prefs.gap, 0.0..=40.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Tracking => {
                            ui.add(Slider::new(&mut self.prefs.tracking, -0.5..=2.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Weight => {
                            ui.selectable_value(&mut self.prefs.weight, 0, "Original");
                            ui.selectable_value(&mut self.prefs.weight, 1, "Semibold");
                            ui.selectable_value(&mut self.prefs.weight, 2, "Bold");
                        }
                        Heading => {
                            ui.add(Slider::new(&mut self.prefs.heading_scale, 0.8..=1.5))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Full => {
                            ui.checkbox(&mut self.prefs.full, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Width => {
                            ui.add(Slider::new(&mut self.prefs.width, 400.0..=1600.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Numbers => {
                            ui.checkbox(&mut self.prefs.numbers, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Wrap => {
                            ui.checkbox(&mut self.prefs.wrap, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Compact => {
                            ui.checkbox(&mut self.ws.dense, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Hide => {
                            ui.checkbox(&mut self.ws.hide_counts, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        NavWidth => {
                            ui.add(Slider::new(&mut self.ws.nav_width, 226.0..=440.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        DetailWidth => {
                            ui.add(Slider::new(&mut self.ws.inspector_width, 268.0..=520.))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Status => {
                            ui.checkbox(&mut self.ws.navigation.hide_status, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Arrows => {
                            ui.checkbox(&mut self.ws.graph.style.arrows, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Delay => {
                            ui.add(Slider::new(self.ws.delay.get_or_insert(0.15), 0.0..=1.5))
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                        Mute => {
                            ui.checkbox(&mut self.ws.dnd, "Enabled")
                                .labelled_by(label.id)
                                .on_hover_text(help);
                        }
                    }
                    if changed
                        && ui
                            .small_button("Reset")
                            .on_hover_text("Modified · restore this default")
                            .clicked()
                    {
                        self.reset_setting(k)
                    }
                });
                if category.is_none() {
                    ui.weak(help);
                }
            });
            if k == Scale && (ui.ctx().zoom_factor() - self.ws.scale.unwrap_or(1.)).abs() > 0.001 {
                ui.ctx().set_zoom_factor(self.ws.scale.unwrap_or(1.));
            }
            if k == Delay {
                ui.ctx()
                    .style_mut(|s| s.interaction.tooltip_delay = self.ws.delay.unwrap_or(0.15));
            }
        }
        found
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn individual_search_and_reset_retain_private_content() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        app.ws = Workspace::decode(include_bytes!("../../../tests/fixtures/schema1-split.json"))
            .unwrap();
        app.prefs.line = 1.9;
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                assert!(app.individual_settings(ui, None, "spacing paragraph"));
                assert!(!app.individual_settings(ui, None, "not-a-setting"));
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
}
