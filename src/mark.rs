// Rasterize the faceted Viro logo (assets/viro.svg) for window, executable, and in-app surfaces.
const PRIMARY_FACETS: [[(f32, f32); 3]; 3] = [
    [(145., 154.), (240., 154.), (271., 243.)],
    [(139., 161.), (271., 252.), (252., 368.)],
    [(262., 193.), (368., 154.), (278., 243.)],
];
const ACCENT_FACET: [(f32, f32); 3] = [(278., 252.), (373., 160.), (260., 368.)];
const LIGHT_INK: [u32; 3] = [0xF4, 0xF5, 0xF7];
const DARK_INK: [u32; 3] = [0x23, 0x23, 0x22];
const ACCENT_INK: [u32; 3] = [0x63, 0x46, 0xB4];

fn in_triangle(p: (f32, f32), [a, b, c]: [(f32, f32); 3]) -> bool {
    let edge = |u: (f32, f32), v: (f32, f32)| (v.0 - u.0) * (p.1 - u.1) - (v.1 - u.1) * (p.0 - u.0);
    edge(a, b) >= 0. && edge(b, c) >= 0. && edge(c, a) >= 0.
}

fn facet_color(p: (f32, f32), primary: [u32; 3]) -> Option<[u32; 3]> {
    if PRIMARY_FACETS.iter().any(|&tri| in_triangle(p, tri)) {
        Some(primary)
    } else if in_triangle(p, ACCENT_FACET) {
        Some(ACCENT_INK)
    } else {
        None
    }
}

fn rasterize(side: u32, sample: impl Fn(f32, f32) -> Option<[u32; 3]>) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    let denom = (side * 4) as f32;
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0u32; 4];
            for sy in 0..4 {
                let v = ((y * 4 + sy) as f32 + 0.5) / denom * 2. - 1.;
                for sx in 0..4 {
                    let u = ((x * 4 + sx) as f32 + 0.5) / denom * 2. - 1.;
                    if let Some(rgb) = sample(u, v) {
                        for i in 0..3 {
                            sum[i] += rgb[i];
                        }
                        sum[3] += 1;
                    }
                }
            }
            let hits = sum[3];
            for c in &sum[..3] {
                rgba.push(((c + hits / 2) / hits.max(1)) as u8);
            }
            rgba.push(((hits * 255 + 8) / 16) as u8);
        }
    }
    rgba
}

/// App icon for Windows resources, taskbar, and window chrome.
pub fn pixels(side: u32) -> Vec<u8> {
    rasterize(side, |u, v| {
        let d = (u.abs() - 0.52).max(0.).hypot((v.abs() - 0.52).max(0.)) - 0.47;
        if d > 0. {
            return None;
        }
        let svg_p = (256. + u * 162.5, 255. + v * 162.5);
        if let Some(rgb) = facet_color(svg_p, LIGHT_INK) {
            return Some(rgb);
        }
        if d > -0.045 {
            return Some([0x2B, 0x2A, 0x36]);
        }
        let k = (u + v + 2.) * 0.25;
        Some([
            (24. - 10. * k) as u32,
            (24. - 10. * k) as u32,
            (32. - 12. * k) as u32,
        ])
    })
}

/// Transparent brand mark for in-app surfaces, adapting light facets to dark ink on light themes.
pub fn glyph_pixels(side: u32, dark_surface: bool) -> Vec<u8> {
    let primary = if dark_surface { LIGHT_INK } else { DARK_INK };
    rasterize(side, |u, v| {
        facet_color((256. + u * 128., 258. + v * 128.), primary)
    })
}

/// Static, supersampled brushed facets for the larger welcome mark.
pub fn engraved(side: u32, dark: bool) -> Vec<u8> {
    rasterize(side, |u, v| {
        let point = (256. + u * 128., 258. + v * 128.);
        let facet = PRIMARY_FACETS
            .iter()
            .position(|&tri| in_triangle(point, tri))
            .or_else(|| in_triangle(point, ACCENT_FACET).then_some(3))?;
        let projection = if facet == 2 {
            v - u * 0.68
        } else {
            u + v * 0.46
        };
        let grain = ((v - u * 0.42) * 864.).sin() * 0.025;
        let sheen = ((projection * 3.4 + facet as f32 * 1.6).cos() * 0.5 + 0.5).powf(1.5);
        let (low, high) = match (facet == 3, dark) {
            (true, true) => ([79., 47., 149.], [191., 163., 255.]),
            (true, false) => ([66., 30., 138.], [132., 94., 224.]),
            (false, true) => ([117., 117., 126.], [254., 254., 255.]),
            (false, false) => ([36., 35., 42.], [155., 152., 162.]),
        };
        Some(std::array::from_fn(|k| {
            (low[k] + (high[k] - low[k]) * (sheen + grain)) as u32
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_color(rgba: &[u8], rgb: [u8; 3]) -> bool {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] == 255 && p[..3] == rgb)
    }

    #[test]
    fn app_icon_and_theme_glyphs_match_viro_logo_palette() {
        let icon = pixels(64);
        assert_eq!(icon.len(), 64 * 64 * 4);
        assert_eq!(icon[3], 0, "rounded-square icon corners remain transparent");
        assert!(has_color(&icon, [0xF4, 0xF5, 0xF7]));
        assert!(has_color(&icon, [0x63, 0x46, 0xB4]));

        let dark_mark = glyph_pixels(64, true);
        assert_eq!(dark_mark.len(), 64 * 64 * 4);
        assert_eq!(dark_mark[3], 0, "transparent brand mark has no background");
        assert!(has_color(&dark_mark, [0xF4, 0xF5, 0xF7]));
        assert!(has_color(&dark_mark, [0x63, 0x46, 0xB4]));

        let light_mark = glyph_pixels(64, false);
        assert_eq!(light_mark.len(), 64 * 64 * 4);
        assert_eq!(light_mark[3], 0);
        assert!(has_color(&light_mark, [0x23, 0x23, 0x22]));
        assert!(has_color(&light_mark, [0x63, 0x46, 0xB4]));
    }

    #[test]
    fn canonical_svg_asset_parses_cleanly() {
        let svg = include_str!("../assets/viro.svg");
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
            .expect("assets/viro.svg should be valid SVG");
        assert_eq!(tree.size().width(), 512.);
        assert_eq!(tree.size().height(), 512.);
    }
}
