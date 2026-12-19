//! Procedural pixel-art tree sprites: a small atlas of varied trees (conifer, broadleaf,
//! rainforest, acacia), each with clumped crowns, visible trunks, four tones lit from the
//! upper left, outlines, leaf speckle, and a dithered ground shadow (alpha 128).

pub const SPRITE_W: u32 = 14;
pub const SPRITE_H: u32 = 18;
pub const VARIANTS: u32 = 16;
pub const KINDS: u32 = 4;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn f(&mut self) -> f32 {
        (self.next() & 0xffff) as f32 / 65535.0
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

const PALETTES: [[[u8; 3]; 4]; 4] = [
    [[18, 44, 38], [30, 66, 50], [46, 92, 60], [74, 122, 76]],     // conifer
    [[26, 58, 28], [46, 92, 38], [76, 128, 48], [124, 168, 72]],   // broadleaf
    [[16, 54, 28], [32, 86, 36], [56, 122, 44], [100, 162, 64]],   // rainforest
    [[58, 70, 30], [90, 104, 42], [126, 136, 56], [168, 170, 86]], // acacia
];
const TRUNK: [[u8; 3]; 2] = [[54, 38, 26], [100, 72, 46]];

/// Pixel value while drawing: 0 empty, 1..=4 crown tone, 5/6 trunk dark/light.
type Canvas = [[u8; SPRITE_W as usize]; SPRITE_H as usize];

fn crown_clumps(c: &mut Canvas, rng: &mut Rng, cx: f32, cy: f32, rx: f32, ry: f32, n: usize, rmin: f32, rmax: f32) {
    let clumps: Vec<(f32, f32, f32)> = (0..n)
        .map(|_| {
            (
                cx + rng.range(-1.0, 1.0) * rx * 0.55,
                cy + rng.range(-1.0, 1.0) * ry * 0.55,
                rng.range(rmin, rmax),
            )
        })
        .collect();
    for y in 0..SPRITE_H as usize {
        for x in 0..SPRITE_W as usize {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // The clump nearest its own centre (relative to its size) shades this pixel.
            let mut best: Option<(f32, f32, f32)> = None;
            for &(kx, ky, r) in &clumps {
                let (dx, dy) = ((px - kx) / r, (py - ky) / r);
                let d = (dx * dx + dy * dy).sqrt();
                if d < 1.0 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, dx, dy));
                }
            }
            if let Some((_, dx, dy)) = best {
                // Light from the upper left; lower parts of the crown are darker.
                let lit = -(dx * 0.6 + dy * 0.8);
                let v = 0.5 + lit * 0.45 - (py - cy) / (ry * 2.5) + rng.range(-0.18, 0.18);
                let tone = (v * 4.0).floor().clamp(0.0, 3.0) as u8 + 1;
                c[y][x] = tone;
            }
        }
    }
}

fn trunk(c: &mut Canvas, x0: f32, top: usize, bottom: usize, w: f32) {
    for y in top..=bottom.min(SPRITE_H as usize - 1) {
        for x in 0..SPRITE_W as usize {
            let px = x as f32 + 0.5;
            if (px - x0).abs() < w / 2.0 && c[y][x] == 0 {
                c[y][x] = if px < x0 { 6 } else { 5 };
            }
        }
    }
}

fn outline(c: &mut Canvas) {
    let snapshot = *c;
    let h = SPRITE_H as usize;
    let w = SPRITE_W as usize;
    for y in 0..h {
        for x in 0..w {
            let v = snapshot[y][x];
            if !(1..=4).contains(&v) {
                continue;
            }
            let empty = |xx: i32, yy: i32| -> bool {
                if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                    return true;
                }
                snapshot[yy as usize][xx as usize] == 0
            };
            // Dark outline on the shadow side (right, bottom), softer on the lit side.
            if empty(x as i32 + 1, y as i32) || empty(x as i32, y as i32 + 1) {
                c[y][x] = 1;
            } else if (empty(x as i32 - 1, y as i32) || empty(x as i32, y as i32 - 1)) && v > 2 {
                c[y][x] = v - 1;
            }
        }
    }
}

fn draw(kind: u32, variant: u32) -> Canvas {
    let mut c: Canvas = [[0; SPRITE_W as usize]; SPRITE_H as usize];
    let mut rng = Rng(0x9E37_79B9 ^ (kind * 7919 + variant * 104_729 + 1));
    for _ in 0..4 {
        rng.next();
    }
    let mid = SPRITE_W as f32 / 2.0 + rng.range(-0.6, 0.6);
    let bottom = SPRITE_H as usize - 2;
    match kind {
        0 => {
            // Conifer: stacked, drooping tiers with jagged edges.
            let top = rng.range(0.0, 2.0);
            let base = bottom as f32 - rng.range(2.0, 3.5);
            let maxw = rng.range(4.0, 5.8);
            let tiers = 3.0 + (rng.next() % 2) as f32;
            for y in 0..SPRITE_H as usize {
                let py = y as f32 + 0.5;
                if py < top || py > base {
                    continue;
                }
                let t = (py - top) / (base - top);
                let tier = (t * tiers).fract();
                let half = maxw * t.powf(0.85) * (0.55 + 0.45 * tier) + rng.range(-0.4, 0.4);
                for x in 0..SPRITE_W as usize {
                    let dx = x as f32 + 0.5 - mid;
                    if dx.abs() <= half.max(0.5) {
                        let lit = -dx / half.max(1.0);
                        let v = 0.45 + lit * 0.35 + tier * 0.25 + rng.range(-0.15, 0.15);
                        c[y][x] = (v * 4.0).floor().clamp(0.0, 3.0) as u8 + 1;
                    }
                }
            }
            trunk(&mut c, mid, base as usize, bottom, 1.4);
        }
        3 => {
            // Acacia: a forked trunk under a flat, wide umbrella crown.
            let cy = rng.range(4.0, 6.0);
            let crown_bottom = (cy + 2.0) as usize;
            let fork = rng.range(9.0, 11.0) as usize;
            trunk(&mut c, mid, fork, bottom, 1.2);
            for y in crown_bottom..fork {
                let t = (fork - y) as f32 / (fork - crown_bottom).max(1) as f32;
                for (dir, spread) in [(-1.0, rng.range(2.0, 3.5)), (1.0, rng.range(2.0, 3.5))] {
                    let x = (mid + dir * spread * t) as usize;
                    if x < SPRITE_W as usize {
                        c[y][x] = 5;
                    }
                }
            }
            let clumps = 6 + (rng.next() % 3) as usize;
            crown_clumps(&mut c, &mut rng, mid, cy, 6.2, 1.8, clumps, 1.6, 2.6);
        }
        _ => {
            // Broadleaf and rainforest: rounded crowns of overlapping clumps.
            let rain = kind == 2;
            let (rx, ry) = if rain { (6.0, 4.6) } else { (rng.range(4.2, 5.4), rng.range(4.0, 5.0)) };
            let cy = if rain { rng.range(5.0, 6.0) } else { rng.range(6.0, 7.5) };
            let trunk_top = (cy + ry * 0.4) as usize;
            trunk(&mut c, mid, trunk_top, bottom, if rain { 2.0 } else { 1.5 });
            let clumps = 5 + (rng.next() % 4) as usize;
            crown_clumps(&mut c, &mut rng, mid, cy, rx, ry, clumps, 2.2, if rain { 3.8 } else { 3.3 });
        }
    }
    outline(&mut c);
    c
}

/// The atlas as RGBA8: `VARIANTS` sprites across, `KINDS` rows down.
pub fn tree_atlas() -> (u32, u32, Vec<u8>) {
    let aw = SPRITE_W * VARIANTS;
    let ah = SPRITE_H * KINDS;
    let mut out = vec![0u8; (aw * ah * 4) as usize];
    for kind in 0..KINDS {
        for variant in 0..VARIANTS {
            let c = draw(kind, variant);
            let mut rng = Rng(0x1234_5678 ^ (kind * 31 + variant * 977 + 7));
            let tint = [rng.range(0.9, 1.1), rng.range(0.92, 1.08), rng.range(0.9, 1.05)];
            for y in 0..SPRITE_H {
                for x in 0..SPRITE_W {
                    let v = c[y as usize][x as usize];
                    let i = (((kind * SPRITE_H + y) * aw + variant * SPRITE_W + x) * 4) as usize;
                    let rgba: [u8; 4] = match v {
                        0 => {
                            // Ground shadow, cast down and to the right of the trunk.
                            let (dx, dy) = (
                                (x as f32 + 0.5 - (SPRITE_W as f32 / 2.0 + 2.0)) / 4.6,
                                (y as f32 + 0.5 - (SPRITE_H as f32 - 1.2)) / 1.4,
                            );
                            if dx * dx + dy * dy < 1.0 { [0, 0, 0, 128] } else { [0, 0, 0, 0] }
                        }
                        1..=4 => {
                            let p = PALETTES[kind as usize][(v - 1) as usize];
                            let speck = if v >= 3 && rng.next() % 9 == 0 { 1.12 } else { 1.0 };
                            [
                                (p[0] as f32 * tint[0] * speck).min(255.0) as u8,
                                (p[1] as f32 * tint[1] * speck).min(255.0) as u8,
                                (p[2] as f32 * tint[2] * speck).min(255.0) as u8,
                                255,
                            ]
                        }
                        _ => {
                            let p = TRUNK[(v - 5) as usize];
                            [p[0], p[1], p[2], 255]
                        }
                    };
                    out[i..i + 4].copy_from_slice(&rgba);
                }
            }
        }
    }
    (aw, ah, out)
}
