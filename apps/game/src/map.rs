//! A small picture of the whole world, a pixel for each cell, for the map in the corner.

use eframe::egui::{Color32, ColorImage};

use crate::world::{Terrain, World};

pub fn picture(world: &World) -> ColorImage {
    let t = &world.terrain;
    let mut image = ColorImage::filled([t.width, t.height], Color32::BLACK);
    for (i, pixel) in image.pixels_mut().iter_mut().enumerate() {
        let [r, g, b] = colour(t.material_id[i]);
        let light = 1.0 + slant(t, i);
        let lit = |c: u8| (f32::from(c) * light).clamp(0.0, 255.0) as u8;
        *pixel = Color32::from_rgb(lit(r), lit(g), lit(b));
    }
    image
}

/// How much lighter or darker land is for the way it slopes, lit from the north-west.
fn slant(t: &Terrain, i: usize) -> f32 {
    if !t.is_land(i) || i % t.width == 0 || i < t.width {
        return 0.0;
    }
    ((t.surface_m(i) - t.surface_m(i - t.width - 1)) / 60.0).clamp(-0.25, 0.25)
}

/// In the order of `MATERIAL_NAMES`.
fn colour(material: u8) -> [u8; 3] {
    const ALL: [[u8; 3]; crate::world::MATERIAL_NAMES.len()] = [
        [42, 84, 130],
        [54, 104, 154],
        [88, 146, 184],
        [84, 142, 184],
        [84, 142, 184],
        [214, 228, 234],
        [226, 208, 156],
        [150, 158, 92],
        [104, 126, 88],
        [138, 164, 84],
        [168, 174, 92],
        [182, 170, 92],
        [184, 168, 108],
        [220, 192, 130],
        [84, 124, 66],
        [58, 108, 62],
        [70, 104, 84],
        [160, 160, 132],
        [146, 138, 124],
        [170, 164, 156],
        [236, 240, 242],
        [206, 224, 234],
    ];
    ALL.get(usize::from(material)).copied().unwrap_or([128; 3])
}
