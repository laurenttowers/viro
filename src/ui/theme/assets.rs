//! Layout preferences reference only named Windows faces or imported app-local assets.
use super::*;
use crate::{cache, ui::search};
use std::path::PathBuf;
use std::{
    io::{Read, Write},
    path::Path,
};

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Assets {
    pub schedule: bool,
    pub sunrise: u8,
    pub sunset: u8,
    pub wallpaper: Option<u64>,
    pub blur: u8,
    pub strength: u8,
    pub faces: [String; 3],
}
impl Assets {
    pub fn valid(&self) -> bool {
        (!self.schedule || self.sunrise != self.sunset)
            && self.sunrise < 24
            && self.sunset < 24
            && self.strength <= 70
            && self.blur <= 16
            && self.faces.iter().all(|name| {
                name.len() <= 96
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || " -_".contains(c))
            })
    }
    pub fn light(&self, hour: u8) -> bool {
        if self.sunrise <= self.sunset {
            (self.sunrise..self.sunset).contains(&hour)
        } else {
            hour >= self.sunrise || hour < self.sunset
        }
    }
}
#[derive(Default)]
pub(super) struct Loaded {
    requested: Option<(u64, u8)>,
    wallpaper: Option<TextureHandle>,
    loading: Option<search::Job<Option<ColorImage>>>,
    fonts: Option<Vec<String>>,
    pub faces: [String; 3],
    error: bool,
}
fn bounded(file: &Path) -> Option<Vec<u8>> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let f = std::fs::File::open(file).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= LIMIT as usize).then_some(bytes)
}
fn import(root: &Path, path: &Path, kind: &str) -> Option<u64> {
    let bytes = bounded(path)?;
    if kind == "font" && !valid_face(&bytes) {
        return None;
    }
    let key = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos() as u64;
    let file = cache::directory(root)
        .ok()?
        .join(format!("viro-{kind}-{key}.bin"));
    let mut out = std::fs::File::create_new(file).ok()?;
    out.write_all(&bytes).ok()?;
    out.sync_all().ok()?;
    Some(key)
}
fn valid_face(bytes: &[u8]) -> bool {
    if !bytes.starts_with(&[0, 1, 0, 0]) && !bytes.starts_with(b"OTTO") {
        return false;
    }
    if bytes.len() < 12 {
        return false;
    }
    // epaint's font constructor panics on malformed input. Probe an isolated atlas first.
    std::panic::catch_unwind(|| {
        let mut def = FontDefinitions::empty();
        def.font_data
            .insert("probe".into(), FontData::from_owned(bytes.to_vec()).into());
        def.families
            .insert(FontFamily::Proportional, vec!["probe".into()]);
        let mut atlas = epaint::text::Fonts::new(2048, Default::default(), def);
        atlas.has_glyph(&FontId::proportional(16.), 'A')
    })
    .unwrap_or(false)
}
fn system_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into())).join("Fonts")
}
fn installed() -> Vec<String> {
    let mut names = std::fs::read_dir(system_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let p = entry.path();
            if !p.extension()?.eq_ignore_ascii_case("ttf") {
                return None;
            }
            let name = p.file_stem()?.to_str()?;
            (name.len() <= 96
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || " -_".contains(c)))
            .then(|| name.to_owned())
        })
        .collect::<Vec<_>>();
    names.sort_unstable();
    names
}
pub(super) fn custom_fonts(
    fonts: &mut FontDefinitions,
    root: &Path,
    faces: &[String; 3],
    cancel: &std::sync::atomic::AtomicBool,
) -> bool {
    let mut valid = true;
    for (i, (name, family)) in faces
        .iter()
        .zip([
            FontFamily::Proportional,
            FontFamily::Name("reading".into()),
            FontFamily::Monospace,
        ])
        .enumerate()
    {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        if name.is_empty() {
            continue;
        }
        let file = if let Some(key) = name
            .strip_prefix("import-")
            .and_then(|s| s.parse::<u64>().ok())
        {
            cache::directory(root)
                .ok()
                .map(|d| d.join(format!("viro-font-{key}.bin")))
        } else {
            Some(system_dir().join(format!("{name}.ttf")))
        };
        let Some(bytes) = file.and_then(|p| bounded(&p)).filter(|b| valid_face(b)) else {
            valid = false;
            continue;
        };
        let id = format!("custom-{i}");
        fonts
            .font_data
            .insert(id.clone(), FontData::from_owned(bytes).into());
        let fallback = fonts.families[&FontFamily::Proportional].clone();
        fonts
            .families
            .entry(family)
            .or_insert(fallback)
            .insert(0, id);
    }
    valid
}
fn decode(file: &Path, blur: u8) -> Option<ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bounded(file)?))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().ok()?.thumbnail(1600, 1000);
    if blur > 0 {
        img = img.blur(f32::from(blur));
    }
    let pixels = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        &pixels,
    ))
}
impl App {
    pub(in crate::ui) fn font_settings(&mut self, ui: &mut Ui) {
        use crate::ui::components::*;
        let mut failed = false;
        let list = self
            .platform
            .theme
            .loaded
            .fonts
            .get_or_insert_with(installed);
        let assets = &mut self.ws.layout.appearance.assets;
        for (i, label) in ["Interface", "Markdown body", "Code"].iter().enumerate() {
            let name = &mut assets.faces[i];
            ui.horizontal_wrapped(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(112., CONTROL_MD),
                    eframe::egui::Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(112.);
                        ui.label(*label);
                    },
                );
                let current = if name.is_empty() {
                    "Default"
                } else if name.starts_with("import-") {
                    "Custom font"
                } else {
                    name.as_str()
                };
                let mut selected = None;
                ui_select_menu(ui, ("face", i), current, 200., |ui| {
                    ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                        if ui_menu_item(ui, None, "Default", "", name.is_empty(), true).clicked() {
                            selected = Some(String::new());
                            ui.close();
                        }
                        for face in list.iter() {
                            if ui_menu_item(ui, None, face, "", face == name, true).clicked() {
                                selected = Some(face.clone());
                                ui.close();
                            }
                        }
                    });
                });
                if let Some(choice) = selected {
                    *name = choice;
                }
                if ui_button(ui, "Load font…", ButtonVariant::Secondary).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Local font", &["ttf", "otf"])
                        .pick_file()
                    {
                        if let Some(id) = import(&self.root, &path, "font") {
                            *name = format!("import-{id}")
                        } else {
                            failed = true
                        }
                    }
                }
            });
        }
        if failed {
            self.platform.notify(
                "Cannot load font. Select a valid TTF or OTF up to 16 MiB.",
                true,
            );
        }
        ui.small("Choose System below for the custom Markdown face. Select a bold or light font file to change weight.");
    }
    pub(super) fn backdrop_settings(&mut self, ui: &mut Ui) {
        use crate::ui::components::*;
        ui_section_card(
            ui,
            "Automatic Theme & Home Wallpaper",
            None,
            |_| {},
            |ui| {
                let appearance = &mut self.ws.layout.appearance;
                let a = &mut appearance.assets;
                ui_setting_row(
                    ui,
                    "Use Paper when Windows uses light mode",
                    "",
                    false,
                    &mut false,
                    |ui| {
                        if ui_toggle(ui, &mut appearance.follow, "").changed() {
                            a.schedule = false;
                        }
                    },
                );
                ui_setting_row(
                    ui,
                    "Schedule Paper by UTC hour",
                    "",
                    false,
                    &mut false,
                    |ui| {
                        if ui_toggle(ui, &mut a.schedule, "").changed() {
                            appearance.follow = false;
                            if a.sunrise == a.sunset {
                                a.sunrise = 7;
                                a.sunset = 19;
                            }
                        }
                    },
                );
                if a.schedule {
                    for (label, hour) in [("Start", &mut a.sunrise), ("End", &mut a.sunset)] {
                        ui_setting_row(ui, label, "UTC hour", false, &mut false, |ui| {
                            ui_slider_u8(ui, hour, 0..=23, " h");
                        });
                    }
                    if a.sunrise == a.sunset {
                        a.sunset = (a.sunrise + 1) % 24;
                    }
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui_button(ui, "Choose wallpaper…", ButtonVariant::Secondary).clicked() {
                        if let Some(file) = rfd::FileDialog::new()
                            .add_filter("Image", &["png", "jpg", "jpeg", "webp"])
                            .pick_file()
                        {
                            if let Some(key) = import(&self.root, &file, "background") {
                                a.wallpaper = Some(key);
                                a.strength = 30;
                            } else {
                                self.platform
                                    .notify("Cannot import image. Limit is 16 MiB.", true)
                            }
                        }
                    }
                    if a.wallpaper.is_some()
                        && ui_button(ui, "Clear", ButtonVariant::Ghost).clicked()
                    {
                        a.wallpaper = None
                    }
                });
                if a.wallpaper.is_some() {
                    ui_setting_row(ui, "Opacity", "", false, &mut false, |ui| {
                        ui_slider_u8(ui, &mut a.strength, 0..=70, "%");
                    });
                    ui_setting_row(ui, "Blur", "", false, &mut false, |ui| {
                        ui_slider_u8(ui, &mut a.blur, 0..=16, " px");
                    });
                }
                if self.platform.theme.loaded.error {
                    ui.colored_label(
                        tokens().warning,
                        "Image unavailable or over decoding budget.",
                    );
                }
            },
        );
    }
    pub(in crate::ui) fn backdrop(&mut self, ui: &Ui) {
        let assets = &self.ws.layout.appearance.assets;
        let state = &mut self.platform.theme.loaded;
        let request = assets.wallpaper.map(|id| (id, assets.blur));
        if request != state.requested {
            state.requested = request;
            state.wallpaper = None;
            state.error = false;
            state.loading = request.map(|(id, blur)| {
                let root = self.root.clone();
                search::Job::new(move |_| {
                    let dir = cache::directory(&root).ok()?;
                    decode(&dir.join(format!("viro-background-{id}.bin")), blur)
                })
            });
        }
        if let Some(img) = state.loading.as_ref().and_then(|job| job.poll(ui.ctx())) {
            state.loading = None;
            state.error = img.is_none();
            state.wallpaper = img.map(|pixels| {
                ui.ctx()
                    .load_texture("home-background", pixels, TextureOptions::LINEAR)
            });
        }
        if let Some(t) = &state.wallpaper {
            let r = ui.available_rect_before_wrap();
            let scale = (r.size() / t.size_vec2()).max_elem();
            let uv = Rect::from_center_size(
                pos2(0.5, 0.5),
                r.size() / (t.size_vec2() * scale.max(0.001)),
            );
            ui.painter().image(
                t.id(),
                r,
                uv,
                Color32::WHITE.gamma_multiply(f32::from(assets.strength) / 100.),
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedule_wraps_and_invalid_imports_fail() {
        let a = Assets {
            sunrise: 21,
            sunset: 4,
            ..Default::default()
        };
        assert!(a.light(21) && a.light(3) && !a.light(4) && !a.light(18));
        assert!(!valid_face(b"OTTOinvalid"));
        assert!(!Assets {
            schedule: true,
            ..Default::default()
        }
        .valid());
        if let Some(face) = bounded(&system_dir().join("segoeui.ttf")) {
            assert!(valid_face(&face));
        }
        assert!(!Assets {
            faces: ["../font".into(), String::new(), String::new()],
            ..Default::default()
        }
        .valid());
        let dir = crate::fixture::Fixture::new();
        let p = dir.0.join("sample.png");
        image::RgbaImage::new(20, 20).save(&p).unwrap();
        assert!(decode(&p, 3).is_some());
        std::fs::write(&p, b"bad").unwrap();
        assert!(decode(&p, 0).is_none());
    }
}
