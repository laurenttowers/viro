//! Layout-owned themes. Only the resolved paint values are scoped to the rendering thread.
mod assets;
use super::{search, App};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tokens {
    pub window: Color32,
    pub sidebar: Color32,
    pub bg: Color32,
    pub panel: Color32,
    pub elevated: Color32,
    pub input: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub pressed: Color32,
    pub subtle: Color32,
    pub border: Color32,
    pub strong: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub lavender: Color32,
    pub purple_bg: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub info: Color32,
    pub radius: u8,
    pub font_delta: i8,
    pub motion_style: MotionStyle,
    pub motion_scale_x100: u16,
    pub motion_transitions: bool,
    pub motion_hover_glow: bool,
}
const MIDNIGHT: Tokens = Tokens {
    window: rgb(0x09090b),
    sidebar: rgb(0x0e0e11),
    bg: rgb(0x101014),
    panel: rgb(0x141418),
    elevated: rgb(0x19191f),
    input: rgb(0x1c1c23),
    hover: rgb(0x23232c),
    selected: rgb(0x2c2240),
    pressed: rgb(0x3a2c54),
    subtle: rgb(0x1a1a20),
    border: rgb(0x222229),
    strong: rgb(0x30303b),
    text: rgb(0xf4f4f5),
    secondary: rgb(0xb4b4bd),
    muted: rgb(0x8e8e9b),
    accent: rgb(0xb69afa),
    lavender: rgb(0xc2a8ff),
    purple_bg: rgb(0x211a32),
    success: rgb(0x45d6a0),
    warning: rgb(0xf5b454),
    error: rgb(0xf26785),
    info: rgb(0x69a8ff),
    radius: 6,
    font_delta: 0,
    motion_style: MotionStyle::Crisp,
    motion_scale_x100: 100,
    motion_transitions: true,
    motion_hover_glow: true,
};
thread_local! {static PAINT:Cell<Tokens> = const {Cell::new(MIDNIGHT)};}
pub(super) fn tokens() -> Tokens {
    PAINT.get()
}
pub(super) struct Scope(Tokens);
pub(super) fn scope(p: Tokens) -> Scope {
    Scope(PAINT.replace(p))
}
impl Drop for Scope {
    fn drop(&mut self) {
        PAINT.set(self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
struct Hex([u8; 3]);
impl TryFrom<String> for Hex {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        let raw = s
            .strip_prefix('#')
            .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("expected #RRGGBB")?;
        let [_, r, g, b] = u32::from_str_radix(raw, 16)
            .map_err(|_| "invalid RGB")?
            .to_be_bytes();
        Ok(Self([r, g, b]))
    }
}
impl From<Hex> for String {
    fn from(Hex([r, g, b]): Hex) -> Self {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}
impl Hex {
    fn color(self) -> Color32 {
        Color32::from_rgb(self.0[0], self.0[1], self.0[2])
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    background: Hex,
    sidebar: Hex,
    surface: Hex,
    text: Hex,
    muted: Hex,
    accent: Hex,
    border: Hex,
    #[serde(default)]
    selection: Option<Hex>,
    #[serde(default)]
    hover: Option<Hex>,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Density {
    Compact,
    Comfortable,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    #[serde(default, skip_serializing_if = "MotionProfile::is_default")]
    motion: MotionProfile,
    corner_radius: u8,
    density: Density,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Theme {
    schema_version: u8,
    name: String,
    author: String,
    colors: Colors,
    layout: Layout,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum MotionStyle {
    Off,
    Subtle,
    #[default]
    Crisp,
    Fluid,
    Snappy,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct MotionProfile {
    pub style: MotionStyle,
    pub scale: f32,
    pub transitions: bool,
    pub hover_glow: bool,
}
impl MotionProfile {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
impl Default for MotionProfile {
    fn default() -> Self {
        Self {
            style: MotionStyle::Crisp,
            scale: 1.,
            transitions: true,
            hover_glow: true,
        }
    }
}

const PRESETS: [(&str, [u32; 7]); 10] = [
    (
        "Viro Midnight",
        [
            0x09090b, 0x0e0e11, 0x19191f, 0xf4f4f5, 0x8e8e9b, 0xb69afa, 0x222229,
        ],
    ),
    (
        "Graphite",
        [
            0x171819, 0x1e2022, 0x25282b, 0xf0f2f4, 0xa6b1b9, 0xc8dcf5, 0x40454a,
        ],
    ),
    (
        "Moonlight",
        [
            0x080f20, 0x101a30, 0x182640, 0xebf6ff, 0xa2b5d2, 0x83ddff, 0x304566,
        ],
    ),
    (
        "Forest",
        [
            0x0c1512, 0x101e19, 0x192b24, 0xeff9ed, 0xa1b9a6, 0xa6deaa, 0x324e40,
        ],
    ),
    (
        "Ember",
        [
            0x171313, 0x201b19, 0x2e2420, 0xfff4e9, 0xc1a99d, 0xffae75, 0x4d3931,
        ],
    ),
    (
        "Paper",
        [
            0xf7f6f2, 0xecebe7, 0xfffefa, 0x171619, 0x65636a, 0x6346b4, 0xc9c8c5,
        ],
    ),
    (
        "Amethyst",
        [
            0x130d1d, 0x1c142b, 0x291e3a, 0xf7eefe, 0xb7a5cb, 0xd6a6ff, 0x47365e,
        ],
    ),
    (
        "Monochrome",
        [
            0x111111, 0x181818, 0x222222, 0xfdfdfd, 0xbababa, 0xffffff, 0x424242,
        ],
    ),
    (
        "OLED",
        [0, 0, 0x090909, 0xf5f5f5, 0xaaaaaf, 0xc4a5ff, 0x27272b],
    ),
    (
        "High Contrast",
        [0, 0, 0, 0xffffff, 0xffffff, 0xffed40, 0xffffff],
    ),
];
impl Default for Theme {
    fn default() -> Self {
        Self::preset(0)
    }
}
fn light(c: Color32) -> f32 {
    let [r, g, b, _] = c.to_array().map(|v| {
        let x = f32::from(v) / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
pub(super) fn primary_fill(t: Tokens) -> Color32 {
    let [r, g, b, _] = t.accent.to_array();
    let min = r.min(g).min(b);
    let range = r.max(g).max(b) - min;
    if range < 24
        || (t.text == Color32::WHITE && t.muted == Color32::WHITE)
        || light(t.bg) >= 0.45
        || light(t.accent) <= 0.30
    {
        return t.accent;
    }
    if t.accent == MIDNIGHT.accent {
        return rgb(0x6f52e8);
    }
    // Expand chroma while preserving hue, leaving headroom for the hover tint.
    let [r, g, b] =
        [r, g, b].map(|v| (60. + 172. * f32::from(v - min) / f32::from(range)).round() as u8);
    let mut fill = Color32::from_rgb(r, g, b);
    while light(fill.lerp_to_gamma(t.lavender, 0.1)) > 0.175 {
        fill = fill.lerp_to_gamma(Color32::BLACK, 0.08);
    }
    fill
}

fn contrast_border(
    base: Color32,
    target: Color32,
    surfaces: &[Color32],
    min_ratio: f32,
) -> Color32 {
    let ok = |c: Color32| surfaces.iter().all(|&bg| ratio(c, bg) >= min_ratio);
    if ok(base) {
        return base;
    }
    if !ok(target) {
        return target;
    }
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..10 {
        let mid = 0.5 * (lo + hi);
        if ok(base.lerp_to_gamma(target, mid)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    base.lerp_to_gamma(target, hi)
}

/// Operable input and control border meeting >= 3:1 contrast against panel,
/// elevated, and input backgrounds without over-darkening decorative dividers.
pub(super) fn control_border(t: Tokens) -> Color32 {
    let surfaces = [t.panel, t.elevated, t.input];
    let candidate = contrast_border(t.strong, t.muted, &surfaces, 3.);
    if surfaces.iter().all(|&bg| ratio(candidate, bg) >= 3.) {
        return candidate;
    }
    let candidate = contrast_border(t.muted, t.secondary, &surfaces, 3.);
    if surfaces.iter().all(|&bg| ratio(candidate, bg) >= 3.) {
        return candidate;
    }
    contrast_border(t.secondary, t.text, &surfaces, 3.)
}
/// Paint contract for inset fields: focus changes width as well as color.
pub(super) fn field_edge(t: Tokens, over: f32, open: bool, focused: bool) -> Stroke {
    let ink = if focused || open {
        t.accent
    } else {
        control_border(t).lerp_to_gamma(t.secondary, 0.35 * over.clamp(0., 1.))
    };
    let edge = if ratio(ink, t.input) >= 3. {
        ink
    } else {
        contrast_border(ink, on_accent(t.input), &[t.input], 3.)
    };
    Stroke::new(if focused { 2_f32 } else { 1_f32 }, edge)
}

pub(super) fn switch_edge(t: Tokens) -> Color32 {
    control_border(t)
}

pub(super) fn active_rim(t: Tokens, dark: bool) -> Stroke {
    if t.text == Color32::WHITE && t.muted == Color32::WHITE {
        Stroke::new(1.5_f32, t.accent)
    } else {
        Stroke::new(
            1_f32,
            if dark {
                Color32::from_white_alpha(20)
            } else {
                t.border
            },
        )
    }
}

pub(super) fn on_accent(c: Color32) -> Color32 {
    if ratio(c, Color32::WHITE) > ratio(c, Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}
fn ratio(a: Color32, b: Color32) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn same_palette(a: Tokens, b: Tokens) -> bool {
    a.window == b.window
        && a.sidebar == b.sidebar
        && a.bg == b.bg
        && a.panel == b.panel
        && a.elevated == b.elevated
        && a.text == b.text
        && a.muted == b.muted
        && a.accent == b.accent
        && a.border == b.border
}

impl Theme {
    fn preset(i: usize) -> Self {
        let (name, values) = PRESETS[i];
        let [background, sidebar, surface, text, muted, accent, border] = values.map(|x| {
            let [_, r, g, b] = x.to_be_bytes();
            Hex([r, g, b])
        });
        Self {
            schema_version: 1,
            name: name.into(),
            author: "Viro".into(),
            colors: Colors {
                background,
                sidebar,
                surface,
                text,
                muted,
                accent,
                border,
                selection: None,
                hover: None,
            },
            layout: Layout {
                corner_radius: 6,
                motion: MotionProfile::default(),
                density: Density::Comfortable,
            },
        }
    }
    pub(super) fn valid(&self) -> bool {
        self.schema_version == 1
            && self.layout.corner_radius <= 24
            && self.layout.motion.scale.is_finite()
            && (0.5..=2.).contains(&self.layout.motion.scale)
            && [&self.name, &self.author]
                .iter()
                .all(|v| !v.trim().is_empty() && v.len() <= 96 && !v.contains(char::is_control))
    }
    fn resolve(&self) -> Tokens {
        let c = &self.colors;
        let m = self.layout.motion;
        let base = Tokens {
            radius: self.layout.corner_radius,
            motion_style: m.style,
            motion_scale_x100: (100. * m.scale).round() as u16,
            motion_transitions: m.transitions,
            motion_hover_glow: m.hover_glow,
            ..MIDNIGHT
        };
        // Keep schema 1 Midnight snapshots in sync with the built-in palette.
        // Explicit state colors still win, including in saved layouts.
        let layers = (c.surface.color(), c.muted.color(), c.border.color());
        if (layers == (MIDNIGHT.elevated, MIDNIGHT.muted, MIDNIGHT.border)
            || layers == (rgb(0x1a1a20), rgb(0x8e8e9b), rgb(0x28282f))
            || layers == (rgb(0x19191c), rgb(0x9999a6), rgb(0x29292e)))
            && c.background.color() == MIDNIGHT.window
            && c.sidebar.color() == MIDNIGHT.sidebar
            && c.text.color() == MIDNIGHT.text
            && c.accent.color() == MIDNIGHT.accent
        {
            return Tokens {
                hover: c.hover.map_or(MIDNIGHT.hover, Hex::color),
                selected: c.selection.map_or(MIDNIGHT.selected, Hex::color),
                ..base
            };
        }
        let bg = c.background.color();
        let text = c.text.color();
        // High Contrast uses black for both the window and the surface.
        let panel = if c.surface.color() == bg && light(bg) < 0.45 {
            bg.lerp_to_gamma(text, 0.05)
        } else {
            c.surface.color()
        };
        let accent = c.accent.color();
        let mix = |a: Color32, b, t| a.lerp_to_gamma(b, t);
        let mut p = Tokens {
            window: bg,
            bg: if bg == Color32::BLACK && c.surface.color() != bg {
                bg
            } else {
                mix(bg, panel, 0.30)
            },
            sidebar: c.sidebar.color(),
            panel,
            elevated: if light(bg) > 0.45 {
                Color32::WHITE
            } else {
                mix(panel, text, 0.04)
            },
            input: mix(panel, text, 0.035),
            hover: c.hover.map_or_else(|| mix(panel, text, 0.07), Hex::color),
            selected: c
                .selection
                .map_or_else(|| mix(panel, accent, 0.18), Hex::color),
            pressed: mix(panel, accent, 0.25),
            subtle: mix(bg, c.border.color(), 0.64),
            border: c.border.color(),
            strong: mix(c.border.color(), text, 0.16),
            text,
            secondary: mix(c.muted.color(), text, 0.44),
            muted: c.muted.color(),
            accent,
            lavender: accent,
            purple_bg: mix(bg, accent, 0.14),
            ..base
        };
        if light(bg) > 0.45 {
            p.warning = rgb(0x8b4900);
            p.error = rgb(0xae1835);
            p.info = rgb(0x155399);
            p.success = rgb(0x126441);
        }
        p
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Appearance {
    assets: assets::Assets,
    provider: Option<String>,
    pub theme: Theme,
    pub follow: bool,
    pub copies: Vec<Theme>,
    pub spacing: i8,
    pub speed: i8,
    pub font_size: i8,
}
impl Appearance {
    pub fn clear_faces(&mut self) {
        self.assets.faces = Default::default();
    }
    pub fn reset_theme(&mut self) {
        self.theme = Default::default();
        self.provider = None;
        self.follow = false;
        self.assets.schedule = false;
    }
    pub(super) fn valid(&self) -> bool {
        self.assets.valid()
            && self.theme.valid()
            && self.copies.len() <= 32
            && self.copies.iter().all(Theme::valid)
            && (-2..=6).contains(&self.spacing)
            && (-5..=8).contains(&self.speed)
            && (-2..=6).contains(&self.font_size)
    }
    pub(super) fn compact(&self) -> bool {
        self.theme.layout.density == Density::Compact
    }
}
type FontJob = search::Job<Option<(FontDefinitions, bool)>>;
// These two Windows faces exceed 25 MiB together before rasterization.
// Discover their use off the typing path and load each at most once per theme.
#[derive(Clone, Copy, Default, PartialEq)]
struct Coverage {
    emoji: bool,
    cjk: bool,
}
impl Coverage {
    fn observe(&mut self, text: &str) {
        if text.is_ascii() || self.emoji && self.cjk {
            return;
        }
        for ch in text.chars() {
            match ch as u32 {
                0x1f000..=0x1faff | 0xfe0f => self.emoji = true,
                0x3000..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff => self.cjk = true,
                _ => {}
            }
        }
    }
    fn install(self, fonts: &mut FontDefinitions) {
        let dir = std::path::PathBuf::from(
            std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into()),
        )
        .join("Fonts");
        for (requested, name) in [(self.emoji, "seguiemj"), (self.cjk, "malgun")] {
            if requested {
                if let Ok(bytes) = std::fs::read(dir.join(format!("{name}.ttf"))) {
                    fonts
                        .font_data
                        .insert(name.into(), FontData::from_owned(bytes).into());
                    for family in fonts.families.values_mut() {
                        family.push(name.into());
                    }
                }
            }
        }
    }
}
#[derive(Default)]
pub(super) struct ThemeState {
    coverage: Coverage,
    scan: Option<search::Job<Coverage>>,
    loaded: assets::Loaded,
    pending_fonts: Option<FontJob>,
    last: Option<(Tokens, bool, i8, i8, i8, bool)>,
    hex: Option<(usize, String)>,
}
impl ThemeState {
    pub(super) fn observe_graph(&mut self, graph: &std::sync::Arc<crate::graph::Graph>) {
        let graph = graph.clone();
        self.scan = Some(search::Job::new(move |cancel| {
            let mut needed = Coverage::default();
            for n in &graph.nodes {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) || needed.emoji && needed.cjk {
                    break;
                }
                needed.observe(&n.path);
                needed.observe(&n.info.source);
            }
            needed
        }));
    }
    fn observe_input(&mut self, ctx: &Context) -> Coverage {
        let mut needed = self.coverage;
        if let Some(extra) = self.scan.as_ref().and_then(|job| job.poll(ctx)) {
            self.scan = None;
            needed.cjk |= extra.cjk;
            needed.emoji |= extra.emoji;
        }
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    Event::Text(s)
                    | Event::Paste(s)
                    | Event::Ime(ImeEvent::Commit(s) | ImeEvent::Preedit(s)) => needed.observe(s),
                    _ => {}
                }
            }
        });
        needed
    }
}
impl App {
    pub(super) fn base_theme(&self, ctx: &Context) -> Tokens {
        let a = &self.ws.layout.appearance;
        let scheduled = if a.assets.schedule {
            let hour = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                / 3600
                % 24) as u8;
            a.assets.light(hour)
        } else {
            a.follow && ctx.system_theme() == Some(eframe::egui::Theme::Light)
        };
        if scheduled {
            Theme::preset(5).resolve()
        } else {
            self.platform
                .host
                .packages(&self.ws.extensions)
                .find(|m| Some(&m.id) == a.provider.as_ref())
                .and_then(|m| m.theme.as_ref())
                .unwrap_or(&a.theme)
                .resolve()
        }
    }
    pub(super) fn apply_appearance(&mut self, ctx: &Context) -> Scope {
        let a = &self.ws.layout.appearance;
        let needed = self.platform.theme.observe_input(ctx);
        if self.platform.theme.loaded.faces != a.assets.faces
            || self.platform.theme.coverage != needed
        {
            self.platform.theme.coverage = needed;
            self.platform.theme.loaded.faces.clone_from(&a.assets.faces);
            let root = self.root.clone();
            let faces = a.assets.faces.clone();
            self.platform.theme.pending_fonts = Some(search::Job::new(move |cancel| {
                let mut fonts = base_fonts();
                needed.install(&mut fonts);
                let valid = assets::custom_fonts(&mut fonts, &root, &faces, cancel);
                Some((fonts, valid))
            }));
        }
        if let Some(result) = self
            .platform
            .theme
            .pending_fonts
            .as_ref()
            .and_then(|job| job.poll(ctx))
        {
            self.platform.theme.pending_fonts = None;
            let (fonts, valid) = result.unwrap_or_else(|| (base_fonts(), false));
            ctx.set_fonts(fonts);
            if !valid {
                self.platform
                    .notify("Selected font unavailable. Default fallback applied.", true)
            }
            ctx.request_discard("font selection changed");
            self.platform.theme.last = None;
        }
        let p = self.base_theme(ctx);
        let mut p = self.plugin_theme(p);
        p.font_delta = a.font_size;
        let scope = scope(p);
        let signature = (
            p,
            a.compact(),
            a.spacing,
            a.speed,
            a.font_size,
            self.ws.reduced_motion,
        );
        if self.platform.theme.last != Some(signature) {
            self.platform.theme.last = Some(signature);
            style(
                ctx,
                a,
                self.ws.reduced_motion,
                self.ws.delay.unwrap_or(0.15),
            );
            self.reader.invalidate_style(ctx);
            self.aux.invalidate_style(ctx);
            self.platform.readers = Default::default();
        }
        scope
    }
    pub(super) fn themes(&mut self, ui: &mut Ui) {
        use super::components::*;
        use MotionStyle::*;
        let a = &mut self.ws.layout.appearance;
        ui_section_card(
            ui,
            "Theme Presets",
            None,
            |_| {},
            |ui| {
                let available = ui.available_width().max(1.);
                let columns = preset_columns(available);
                let width = ((available + SPACE_SM) / columns as f32 - SPACE_SM).max(1.);
                ui.spacing_mut().item_spacing = Vec2::splat(SPACE_SM);
                for start in (0..PRESETS.len()).step_by(columns) {
                    ui.horizontal(|ui| {
                        for i in start..(start + columns).min(PRESETS.len()) {
                            let mut preset = Theme::preset(i);
                            preset.layout.motion = a.theme.layout.motion;
                            if preset_swatch(
                                ui,
                                width,
                                &preset,
                                a.provider.is_none()
                                    && same_palette(a.theme.resolve(), preset.resolve()),
                            )
                            .clicked()
                            {
                                a.theme = preset;
                                a.provider = None;
                                a.follow = false;
                                a.assets.schedule = false;
                                self.platform.theme.hex = None;
                            }
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    for m in self
                        .platform
                        .host
                        .packages(&self.ws.extensions)
                        .filter(|m| m.theme.is_some())
                    {
                        if ui_chip_button(
                            ui,
                            &format!("Provider · {}", m.name),
                            a.provider.as_ref() == Some(&m.id),
                        )
                        .clicked()
                        {
                            a.provider = Some(m.id.clone());
                            a.follow = false;
                            a.assets.schedule = false;
                        }
                    }
                    if a.provider.is_some()
                        && ui_button(ui, "Use editable theme", ButtonVariant::Secondary).clicked()
                    {
                        a.provider = None;
                    }
                });
                if !a.copies.is_empty() {
                    let mut remove = None;
                    ui.horizontal_wrapped(|ui| {
                        for (i, copy) in a.copies.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = SPACE_XS;
                                if ui_chip_button(
                                    ui,
                                    &copy.name,
                                    a.theme == *copy && a.provider.is_none(),
                                )
                                .clicked()
                                {
                                    a.theme = copy.clone();
                                    a.follow = false;
                                    a.assets.schedule = false;
                                    a.provider = None;
                                    self.platform.theme.hex = None
                                }
                                if icon_button(
                                    ui,
                                    Icon::Close,
                                    &format!("Remove saved copy · {}", copy.name),
                                )
                                .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                        }
                    });
                    if let Some(i) = remove {
                        a.copies.remove(i);
                    }
                }
            },
        );
        ui_section_card(
            ui,
            "Shape & Motion",
            None,
            |_| {},
            |ui| {
                let layout = &mut a.theme.layout;
                let defaults = Theme::default().layout;
                theme_row(
                    ui,
                    "Corner radius",
                    "0 px for sharp corners. Higher values scale squircle curvature.",
                    &mut layout.corner_radius,
                    defaults.corner_radius,
                    |ui, v| {
                        ui_slider_u8(ui, v, 0..=24, " px");
                    },
                );
                divider(ui);
                theme_row(
                    ui,
                    "Density",
                    "",
                    &mut layout.density,
                    defaults.density,
                    |ui, v| {
                        ui_segmented(
                            ui,
                            "density",
                            v,
                            &[
                                (Density::Comfortable, "Comfortable"),
                                (Density::Compact, "Compact"),
                            ],
                        );
                    },
                );
                divider(ui);
                if self.ws.reduced_motion {
                    caption(ui, "Paused while Reduce motion is enabled");
                }
                ui.add_enabled_ui(!self.ws.reduced_motion, |ui| {
                    let motion = &mut layout.motion;
                    let styles = [
                        (Off, "Off"),
                        (Subtle, "Subtle"),
                        (Crisp, "Crisp"),
                        (Fluid, "Fluid"),
                        (Snappy, "Snappy"),
                    ];
                    theme_row(
                        ui,
                        "Animation style",
                        "",
                        &mut motion.style,
                        defaults.motion.style,
                        |ui, v| {
                            if ui.available_width() >= 380. {
                                ui_segmented(ui, "motion", v, &styles);
                            } else {
                                ui_select(
                                    ui,
                                    "motion",
                                    &format!("{v:?}"),
                                    ui.available_width().min(240.),
                                    v,
                                    &styles,
                                );
                            }
                        },
                    );
                    divider(ui);
                    theme_row(
                        ui,
                        "Theme motion speed",
                        "",
                        &mut motion.scale,
                        defaults.motion.scale,
                        |ui, v| {
                            ui_slider_f32(ui, v, 0.5..=2., "\u{d7}");
                        },
                    );
                    divider(ui);
                    theme_row(
                        ui,
                        "Page & modal transitions",
                        "",
                        &mut motion.transitions,
                        defaults.motion.transitions,
                        |ui, v| {
                            ui_toggle(ui, v, "");
                        },
                    );
                    divider(ui);
                    theme_row(
                        ui,
                        "Interactive hover glow",
                        "",
                        &mut motion.hover_glow,
                        defaults.motion.hover_glow,
                        |ui, v| {
                            ui_toggle(ui, v, "");
                        },
                    );
                });
            },
        );
        let shown = tokens();
        let contrast = [shown.bg, shown.sidebar, shown.panel, shown.selected]
            .into_iter()
            .flat_map(|fill| [shown.text, shown.muted, shown.secondary].map(|ink| ratio(ink, fill)))
            .fold(ratio(shown.accent, shown.bg), f32::min);

        let status = if contrast < 4.5 { "Low" } else { "AA" };
        let compact = ui.available_width() < 440.;
        let indicator = |ui: &mut Ui| {
            badge(
                ui,
                &format!("Contrast {contrast:.1}:1 · {status}"),
                if contrast < 4.5 {
                    shown.warning
                } else {
                    shown.lavender
                },
            )
        };
        ui_section_card(
            ui,
            "Color Palette & Contrast",
            None,
            |ui| {
                if !compact {
                    indicator(ui);
                }
            },
            |ui| {
                if compact {
                    indicator(ui);
                }
                let name = a.theme.name.clone();
                let mut actions = |ui: &mut Ui| {
                    if ui_button_enabled(
                        ui,
                        a.copies.len() < 32,
                        "Save copy",
                        ButtonVariant::Secondary,
                    )
                    .clicked()
                    {
                        let mut copy = a.theme.clone();
                        let mut index = 1;
                        while a.copies.iter().any(|t| t.name == format!("Custom {index}")) {
                            index += 1;
                        }
                        copy.name = format!("Custom {index}");
                        copy.author = "Local".into();
                        a.copies.push(copy.clone());
                        a.theme = copy;
                        a.follow = false;
                        a.assets.schedule = false;
                        a.provider = None;
                        self.platform.theme.hex = None;
                    }
                    if ui_button(ui, "Import JSON…", ButtonVariant::Ghost).clicked() {
                        if let Some(file) = rfd::FileDialog::new()
                            .add_filter("Theme", &["json"])
                            .pick_file()
                        {
                            match super::platform::read_json::<Theme>(&file, 16384) {
                                Ok(theme) if theme.valid() => {
                                    a.theme = theme;
                                    a.follow = false;
                                    a.assets.schedule = false;
                                    a.provider = None;
                                    self.platform.theme.hex = None;
                                }
                                _ => self.platform.notify(
                                    "Invalid theme. Check version, colors and layout.",
                                    true,
                                ),
                            }
                        }
                    }
                    if ui_button(ui, "Export JSON", ButtonVariant::Ghost).clicked() {
                        self.platform.export(&self.root, "theme", &a.theme)
                    }
                };
                if compact {
                    ui.strong(&name);
                    ui.horizontal_wrapped(actions);
                } else {
                    ui.horizontal(|ui| {
                        ui.with_layout(eframe::egui::Layout::right_to_left(Align::Center), |ui| {
                            actions(ui);
                            ui.with_layout(
                                eframe::egui::Layout::left_to_right(Align::Center),
                                |ui| ui.add(Label::new(RichText::new(&name).strong()).truncate()),
                            );
                        })
                    });
                }

                let mut p = a.theme.resolve();
                p.font_delta = a.font_size;
                if p != shown {
                    ui.weak(
                        "A theme override is active. Editing a color returns to the palette below.",
                    );
                }
                let columns = if ui.available_width() >= 510. { 2 } else { 1 };
                let cell = (ui.available_width()
                    - ui.spacing().item_spacing.x * (columns - 1) as f32)
                    / columns as f32;
                Grid::new(ui.id().with("palette"))
                    .num_columns(columns)
                    .show(ui, |ui| {
                        let c = &mut a.theme.colors;
                        let mut hover =
                            c.hover
                                .unwrap_or(Hex([p.hover.r(), p.hover.g(), p.hover.b()]));
                        let mut selection = c.selection.unwrap_or(Hex([
                            p.selected.r(),
                            p.selected.g(),
                            p.selected.b(),
                        ]));
                        let old = (hover, selection);
                        for (i, (name, value)) in [
                            ("Background", &mut c.background),
                            ("Sidebar", &mut c.sidebar),
                            ("Surface", &mut c.surface),
                            ("Text", &mut c.text),
                            ("Muted", &mut c.muted),
                            ("Accent", &mut c.accent),
                            ("Border", &mut c.border),
                            ("Hover", &mut hover),
                            ("Selection", &mut selection),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            ui.push_id(name, |ui| {
                                ui.horizontal(|ui| {
                                    ui.set_min_width(cell);
                                    let label = ui
                                        .allocate_ui_with_layout(
                                            vec2(92., CONTROL),
                                            eframe::egui::Layout::left_to_right(Align::Center),
                                            |ui| {
                                                ui.set_min_width(92.);
                                                ui.label(name)
                                            },
                                        )
                                        .inner;
                                    if ui_color_swatch(ui, &mut value.0) {
                                        self.platform.theme.hex = None;
                                        a.follow = false;
                                        a.assets.schedule = false;
                                        a.provider = None;
                                    }
                                    let edit = &mut self.platform.theme.hex;
                                    let mut buf = edit
                                        .as_ref()
                                        .filter(|e| e.0 == i)
                                        .map_or_else(|| String::from(*value), |e| e.1.clone());
                                    let r = ui_text_input(ui, &mut buf, "#RRGGBB", Some(92.))
                                        .labelled_by(label.id);
                                    if r.changed() {
                                        buf.truncate(
                                            buf.char_indices().nth(7).map_or(buf.len(), |(i, _)| i),
                                        );
                                        if let Ok(color) = Hex::try_from(buf.clone()) {
                                            *value = color;
                                            a.follow = false;
                                            a.assets.schedule = false;
                                            a.provider = None;
                                        }
                                        *edit = Some((i, buf));
                                    }
                                    if r.lost_focus() && edit.as_ref().is_some_and(|e| e.0 == i) {
                                        *edit = None;
                                    }
                                });
                            });
                            if (i + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                        if hover != old.0 {
                            c.hover = Some(hover)
                        }
                        if selection != old.1 {
                            c.selection = Some(selection)
                        }
                    });
            },
        );
        self.backdrop_settings(ui);
    }
}

fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1_f32, tokens().subtle),
    );
}
fn theme_row<T: PartialEq>(
    ui: &mut Ui,
    title: &str,
    help: &str,
    value: &mut T,
    default: T,
    control: impl FnOnce(&mut Ui, &mut T),
) {
    let mut reset = false;
    super::components::ui_setting_row(ui, title, help, *value != default, &mut reset, |ui| {
        control(ui, value)
    });
    if reset {
        *value = default;
    }
}
fn preset_columns(width: f32) -> usize {
    const MIN_CARD: f32 = 142.;
    let columns = ((width + SPACE_SM) / (MIN_CARD + SPACE_SM)).floor() as usize;
    columns.clamp(1, 4)
}

fn preset_swatch(ui: &mut Ui, width: f32, preset: &Theme, active: bool) -> Response {
    use super::squircle::*;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 104.), Sense::click());
    let current = tokens();
    let preview = preset.resolve();
    let over = ink(
        ui,
        response.id.with("preview-hover"),
        response.hovered(),
        HOVER_TIME,
    );
    let focus_edge =
        if ratio(current.accent, current.panel) >= 3. && ratio(current.accent, current.bg) >= 3. {
            current.accent
        } else {
            control_border(current)
        };
    let outline = if response.has_focus() {
        Stroke::new(2.0_f32, focus_edge)
    } else {
        Stroke::new(1.0_f32, control_border(current))
    };
    let painter = ui.painter();
    paint_squircle(
        painter,
        rect,
        radius_md(),
        current.panel.lerp_to_gamma(current.elevated, over),
        outline,
    );

    let inner = rect.shrink(SPACE_SM);
    let sample = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + 55.));
    if sample.width() >= 52. {
        let sample_painter = painter.with_clip_rect(painter.clip_rect().intersect(sample));
        let sample_radius = if preview.radius == 0 { 0. } else { 6. };
        paint_squircle(
            &sample_painter,
            sample,
            sample_radius,
            preview.bg,
            Stroke::new(1.0_f32, preview.border),
        );
        let body = sample.shrink(5.);
        let sidebar = Rect::from_min_size(body.min, vec2(body.width() * 0.27, body.height()));
        let doc = Rect::from_min_max(sidebar.right_top() + vec2(4., 0.), body.right_bottom());
        paint_squircle_filled(
            &sample_painter,
            sidebar,
            sample_radius * 0.5,
            preview.sidebar,
        );
        paint_squircle_filled(&sample_painter, doc, sample_radius * 0.5, preview.elevated);

        let mark = |surface: Rect, inset: f32, y: f32, fraction: f32, h: f32, tone| {
            let usable = (surface.width() - 2. * inset).max(0.);
            if usable > 0. {
                paint_squircle_filled(
                    &sample_painter,
                    Rect::from_min_size(surface.min + vec2(inset, y), vec2(usable * fraction, h)),
                    sample_radius.min(2.),
                    tone,
                );
            }
        };
        mark(sidebar, 3., 6., 0.86, 5., preview.selected);
        mark(sidebar, 5., 8., 0.65, 1.5, preview.lavender);
        mark(sidebar, 4., 17., 0.72, 2., preview.muted);
        mark(sidebar, 4., 24., 0.57, 2., preview.muted);
        mark(doc, 6., 7., 0.64, 4., preview.text);
        mark(doc, 6., 17., 0.91, 2., preview.secondary);
        mark(doc, 6., 23., 0.80, 2., preview.secondary);
        mark(doc, 6., 31., 0.44, 2., preview.lavender);
    }

    let label = Rect::from_min_max(pos2(inner.left(), sample.bottom() + 4.), inner.max);
    let label_right = if active && label.width() >= 45. {
        let center = pos2(label.right() - 8., label.center().y);
        painter.circle_filled(center, 8., primary_fill(current));
        let ink = on_accent(primary_fill(current));
        painter.line_segment(
            [center + vec2(-4., 0.), center + vec2(-1., 3.)],
            Stroke::new(1.4_f32, ink),
        );
        painter.line_segment(
            [center + vec2(-1., 3.), center + vec2(4., -3.)],
            Stroke::new(1.4_f32, ink),
        );
        label.right() - 20.
    } else {
        label.right()
    };
    if label_right > label.left() {
        super::components::ellipsis(
            ui,
            Rect::from_min_max(label.min, pos2(label_right, label.bottom())),
            &preset.name,
            if active { semibold(12.) } else { medium(12.) },
            current.text,
            Align::Min,
        );
    }
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            &preset.name,
        )
    });
    let response = if ui.is_enabled() {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    response.on_hover_text(&preset.name)
}

#[test]
fn preset_columns_are_responsive_without_zero_columns() {
    assert_eq!(preset_columns(0.), 1);
    assert_eq!(preset_columns(142.), 1);
    assert_eq!(preset_columns(292.), 2);
    assert_eq!(preset_columns(442.), 3);
    assert_eq!(preset_columns(592.), 4);
    assert_eq!(preset_columns(1200.), 4);
}
pub const GAP: i8 = 4;

pub const RAIL: f32 = 52.;
pub const NAV_HEIGHT: f32 = 32.;
pub const ICON_SIZE: f32 = 16.;
pub const SPACE_XS: f32 = 4.;
pub const SPACE_SM: f32 = 8.;
pub const SPACE_MD: f32 = 12.;
pub const SPACE_LG: f32 = 16.;
pub const SPACE_XL: f32 = 24.;
pub const SPACE_2XL: f32 = 32.;
pub const CONTROL_SM: f32 = 26.;
pub const CONTROL_MD: f32 = 30.;
pub const CONTROL_LG: f32 = 36.;
pub const CONTROL_HERO: f32 = 42.;
pub const CONTROL: f32 = CONTROL_SM;
pub(super) fn radius_xs() -> f32 {
    f32::from(tokens().radius)
}
pub(super) fn radius_sm() -> f32 {
    f32::from(tokens().radius) * 4. / 3.
}
pub(super) fn radius_md() -> f32 {
    f32::from(tokens().radius) * 5. / 3.
}
pub(super) fn radius_lg() -> f32 {
    f32::from(tokens().radius) * 7. / 3.
}
pub const BODY: f32 = 14.;
pub const LABEL: f32 = 14.;
pub const META: f32 = 12.;
pub const HOVER_TIME: f32 = 0.1;

pub(super) fn motion_duration(ctx: &Context, seconds: f32) -> f32 {
    let t = tokens();
    let factor = match t.motion_style {
        MotionStyle::Off => 0.,
        MotionStyle::Subtle => 0.85,
        MotionStyle::Crisp => 1.,
        MotionStyle::Fluid => 1.45,
        MotionStyle::Snappy => 0.65,
    };
    seconds * ctx.style().animation_time / 0.12 * factor * f32::from(t.motion_scale_x100) / 100.
}

// Solve the time coordinate of cubic-bezier(.22, 1, .36, 1) before evaluating y.
fn settle(x: f32) -> f32 {
    let mut t = x;
    for _ in 0..4 {
        let error = t * (0.66 + t * (-0.24 + 0.58 * t)) - x;
        t = (t - error / (0.66 + t * (-0.48 + 1.74 * t))).clamp(0., 1.);
    }
    1. - (1. - t).powi(3)
}

#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    start: f64,
}
fn tween(ui: &Ui, id: Id, target: f32, duration: f32, slide: bool) -> f32 {
    let now = ui.input(|i| i.time);
    let value = ui.data_mut(|data| {
        let state = data.get_temp_mut_or_insert_with(id, || Tween {
            from: target,
            to: target,
            start: now,
        });
        let sample = |s: Tween| {
            let t = ((now - s.start) as f32 / duration).clamp(0., 1.);
            if t >= 1. || s.from == s.to {
                return s.to;
            }
            let eased = if slide || tokens().motion_style == MotionStyle::Fluid {
                settle(t)
            } else {
                1. - (1. - t).powi(3)
            };
            lerp(s.from..=s.to, eased)
        };
        if duration <= 0. {
            *state = Tween {
                from: target,
                to: target,
                start: now,
            };
            return target;
        }
        if state.to != target {
            *state = Tween {
                from: sample(*state),
                to: target,
                start: now,
            };
        }
        sample(*state)
    });
    if value != target {
        ui.ctx().request_repaint();
    }
    value
}
pub(super) fn ink(ui: &Ui, id: Id, active: bool, seconds: f32) -> f32 {
    tween(
        ui,
        id,
        f32::from(active),
        motion_duration(ui.ctx(), seconds),
        false,
    )
}
pub(super) fn ink_value(ui: &Ui, id: Id, target: f32, seconds: f32) -> f32 {
    tween(ui, id, target, motion_duration(ui.ctx(), seconds), true)
}
pub(super) fn page_entrance(ui: &Ui, id: Id) -> f32 {
    let frame = ui.ctx().cumulative_frame_nr();
    let now = ui.input(|i| i.time);
    let duration = motion_duration(ui.ctx(), 0.22);
    let key = id.with("entrance");
    if !tokens().motion_transitions || duration <= 0. {
        ui.data_mut(|d| d.insert_temp(key, (frame, f64::NEG_INFINITY)));
        return 1.;
    }
    let start = ui.data_mut(|d| {
        let state = d.get_temp_mut_or_insert_with(key, || (frame, now));
        if frame > state.0 + 1 {
            state.1 = now;
        }
        state.0 = frame;
        state.1
    });
    let t = ((now - start) as f32 / duration).clamp(0., 1.);
    if t < 1. {
        ui.ctx().request_repaint();
    }
    settle(t)
}

pub(super) fn active_rule(ui: &Ui, response: &Response, active: bool) {
    let amount = ink(ui, response.id.with("rule"), active, 0.14);
    if amount > 0. {
        let r = response.rect;
        let radius = (r.width() * 0.5 - 5.).max(1.) * amount;
        ui.painter().hline(
            r.center().x - radius..=r.center().x + radius,
            r.bottom(),
            Stroke::new(1.5_f32, tokens().accent.gamma_multiply(amount)),
        );
    }
}
pub const PANEL_TIME: f32 = 0.17;

pub fn semibold(size: f32) -> FontId {
    FontId::new(
        (size + f32::from(tokens().font_delta)).max(9.),
        FontFamily::Name("semibold".into()),
    )
}
pub fn medium(size: f32) -> FontId {
    FontId::new(
        (size + f32::from(tokens().font_delta)).max(9.),
        FontFamily::Name("medium".into()),
    )
}
pub fn install(ctx: &Context) {
    ctx.set_fonts(base_fonts());
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    style(ctx, &Appearance::default(), false, 0.15);
}
fn base_fonts() -> FontDefinitions {
    static BASE: std::sync::OnceLock<FontDefinitions> = std::sync::OnceLock::new();
    BASE.get_or_init(windows_fonts).clone()
}
fn windows_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let path =
        std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into()))
            .join("Fonts");
    for name in [
        "segoeui", "seguisb", "segoeuib", "consola", "seguisym", "georgia", "cambria", "arial",
    ] {
        if let Ok(bytes) = std::fs::read(path.join(format!("{name}.ttf"))) {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
        }
    }
    let family = FontFamily::Proportional;
    let mut base = fonts.families[&family].clone();
    for name in ["seguisym", "segoeui"] {
        if fonts.font_data.contains_key(name) {
            base.insert(0, name.into());
        }
    }
    fonts.families.insert(family, base.clone());
    for face in ["georgia", "cambria", "arial"] {
        if fonts.font_data.contains_key(face) {
            let mut stack = base.clone();
            stack.insert(0, face.into());
            fonts.families.insert(FontFamily::Name(face.into()), stack);
        }
    }
    for (variant, face) in [
        ("medium", "segoeui"),
        ("semibold", "seguisb"),
        ("bold", "segoeuib"),
    ] {
        let mut stack = base.clone();
        if fonts.font_data.contains_key(face) && stack.first().is_none_or(|name| name != face) {
            stack.insert(0, face.into())
        }
        fonts
            .families
            .insert(FontFamily::Name(variant.into()), stack);
    }
    let mono = fonts.families.get_mut(&FontFamily::Monospace).unwrap();
    if fonts.font_data.contains_key("consola") {
        mono.insert(0, "consola".into())
    }
    mono.extend(base);
    fonts
}
fn style(ctx: &Context, a: &Appearance, reduced: bool, delay: f32) {
    let mut s = Style {
        visuals: if light(tokens().bg) > 0.45 {
            Visuals::light()
        } else {
            Visuals::dark()
        },
        ..Default::default()
    };
    let v = &mut s.visuals;
    v.panel_fill = tokens().window;
    v.window_fill = tokens().elevated;
    v.extreme_bg_color = tokens().input;
    v.faint_bg_color = tokens().panel;
    v.code_bg_color = tokens().selected;
    v.selection.bg_fill = tokens().selected.lerp_to_gamma(tokens().accent, 0.14);
    v.text_cursor.stroke = Stroke::new(1.6_f32, tokens().lavender);
    v.selection.stroke = Stroke::new(1.5_f32, tokens().lavender);
    v.hyperlink_color = tokens().lavender;
    v.warn_fg_color = tokens().warning;
    v.error_fg_color = tokens().error;
    v.weak_text_color = Some(tokens().muted);
    v.window_corner_radius = (radius_md() as u8).into();
    v.menu_corner_radius = (radius_md() as u8).into();
    v.window_stroke = Stroke::new(1_f32, tokens().strong);
    v.window_highlight_topmost = false;
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 1,
        color: Color32::from_black_alpha(96),
    };
    v.window_shadow = v.popup_shadow;
    let interactive_border = control_border(tokens());
    let w = &mut v.widgets;
    for (widget, bg, weak, stroke, fg) in [
        (
            &mut w.noninteractive,
            tokens().panel,
            tokens().panel,
            tokens().subtle,
            tokens().secondary,
        ),
        (
            &mut w.inactive,
            tokens().hover,
            tokens().elevated,
            interactive_border,
            tokens().text,
        ),
        (
            &mut w.hovered,
            tokens().hover,
            tokens().hover,
            interactive_border.lerp_to_gamma(tokens().secondary, 0.45),
            tokens().text,
        ),
        (
            &mut w.active,
            tokens().pressed,
            tokens().pressed,
            tokens().accent,
            tokens().text,
        ),
        (
            &mut w.open,
            tokens().selected,
            tokens().selected,
            interactive_border,
            tokens().text,
        ),
    ] {
        widget.bg_fill = bg;
        widget.weak_bg_fill = weak;
        widget.fg_stroke = Stroke::new(1.35_f32, fg);
        widget.bg_stroke = Stroke::new(1_f32, stroke);
        widget.corner_radius = tokens().radius.min(6).into();
        widget.expansion = 0.;
    }
    s.spacing.item_spacing =
        vec2(6., if a.compact() { 2. } else { 4. }) + Vec2::splat(f32::from(a.spacing));
    s.spacing.button_padding = vec2(9., 4.);
    s.spacing.interact_size = vec2(28., CONTROL);
    s.spacing.menu_margin = 6.into();
    s.spacing.scroll.foreground_color = true;
    s.spacing.scroll.bar_width = 6.;
    s.spacing.scroll.floating_width = 3.;
    s.spacing.scroll.handle_min_length = 28.;
    s.spacing.scroll.dormant_background_opacity = 0.;
    s.spacing.scroll.active_background_opacity = 0.06;
    s.spacing.scroll.dormant_handle_opacity = 0.22;
    s.spacing.scroll.active_handle_opacity = 0.55;
    s.spacing.icon_width = 16.;
    let reduced = reduced || tokens().motion_style == MotionStyle::Off;
    s.animation_time = if reduced {
        0.
    } else {
        0.12 / (1. + f32::from(a.speed) * 0.1)
    };
    if reduced {
        s.scroll_animation = style::ScrollAnimation::none();
    }
    s.interaction.tooltip_delay = delay;
    for (k, font) in [
        (TextStyle::Body, FontId::proportional(BODY)),
        (TextStyle::Small, FontId::proportional(META)),
        (TextStyle::Button, FontId::proportional(LABEL)),
        (TextStyle::Heading, semibold(18.)),
        (TextStyle::Monospace, FontId::monospace(14.)),
    ] {
        let mut font = font;
        if k != TextStyle::Heading {
            font.size += f32::from(a.font_size);
        }
        s.text_styles.insert(k, font);
    }
    ctx.set_style(s);
}
pub fn surface(color: Color32, pad: i8) -> eframe::egui::Frame {
    eframe::egui::Frame::NONE
        .fill(color)
        .stroke(Stroke::new(1_f32, tokens().border))
        .inner_margin(pad)
        .corner_radius(tokens().radius)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_focus_is_immediate_and_not_hue_only() {
        for i in 0..PRESETS.len() {
            let t = Theme::preset(i).resolve();
            for tone in [
                t,
                Tokens {
                    accent: t.input,
                    ..t
                },
            ] {
                for over in [0., 0.5, 1.] {
                    for (open, focused) in
                        [(false, false), (true, false), (false, true), (true, true)]
                    {
                        let edge = field_edge(tone, over, open, focused);
                        assert_eq!(edge.width, if focused { 2. } else { 1. });
                        assert!(ratio(edge.color, tone.input) >= 3., "preset {i}");
                    }
                }
            }
        }
        assert_eq!(field_edge(MIDNIGHT, 0., false, true).color, MIDNIGHT.accent);
    }

    #[test]
    fn control_stroke_meets_contrast_for_every_preset() {
        for i in 0..PRESETS.len() {
            let t = Theme::preset(i).resolve();
            let edge = control_border(t);
            assert!(ratio(edge, t.panel) >= 3., "preset {i} panel");
            assert!(ratio(edge, t.elevated) >= 3., "preset {i} elevated");
            assert!(ratio(edge, t.input) >= 3., "preset {i} input");
            assert!(ratio(switch_edge(t), t.input) >= 3., "preset {i}");
            assert!(ratio(t.muted, t.input) >= 3., "preset {i}");
        }
        // Decorative separators remain distinct from stronger interactive control borders.
        let midnight = Theme::preset(0).resolve();
        assert_eq!(midnight.subtle, MIDNIGHT.subtle);
        assert_eq!(midnight.border, MIDNIGHT.border);
        assert_ne!(control_border(midnight), midnight.subtle);
        assert_ne!(control_border(midnight), midnight.border);
    }
    #[test]
    fn primary_labels_remain_readable_across_presets() {
        for i in 0..PRESETS.len() {
            let t = Theme::preset(i).resolve();
            let fill = primary_fill(t);
            assert!(ratio(fill, on_accent(fill)) >= 4.5, "preset {i}");
            if matches!(i, 5 | 7 | 9) {
                assert_eq!(fill, t.accent);
            } else {
                assert_eq!(on_accent(fill), Color32::WHITE);
                assert!(ratio(fill.lerp_to_gamma(t.lavender, 0.1), Color32::WHITE) >= 4.5);
            }
        }
    }
    #[test]
    fn legacy_midnight_snapshots_use_current_layers() {
        for (surface, muted, border) in [
            ("#1a1a20", "#8e8e9b", "#28282f"),
            ("#19191c", "#9999a6", "#29292e"),
        ] {
            let mut theme = Theme::default();
            theme.colors.surface = Hex::try_from(surface.to_owned()).unwrap();
            theme.colors.muted = Hex::try_from(muted.to_owned()).unwrap();
            theme.colors.border = Hex::try_from(border.to_owned()).unwrap();
            assert_eq!(theme.resolve(), MIDNIGHT);
        }
    }
    #[test]
    fn motion_compatibility_and_validation() {
        let json = serde_json::to_value(Theme::default()).unwrap();
        assert!(json["layout"].get("motion").is_none());
        let mut theme: Theme = serde_json::from_value(json).unwrap();
        assert_eq!(theme.layout.motion, MotionProfile::default());
        theme.layout.motion = serde_json::from_str(r#"{"style":"fluid","scale":1.25}"#).unwrap();
        assert_eq!(theme.resolve().motion_scale_x100, 125);
        assert!(theme.resolve().motion_hover_glow);
        assert_eq!(
            serde_json::to_value(&theme).unwrap()["layout"]["motion"]["style"],
            "fluid"
        );
        for scale in [0.49, 2.01, f32::NAN, f32::INFINITY] {
            theme.layout.motion.scale = scale;
            assert!(!theme.valid());
        }
    }
    #[test]
    fn motion_settles_and_respects_accessibility() {
        let ctx = Context::default();
        let sample = |time, target| {
            let mut result = (0., 0.);
            let _ = ctx.run(
                RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        result = (
                            ink_value(ui, Id::new("slide"), target, 0.2),
                            page_entrance(ui, Id::new("page")),
                        );
                    });
                },
            );
            result
        };
        style(&ctx, &Appearance::default(), false, 0.15);
        assert_eq!(sample(0., 0.), (0., 0.));
        sample(0.01, 1.);
        let mid = sample(0.05, 1.);
        assert!(mid.0 > 0. && mid.0 < 1. && mid.1 > 0. && mid.1 < 1.);
        assert_eq!(sample(0.4, 1.), (1., 1.));
        {
            let _s = scope(Tokens {
                motion_style: MotionStyle::Off,
                ..MIDNIGHT
            });
            assert_eq!(sample(0.41, 0.), (0., 1.));
        }
        style(&ctx, &Appearance::default(), true, 0.15);
        assert_eq!(sample(0.42, 1.), (1., 1.));
    }
    #[test]
    fn radius_scale_respects_sharp_themes() {
        let _s = scope(Tokens {
            radius: 0,
            ..MIDNIGHT
        });
        assert_eq!(
            [radius_xs(), radius_sm(), radius_md(), radius_lg()],
            [0.; 4]
        );
    }
    #[test]
    fn presets_roundtrip_and_preserve_readability() {
        for i in 0..PRESETS.len() {
            let t = Theme::preset(i);
            let restored: Theme = serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
            assert!(restored == t && t.valid());
            let p = t.resolve();
            assert_ne!(p.panel, p.elevated);
            assert_ne!(p.bg, p.panel);
            if i != 8 {
                assert_ne!(p.window, p.bg);
            }
            assert!(ratio(p.text, p.panel) > 4.5);
            assert!(ratio(p.accent, p.bg) > 4.5);
        }
        assert_eq!(Theme::preset(8).resolve().bg, Color32::BLACK);
    }
    #[test]
    fn check_marks_remain_readable_across_presets() {
        let ctx = Context::default();
        for index in 0..PRESETS.len() {
            let colors = Theme::preset(index).resolve();
            let _scope = Scope(PAINT.replace(colors));
            style(&ctx, &Appearance::default(), false, 0.15);
            let widgets = &ctx.style().visuals.widgets;
            for state in [
                widgets.inactive,
                widgets.hovered,
                widgets.active,
                widgets.open,
            ] {
                assert!(ratio(state.fg_stroke.color, state.bg_fill) >= 3.);
                assert!(state.corner_radius.nw <= 6);
            }
            assert_eq!(widgets.active.bg_stroke.color, colors.accent);
        }
    }
    #[test]
    fn midnight_preserves_depth_and_explicit_state_colors() {
        let mut theme = Theme::default();
        let p = theme.resolve();
        assert_eq!(p, MIDNIGHT);
        for pair in [
            p.window, p.sidebar, p.bg, p.panel, p.elevated, p.input, p.hover, p.selected, p.pressed,
        ]
        .windows(2)
        {
            assert!(light(pair[0]) < light(pair[1]));
        }
        assert!(ratio(p.muted, p.selected) >= 4.5);
        theme.colors.selection = Some(Hex([20, 30, 40]));
        theme.layout.corner_radius = 0;
        assert_eq!(theme.resolve().selected, rgb(0x141e28));
        assert_eq!(theme.resolve().radius, 0);
    }
    #[test]
    fn malformed_theme_data_is_rejected() {
        for invalid in ["#123", "#12B4ZZ", "112233", "##FFFFF", "#ééé"] {
            assert!(Hex::try_from(invalid.to_string()).is_err());
        }
        let mut t = Theme {
            schema_version: 2,
            ..Default::default()
        };
        assert!(!t.valid());
        t.schema_version = 1;
        t.layout.corner_radius = 255;
        assert!(!t.valid());
    }
    #[test]
    fn scoped_switch_does_not_leak_between_windows() {
        let ctx = Context::default();
        let mut app = App::new(Default::default(), &ctx);
        let original = tokens();
        app.ws.appearance.theme = Theme::preset(5);
        {
            let _theme = app.apply_appearance(&ctx);
            assert!(light(tokens().bg) > 0.8);
            assert!(!ctx.style().visuals.dark_mode);
        }
        assert_eq!(tokens(), original);
    }
}
