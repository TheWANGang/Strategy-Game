//! Bakes the tree impostor sprites (ADR 0028 §4, brief 5.3).
//!
//!     cargo run --release --manifest-path worldgen/viewer/Cargo.toml --example bake_trees
//!
//! Simple 3D tree models (tiered conifers, lumpy broadleaf crowns) are ray-cast with the game's
//! orthographic camera (pitch 36°) from 8 yaw angles, at several heights in art pixels, and
//! written as two RGBA atlases in `assets/trees/`:
//!
//! - `trees_mat.png`: r = material id (palette row + 1), g = tone (0.5 + steps × 0.125),
//!   a = coverage. Tone −1 marks the pixel rows tucked under an overlapping bough or lump,
//!   which is what makes a conifer read as tiers and a crown read as clusters.
//! - `trees_nrm.png`: view-space normal (x right, y up, z toward the camera) × 0.5 + 0.5.
//!
//! Layout: cell = 32×32 px; column = yaw angle (8); row = species × size tier.
//! The tree's ground point sits at pixel (16, BASE_ROW) of its cell.
//! Keep `SPECIES`, `TIERS`, `CELL` and `BASE_ROW` in step with `trees.wgsl`.
//!
//! The atlases are meant to be touched up by hand afterwards (orphan pixels, a lit pixel on
//! a bough tip). Re-baking overwrites them.

use glam::{Vec2, Vec3};

const CELL: usize = 32;
const BASE_ROW: f32 = 30.0;
const ANGLES: usize = 8;
/// Sprite heights in art pixels, ground to top.
const TIERS: [usize; 7] = [4, 6, 8, 11, 16, 22, 30];
const SS: usize = 4; // supersamples per axis
const PITCH_DEG: f32 = 36.0;

const MAT_CONIFER: u8 = 11;
const MAT_BROADLEAF: u8 = 12;
const MAT_BARK: u8 = 14;

#[derive(Clone, Copy)]
enum Species {
    Spruce,
    Pine,
    Oak,
    Elm,
}
const SPECIES: [Species; 4] = [Species::Spruce, Species::Pine, Species::Oak, Species::Elm];

#[derive(Clone, Copy, Default)]
struct Hit {
    t: f32,
    n: Vec3,
    mat: u8,
    lump: u8,
}

struct Lump {
    c: Vec3,
    r: f32,
}

struct Model {
    species: Species,
    lumps: Vec<Lump>,
    trunk_top: f32,
    trunk_r: f32,
    height: f32,
}

fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h >> 8) as f32 / 16_777_216.0
}

fn model(species: Species) -> Model {
    let mut lumps = Vec::new();
    match species {
        Species::Oak => {
            lumps.push(Lump {
                c: Vec3::new(0.0, 0.64, 0.0),
                r: 0.24,
            });
            for k in 0..9u32 {
                let a = k as f32 / 9.0 * std::f32::consts::TAU + hash(k, 1) * 0.5;
                let rad = 0.15 + hash(k, 2) * 0.08;
                let y = 0.48 + hash(k, 3) * 0.32;
                lumps.push(Lump {
                    c: Vec3::new(a.cos() * rad, y, a.sin() * rad),
                    r: 0.13 + hash(k, 4) * 0.06,
                });
            }
            Model {
                species,
                lumps,
                trunk_top: 0.5,
                trunk_r: 0.045,
                height: 0.92,
            }
        }
        Species::Elm => {
            for k in 0..10u32 {
                let a = k as f32 * 2.4;
                let y = 0.42 + k as f32 / 9.0 * 0.46;
                let rad = 0.16 * (1.0 - (y - 0.62).abs() * 1.6).max(0.2);
                lumps.push(Lump {
                    c: Vec3::new(a.cos() * rad, y, a.sin() * rad),
                    r: 0.13 + hash(k, 7) * 0.05,
                });
            }
            Model {
                species,
                lumps,
                trunk_top: 0.5,
                trunk_r: 0.04,
                height: 1.02,
            }
        }
        Species::Spruce => Model {
            species,
            lumps,
            trunk_top: 0.16,
            trunk_r: 0.035,
            height: 1.0,
        },
        Species::Pine => Model {
            species,
            lumps,
            trunk_top: 0.26,
            trunk_r: 0.03,
            height: 1.0,
        },
    }
}

/// Conifer tiers: (bottom y, height, base radius, jag phase).
fn tiers(species: Species) -> Vec<(f32, f32, f32, f32)> {
    match species {
        Species::Spruce => (0..6)
            .map(|i| {
                let f = i as f32 / 6.0;
                (
                    0.10 + f * 0.78,
                    0.30 - f * 0.08,
                    0.34 * (1.0 - f * 0.86) + 0.03,
                    i as f32 * 1.7,
                )
            })
            .collect(),
        _ => (0..4)
            .map(|i| {
                let f = i as f32 / 4.0;
                (
                    0.22 + f * 0.62,
                    0.26,
                    0.22 * (1.0 - f * 0.7) + 0.03,
                    i as f32 * 2.3,
                )
            })
            .collect(),
    }
}

/// Inside test for a conifer at point p; returns the tier index if inside.
fn conifer_at(tiers: &[(f32, f32, f32, f32)], p: Vec3) -> Option<u8> {
    let d = Vec2::new(p.x, p.z).length();
    let ang = p.z.atan2(p.x);
    // Top tier wins when tiers overlap, so lower tiers read as tucked under.
    for (i, &(y0, h, r0, ph)) in tiers.iter().enumerate().rev() {
        if p.y < y0 || p.y > y0 + h {
            continue;
        }
        let k = 1.0 - (p.y - y0) / h;
        let jag = 0.78 + 0.22 * (ang * 3.5 + ph).cos().abs();
        // Boughs droop: the skirt is widest a little above its lower edge.
        let skirt = (k * 1.25).min(1.0);
        if d < r0 * skirt * jag * k.powf(0.15) {
            return Some(i as u8);
        }
    }
    None
}

fn trace(m: &Model, tiers: &[(f32, f32, f32, f32)], o: Vec3, dir: Vec3) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    let mut consider = |h: Hit| {
        if best.is_none_or(|b| h.t < b.t) {
            best = Some(h);
        }
    };
    // Trunk: vertical cylinder.
    {
        let (ox, oz, dx, dz) = (o.x, o.z, dir.x, dir.z);
        let a = dx * dx + dz * dz;
        let b = 2.0 * (ox * dx + oz * dz);
        let c = ox * ox + oz * oz - m.trunk_r * m.trunk_r;
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 && a > 1e-6 {
            let t = (-b - disc.sqrt()) / (2.0 * a);
            let p = o + dir * t;
            if t > 0.0 && p.y >= 0.0 && p.y <= m.trunk_top {
                consider(Hit {
                    t,
                    n: Vec3::new(p.x, 0.0, p.z).normalize(),
                    mat: MAT_BARK,
                    lump: 255,
                });
            }
        }
    }
    match m.species {
        Species::Oak | Species::Elm => {
            for (i, l) in m.lumps.iter().enumerate() {
                let oc = o - l.c;
                let b = oc.dot(dir);
                let c = oc.dot(oc) - l.r * l.r;
                let disc = b * b - c;
                if disc >= 0.0 {
                    let t = -b - disc.sqrt();
                    if t > 0.0 {
                        let p = o + dir * t;
                        let n = ((p - l.c) / l.r + Vec3::Y * 0.25).normalize();
                        consider(Hit {
                            t,
                            n,
                            mat: MAT_BROADLEAF,
                            lump: i as u8,
                        });
                    }
                }
            }
        }
        Species::Spruce | Species::Pine => {
            // March through the bounding box.
            let mut t = 0.0;
            while t < 4.0 {
                let p = o + dir * t;
                if let Some(i) = conifer_at(tiers, p) {
                    let radial = Vec3::new(p.x, 0.0, p.z).normalize_or_zero();
                    let n = (radial + Vec3::Y * 0.75).normalize();
                    consider(Hit {
                        t,
                        n,
                        mat: MAT_CONIFER,
                        lump: i,
                    });
                    break;
                }
                t += 0.004;
            }
        }
    }
    best
}

struct Px {
    mat: u8,
    tone: f32,
    n: Vec3,
    lump: u8,
    depth: f32,
}

fn bake_cell(m: &Model, tier_px: usize, angle: usize) -> Vec<Option<Px>> {
    let tiers = tiers(m.species);
    let yaw = angle as f32 * std::f32::consts::FRAC_PI_4;
    let pitch = PITCH_DEG.to_radians();
    // View basis: camera looks down at `pitch`, from yaw.
    let fwd = Vec3::new(
        yaw.sin() * pitch.cos(),
        -pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let right = Vec3::new(yaw.cos(), 0.0, yaw.sin());
    let up = right.cross(fwd).normalize();
    let up = if up.y < 0.0 { -up } else { up };
    let right = fwd.cross(up).normalize();
    // Projected height of the tree (ground to top) in screen-up units.
    let proj_h = m.height * up.y;
    let px_size = proj_h / tier_px as f32; // model units per art pixel

    let mut out: Vec<Option<Px>> = (0..CELL * CELL).map(|_| None).collect();
    for py in 0..CELL {
        for px in 0..CELL {
            let mut hits = Vec::new();
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = px as f32 + (sx as f32 + 0.5) / SS as f32 - CELL as f32 * 0.5;
                    let fy = BASE_ROW - (py as f32 + (sy as f32 + 0.5) / SS as f32) + 0.5;
                    let o = right * (fx * px_size) + up * (fy * px_size) - fwd * 3.0;
                    if let Some(h) = trace(m, &tiers, o, fwd) {
                        hits.push(h);
                    }
                }
            }
            // A little fat at small sizes so silhouettes don't break up.
            let need = if tier_px <= 8 {
                SS * SS * 5 / 16
            } else {
                SS * SS * 7 / 16
            };
            if hits.len() < need.max(1) {
                continue;
            }
            let leaf = hits.iter().filter(|h| h.mat != MAT_BARK).count();
            let mat = if leaf * 2 >= hits.len() {
                hits.iter().find(|h| h.mat != MAT_BARK).unwrap().mat
            } else {
                MAT_BARK
            };
            let mut counts = [0usize; 256];
            for h in hits.iter().filter(|h| h.mat == mat) {
                counts[h.lump as usize] += 1;
            }
            let lump = (0..256).max_by_key(|&i| counts[i]).unwrap() as u8;
            let sel: Vec<&Hit> = hits.iter().filter(|h| h.mat == mat).collect();
            let n_world: Vec3 = sel.iter().map(|h| h.n).sum::<Vec3>().normalize_or_zero();
            let depth = sel.iter().map(|h| h.t).sum::<f32>() / sel.len() as f32;
            // View-space normal.
            let n = Vec3::new(n_world.dot(right), n_world.dot(up), -n_world.dot(fwd))
                .normalize_or_zero();
            out[py * CELL + px] = Some(Px {
                mat,
                tone: 0.0,
                n,
                lump,
                depth,
            });
        }
    }

    // Orphan cleanup: a pixel with at most one opaque 4-neighbour is noise, not a shape.
    if tier_px >= 8 {
        let snapshot: Vec<bool> = out.iter().map(|p| p.is_some()).collect();
        for y in 0..CELL {
            for x in 0..CELL {
                if !snapshot[y * CELL + x] {
                    continue;
                }
                let mut nb = 0;
                for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < CELL
                        && (ny as usize) < CELL
                        && snapshot[ny as usize * CELL + nx as usize]
                    {
                        nb += 1;
                    }
                }
                if nb <= 1 {
                    out[y * CELL + x] = None;
                }
            }
        }
    }

    // Tuck shading: directly below a different, nearer lump, step one shade down.
    if tier_px >= 6 {
        for y in (1..CELL).rev() {
            for x in 0..CELL {
                let (above, here) = (y - 1, y);
                let a = out[above * CELL + x]
                    .as_ref()
                    .map(|p| (p.lump, p.depth, p.mat));
                if let (Some((al, ad, am)), Some(p)) = (a, out[here * CELL + x].as_mut())
                    && p.mat != MAT_BARK
                    && am != MAT_BARK
                    && al != p.lump
                    && ad < p.depth
                {
                    p.tone = -1.0;
                }
            }
        }
    }
    out
}

fn write_png(path: &std::path::Path, w: usize, h: usize, rgba: &[u8]) {
    let file = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

fn main() {
    let w = CELL * ANGLES;
    let h = CELL * SPECIES.len() * TIERS.len();
    let mut mat_px = vec![0u8; w * h * 4];
    let mut nrm_px = vec![0u8; w * h * 4];
    for (si, &sp) in SPECIES.iter().enumerate() {
        let m = model(sp);
        for (ti, &tier) in TIERS.iter().enumerate() {
            for a in 0..ANGLES {
                let cell = bake_cell(&m, tier, a);
                let (cx, cy) = (a * CELL, (si * TIERS.len() + ti) * CELL);
                for y in 0..CELL {
                    for x in 0..CELL {
                        if let Some(p) = &cell[y * CELL + x] {
                            let i = ((cy + y) * w + cx + x) * 4;
                            mat_px[i] = p.mat;
                            mat_px[i + 1] = ((0.5 + p.tone * 0.125) * 255.0).round() as u8;
                            mat_px[i + 3] = 255;
                            let n = p.n * 0.5 + Vec3::splat(0.5);
                            nrm_px[i] = (n.x * 255.0).round() as u8;
                            nrm_px[i + 1] = (n.y * 255.0).round() as u8;
                            nrm_px[i + 2] = (n.z * 255.0).round() as u8;
                            nrm_px[i + 3] = 255;
                        }
                    }
                }
            }
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/trees");
    std::fs::create_dir_all(&dir).unwrap();
    write_png(&dir.join("trees_mat.png"), w, h, &mat_px);
    write_png(&dir.join("trees_nrm.png"), w, h, &nrm_px);
    println!("wrote {}x{} tree atlases to {}", w, h, dir.display());
}
