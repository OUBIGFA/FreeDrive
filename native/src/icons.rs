//! All application and widget icons are rendered from attributed Solar Linear SVGs.
use crate::solar_data;
use cpui::{Color, Frame, IconName, Rect};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

struct Mask {
    alpha: Vec<u8>,
    rgba: Vec<u8>,
    color: Option<Color>,
}
type Masks = HashMap<(IconName, u32), Mask>;
static MASKS: OnceLock<Mutex<Masks>> = OnceLock::new();

pub fn install() {
    cpui::set_icon_painter(paint);
}

fn paint(name: IconName, frame: &mut Frame<'_>, rect: Rect, color: Color, clip: Rect) {
    let size = (rect.w * frame.scale()).round().max(1.0) as u32;
    let mut masks = MASKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .expect("icon cache");
    let mask = masks.entry((name, size)).or_insert_with(|| {
        let source = solar_data::svg(name)
            .unwrap_or_else(|| panic!("Solar Linear mapping missing: {name:?}"));
        let tree = resvg::usvg::Tree::from_str(source, &resvg::usvg::Options::default())
            .expect("validated Solar SVG");
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("icon size");
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(size as f32 / 24.0, size as f32 / 24.0),
            &mut pixmap.as_mut(),
        );
        Mask {
            alpha: pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[3])
                .collect(),
            rgba: vec![0; size as usize * size as usize * 4],
            color: None,
        }
    });
    // Cache alpha only: animations and themes recolor a small buffer without growing the cache.
    if mask.color != Some(color) {
        let rgb = [
            (color.r * 255.0) as u8,
            (color.g * 255.0) as u8,
            (color.b * 255.0) as u8,
        ];
        for (pixel, alpha) in mask.rgba.as_chunks_mut::<4>().0.iter_mut().zip(&mask.alpha) {
            pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], (*alpha as f32 * color.a) as u8]);
        }
        mask.color = Some(color);
    }
    frame.pixels_scaled(rect, size, size, &mask.rgba, clip);
}
