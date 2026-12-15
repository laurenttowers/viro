use super::*;
use std::{
    collections::VecDeque,
    io::Read,
    path::Path,
    sync::{Mutex, Weak},
};

#[derive(Default)]
struct Cache {
    media_epoch: u64,
    graph: Weak<Graph>,
    loading: bool,
    deferred: std::collections::HashSet<String>,
    items: VecDeque<(String, Option<TextureHandle>, u64)>,
}
impl Cache {
    fn invalidate(&mut self) {
        self.media_epoch = self.media_epoch.wrapping_add(1);
        self.items.clear();
        self.deferred.clear();
        self.loading = false;
    }
    fn can_commit(&self, epoch: u64, graph: &Weak<Graph>) -> bool {
        self.media_epoch == epoch && self.graph.ptr_eq(graph)
    }
    fn finish_loading(&mut self, epoch: u64) {
        if self.media_epoch == epoch {
            self.loading = false;
        }
    }
    fn reserve(&mut self, frame: u64, bytes: usize) -> bool {
        while self.items.len() >= 10
            || self
                .items
                .iter()
                .filter_map(|(_, t, _)| t.as_ref())
                .map(TextureHandle::byte_size)
                .sum::<usize>()
                + bytes
                > 32 * 1024 * 1024
        {
            let Some(i) = self
                .items
                .iter()
                .position(|(_, _, last)| frame.saturating_sub(*last) > 1)
            else {
                return false;
            };
            self.items.remove(i);
        }
        true
    }
}
fn decode(root: &Path, relative: &Path) -> Option<ColorImage> {
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let path = root.join(relative).canonicalize().ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "svg" | "jpg" | "jpeg" | "webp" | "png" | "gif"
    ) {
        return None;
    }
    let max = if extension == "svg" {
        2_000_000
    } else {
        24_000_000
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > max as usize {
        return None;
    }
    if extension == "svg" {
        use resvg::{tiny_skia, usvg};
        let opts = usvg::Options {
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        let tree = usvg::Tree::from_str(std::str::from_utf8(&bytes).ok()?, &opts).ok()?;
        let size = tree.size();
        let scale = (1536. / size.width().max(size.height())).min(2.);
        let w = (size.width() * scale).ceil().min(1536.) as u32;
        let h = (size.height() * scale).ceil().min(1536.) as u32;
        let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        return Some(ColorImage::from_rgba_premultiplied(
            [w as usize, h as usize],
            pixmap.data(),
        ));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let img = if decoded.width().max(decoded.height()) > 1536 {
        decoded.thumbnail(1536, 1536)
    } else {
        decoded
    }
    .into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    ))
}
#[derive(Clone)]
struct Viewer {
    image: TextureHandle,
    title: String,
    zoom: Option<f32>,
}
fn viewer_id() -> Id {
    Id::new("viro-image-viewer")
}

pub(in crate::ui) fn viewer(ctx: &Context) -> bool {
    let Some(mut state) = ctx.data(|d| d.get_temp::<Viewer>(viewer_id())) else {
        return false;
    };
    let rect = ctx.content_rect();
    let native = state.image.size_vec2().max(Vec2::splat(1.));
    let shown = Modal::new(viewer_id())
        .frame(eframe::egui::Frame::NONE.fill(tokens().bg))
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            ui.set_max_size(rect.size());
            egui_frame(tokens().panel, 0)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = SPACE_SM;
                        if ui_icon_text_button(ui, Icon::Close, "Close", ButtonVariant::Secondary)
                            .clicked()
                        {
                            ui.close();
                        }
                        ui_keycap(ui, "Esc");
                        if ui_button_sized(ui, "Fit", ButtonVariant::Ghost, CONTROL_MD).clicked() {
                            state.zoom = None;
                        }
                        if ui_button_sized(ui, "100%", ButtonVariant::Ghost, CONTROL_MD).clicked() {
                            state.zoom = Some(1.);
                        }
                        let mut zoom = state
                            .zoom
                            .unwrap_or_else(|| (rect.size() / native).min_elem().min(1.));
                        if ui_slider_f32(ui, &mut zoom, 0.05..=4., "×").changed() {
                            state.zoom = Some(zoom);
                        }
                        ui.add(
                            Label::new(
                                RichText::new(&state.title)
                                    .font(medium(13.))
                                    .color(tokens().secondary),
                            )
                            .truncate(),
                        );
                    });
                });
            let room = ui.available_size().max(Vec2::splat(1.));
            let size = native
                * state
                    .zoom
                    .unwrap_or_else(|| (room / native).min_elem().min(1.));
            ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let area = room.max(size);
                    let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                    ui.put(
                        Rect::from_center_size(rect.center(), size),
                        Image::new(&state.image).fit_to_exact_size(size),
                    );
                });
        });
    if shown.should_close() {
        ctx.data_mut(|d| d.remove::<Viewer>(viewer_id()));
    } else {
        ctx.data_mut(|d| d.insert_temp(viewer_id(), state));
    }
    true
}
pub(super) fn invalidate(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Viewer>(viewer_id()));
    let key = Id::new("viro-image-cache");
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(key).clone());
    cache.lock().unwrap_or_else(|e| e.into_inner()).invalidate();
}
pub(super) fn show(ui: &mut Ui, app: &App, id: usize) {
    show_path(ui, app, &app.g.nodes[id].path)
}
pub(super) fn show_path(ui: &mut Ui, app: &App, path: &str) {
    match texture(ui, app, path, ui.next_widget_position()) {
        Some(Some(tex)) => {
            let size = tex.size_vec2();
            let scale = (ui
                .available_width()
                .min(ui.clip_rect().right() - ui.next_widget_position().x - 10.)
                .max(1.)
                / size.x)
                .min(1.);
            let r = ui
                .add(
                    Image::new(&tex)
                        .fit_to_exact_size(size * scale)
                        .sense(Sense::click()),
                )
                .on_hover_text(path);
            if r.clicked() {
                ui.data_mut(|d| {
                    d.insert_temp(
                        viewer_id(),
                        Viewer {
                            image: tex,
                            title: path.to_owned(),
                            zoom: None,
                        },
                    )
                });
                ui.ctx().request_repaint();
            }
        }
        Some(None) => {
            ui.weak(format!("Unsupported or unavailable image · {path}"));
        }
        None => {
            ui.weak(format!("Image · {path}"));
        }
    }
}
pub(in crate::ui) fn thumbnail(ui: &Ui, app: &App, path: &str, rect: Rect) -> bool {
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let Some(Some(tex)) = texture(ui, app, path, rect.min) else {
        return false;
    };
    let size = tex.size_vec2();
    let crop = rect.size() / size;
    let uv = Rect::from_center_size(pos2(0.5, 0.5), crop / crop.max_elem());
    ui.painter_at(rect)
        .image(tex.id(), rect, uv, Color32::WHITE);
    true
}
fn texture(ui: &Ui, app: &App, path: &str, anchor: Pos2) -> Option<Option<TextureHandle>> {
    let key = Id::new("viro-image-cache");
    let cache = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(key).clone());
    let mut guard = cache.lock().unwrap();
    let graph = Arc::downgrade(&app.g);
    if !guard.graph.ptr_eq(&graph) {
        guard.graph = graph.clone();
        // The watcher invalidates the cache on media changes and space
        // switches. A Markdown save alone must not unload visible images.
        guard.items.retain(|(_, texture, _)| texture.is_some());
        guard.deferred.clear();
    }
    let frame = ui.ctx().cumulative_frame_nr();
    if let Some(i) = guard.items.iter().position(|(j, _, _)| j == path) {
        let (key, texture, _) = guard.items.remove(i)?;
        guard.items.push_back((key, texture.clone(), frame));
        return Some(texture);
    }
    if !guard.loading && ui.clip_rect().expand(220.).contains(anchor) {
        // Never evict another visible texture to make room for this placeholder.
        if guard
            .items
            .iter()
            .any(|(_, _, last)| frame.saturating_sub(*last) > 1)
        {
            guard.deferred.clear()
        }
        if guard.deferred.contains(path) {
            return None;
        }
        if guard.items.len() >= 10
            && guard
                .items
                .iter()
                .all(|(_, _, last)| frame.saturating_sub(*last) <= 1)
        {
            return None;
        }
        let epoch = guard.media_epoch;
        guard.loading = true;
        drop(guard);
        let ctx = ui.ctx().clone();
        let root = app.root.clone();
        let id = path.to_owned();
        let path = PathBuf::from(path);
        std::thread::spawn(move || {
            // A decoder failure must also release the single-image loading slot.
            let decoded = std::panic::catch_unwind(|| decode(&root, &path)).unwrap_or(None);
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            if guard.can_commit(epoch, &graph) {
                let bytes = decoded.as_ref().map_or(0, |img| img.pixels.len() * 4);
                let available = guard.reserve(frame, bytes);
                if available {
                    drop(guard);
                    let texture = decoded
                        .map(|img| ctx.load_texture("Viro image", img, TextureOptions::LINEAR));
                    guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.can_commit(epoch, &graph) {
                        guard.items.push_back((id, texture, frame))
                    }
                } else {
                    // Retry only when the visible set changes.
                    guard.deferred.insert(id);
                }
            }
            guard.finish_loading(epoch);
            drop(guard);
            ctx.request_repaint()
        });
    }
    None
}
#[test]
fn traversal_is_rejected() {
    assert!(decode(Path::new("."), Path::new("../test.png")).is_none());
}

#[test]
fn full_window_image_fits_narrow_and_discards_texture_on_switch() {
    let ctx = Context::default();
    theme::install(&ctx);
    let image = ctx.load_texture(
        "fixture",
        ColorImage::filled([140, 56], Color32::BLUE),
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| {
        d.insert_temp(
            viewer_id(),
            Viewer {
                image,
                title: "Preview".into(),
                zoom: None,
            },
        )
    });
    for size in [vec2(410., 265.), vec2(1400., 860.)] {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| assert!(viewer(ctx)),
        );
    }
    invalidate(&ctx);
    assert!(!viewer(&ctx));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admission_preserves_visible_images() {
        let mut cache = Cache::default();
        for id in 0..10 {
            cache.items.push_back((id.to_string(), None, 12));
        }
        assert!(!cache.reserve(13, 4));
        assert_eq!(cache.items.len(), 10);
        assert!(cache.reserve(14, 4));
        assert_eq!(cache.items.len(), 9);
    }
    #[test]
    fn local_images_are_bounded_and_read_only() {
        let dir = std::env::temp_dir().join(format!(
            "viro-images-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let raster = image::RgbImage::from_pixel(8, 6, image::Rgb([42, 80, 110]));
        for ext in ["png", "jpg", "gif", "webp"] {
            let file = format!("test.{ext}");
            let path = dir.join(&file);
            raster.save(&path).unwrap();
            let before = std::fs::read(&path).unwrap();
            assert_eq!(decode(&dir, Path::new(&file)).unwrap().size, [8, 6]);
            assert_eq!(std::fs::read(&path).unwrap(), before);
            std::fs::remove_file(path).unwrap();
        }
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10000" height="10000"><rect width="10000" height="10000" fill="red"/></svg>"#;
        let path = dir.join("test.svg");
        std::fs::write(&path, svg).unwrap();
        let thumb = decode(&dir, Path::new("test.svg")).unwrap();
        assert!(thumb.size[0] <= 1536 && thumb.size[1] <= 1536);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), svg);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn invalidate_bumps_media_epoch_and_drops_stale_inflight_results() {
        let ctx = Context::default();
        let graph = Arc::new(Graph::default());
        let weak = Arc::downgrade(&graph);
        let key = Id::new("viro-image-cache");
        let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(key).clone());
        let tex = ctx.load_texture(
            "old",
            ColorImage::filled([4, 4], Color32::RED),
            TextureOptions::LINEAR,
        );
        let stale_epoch = {
            let mut guard = cache.lock().unwrap();
            guard.graph = weak.clone();
            guard.loading = true;
            guard.items.push_back(("img.png".into(), Some(tex), 1));
            guard.media_epoch
        };

        invalidate(&ctx);

        let mut guard = cache.lock().unwrap();
        assert_eq!(guard.media_epoch, stale_epoch + 1);
        assert!(guard.items.is_empty());
        assert!(!guard.loading);
        assert!(!guard.can_commit(stale_epoch, &weak));

        // A new decode begins under the new epoch; stale completion must neither
        // insert old pixels nor clear the active loading flag.
        let current_epoch = guard.media_epoch;
        guard.loading = true;
        guard.finish_loading(stale_epoch);
        assert!(guard.loading);
        assert!(guard.can_commit(current_epoch, &weak));
        guard.finish_loading(current_epoch);
        assert!(!guard.loading);
    }
}
