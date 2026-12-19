//! Bakes the tree impostor sprites (ADR 0028 §4, brief 5.3).
//!
//!     cargo run --release --manifest-path worldgen/viewer/Cargo.toml --example bake_trees
//!
//! Trees are grown, not drawn: broadleaves by space colonization (Runions, Lane and
//! Prusinkiewicz 2007) inside a species crown envelope, with pipe-model branch radii and the
//! twig tips clustered into leaf clumps; conifers as a leader with whorls of drooping branch
//! pads (Rauh's and Massart's architectural models). Each tree is ray-cast with the game's
//! orthographic camera (pitch 36°) from 8 yaw angles, at several heights in art pixels, and
//! written as two RGBA atlases in `assets/trees/`:
//!
//! - `trees_mat.png`: r = material id (palette row + 1), g = tone (0.5 + steps × 0.125),
//!   a = coverage. Foliage is written as conifer (11) or broadleaf (12); the shader swaps in
//!   the stand's species ramp. Bark keeps its own id (bark, or birch bark).
//!   Tone carries crown occlusion (deep inside the crown is darker) and a one-step tuck
//!   under a nearer clump, which is what makes a crown read as clusters and a spruce as tiers.
//! - `trees_nrm.png`: view-space normal (x right, y up, z toward the camera) × 0.5 + 0.5.
//!   Two scales: mostly the whole crown's envelope, so a tree lights as one volume, plus the
//!   clump's own sphere, so it breaks into lit and shaded clusters.
//!
//! Layout: cell = 40×40 px; column = yaw angle (8); row = species × size tier.
//! The tree's ground point sits at pixel (20, BASE_ROW) of its cell.
//! Keep `SPECIES`, `TIERS`, `CELL` and `BASE_ROW` in step with `trees.wgsl` (`atlas_row`).

use glam::Vec3;

const CELL: usize = 40;
const BASE_ROW: f32 = 37.0;
const ANGLES: usize = 8;
/// Sprite heights in art pixels, ground to top.
const TIERS: [usize; 7] = [4, 6, 8, 11, 16, 22, 30];
const SS: usize = 4; // supersamples per axis
const PITCH_DEG: f32 = 36.0;

const MAT_CONIFER: u8 = 11;
const MAT_BROADLEAF: u8 = 12;
const MAT_BARK: u8 = 14;
const MAT_BIRCH_BARK: u8 = 28;

/// Atlas rows, in order.
#[derive(Clone, Copy, Debug)]
enum Species {
    Spruce,
    Fir,
    Pine,
    Larch,
    Oak,
    Beech,
    Birch,
    Willow,
    Umbrella,
    Poplar,
}
const SPECIES: [Species; 10] = [
    Species::Spruce,
    Species::Fir,
    Species::Pine,
    Species::Larch,
    Species::Oak,
    Species::Beech,
    Species::Birch,
    Species::Willow,
    Species::Umbrella,
    Species::Poplar,
];

// ------------------------------------------------------------------------------- random

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / 16_777_216.0
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
    fn unit(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            let l = v.length_squared();
            if l > 0.01 && l <= 1.0 {
                return v / l.sqrt();
            }
        }
    }
}

// ------------------------------------------------------------------------------- model

/// An ellipsoid: leaf clump, branch segment or trunk piece.
struct Prim {
    c: Vec3,
    r: Vec3,
    mat: u8,
    /// Clump id (tuck shading); −1 for wood.
    grp: i32,
    /// Crown envelope, for the crown-scale normal and occlusion.
    ec: Vec3,
    er: Vec3,
    /// Weight of the envelope normal (0 = wood: own normal only).
    w: f32,
}

struct Model {
    prims: Vec<Prim>,
    height: f32,
}

fn wood(prims: &mut Vec<Prim>, a: Vec3, b: Vec3, ra: f32, rb: f32, mat: u8) {
    let len = (b - a).length();
    let n = ((len / (ra.min(rb) * 1.2)) as usize + 1).max(2);
    for k in 0..n {
        let t = k as f32 / (n - 1) as f32;
        let r = ra + (rb - ra) * t;
        prims.push(Prim {
            c: a + (b - a) * t,
            r: Vec3::splat(r),
            mat,
            grp: -1,
            ec: Vec3::ZERO,
            er: Vec3::ONE,
            w: 0.0,
        });
    }
}

/// Space colonization: grows a branching skeleton toward attraction points that fill the
/// crown envelope. Returns node positions and parents.
#[allow(clippy::too_many_arguments)]
fn colonize(
    env: &dyn Fn(Vec3) -> bool,
    n_pts: usize,
    root_dir: Vec3,
    rng: &mut Rng,
    d_inf: f32,
    d_kill: f32,
    step: f32,
    tropism: Vec3,
) -> (Vec<Vec3>, Vec<usize>) {
    let mut pts = Vec::with_capacity(n_pts);
    while pts.len() < n_pts {
        let p = Vec3::new(
            rng.range(-1.0, 1.0) * 0.7,
            rng.range(-1.0, 1.0) * 0.6 + 0.6,
            rng.range(-1.0, 1.0) * 0.7,
        );
        if env(p) {
            pts.push(p);
        }
    }
    let mut nodes = vec![Vec3::ZERO];
    let mut parent = vec![usize::MAX];
    // The stem grows straight until it reaches the crown.
    let d = root_dir.normalize();
    while nodes.len() < 60 {
        let last = *nodes.last().unwrap();
        if pts.iter().any(|p| p.distance(last) < d_inf) {
            break;
        }
        nodes.push(last + d * step);
        parent.push(nodes.len() - 2);
    }
    let mut alive = vec![true; pts.len()];
    for _ in 0..140 {
        let mut pull: Vec<Vec3> = vec![Vec3::ZERO; nodes.len()];
        let mut any = false;
        for (p, _) in pts.iter().zip(&alive).filter(|(_, a)| **a) {
            let (mut best, mut bd) = (0, f32::INFINITY);
            for (k, n) in nodes.iter().enumerate() {
                let dd = n.distance_squared(*p);
                if dd < bd {
                    bd = dd;
                    best = k;
                }
            }
            if bd < d_inf * d_inf {
                pull[best] += (*p - nodes[best]).normalize_or_zero();
                any = true;
            }
        }
        if !any {
            break;
        }
        let mut added = 0;
        let count = nodes.len();
        for k in 0..count {
            if pull[k] == Vec3::ZERO {
                continue;
            }
            let v = (pull[k].normalize_or_zero() + tropism).normalize_or_zero();
            let np = nodes[k] + v * step;
            if nodes.iter().any(|n| n.distance(np) < step * 0.4) {
                continue;
            }
            nodes.push(np);
            parent.push(k);
            added += 1;
        }
        for (p, a) in pts.iter().zip(alive.iter_mut()) {
            if *a && nodes[count..].iter().any(|n| n.distance(*p) < d_kill) {
                *a = false;
            }
        }
        if added == 0 {
            break;
        }
    }
    (nodes, parent)
}

/// Pipe model: a branch's cross-section is the sum of its children's (Shinozaki 1964), with
/// Murray-style exponent.
fn pipe_radii(parent: &[usize], tip: f32, exp: f32) -> Vec<f32> {
    let n = parent.len();
    let mut sum = vec![0.0f32; n];
    let mut has_kid = vec![false; n];
    let mut r = vec![tip; n];
    // Children always come after their parent, so a reverse sweep sees every child first.
    for i in (0..n).rev() {
        r[i] = if has_kid[i] {
            sum[i].powf(1.0 / exp)
        } else {
            tip
        };
        let p = parent[i];
        if p != usize::MAX {
            sum[p] += r[i].powf(exp);
            has_kid[p] = true;
        }
    }
    r
}

fn kmeans(x: &[Vec3], k: usize, rng: &mut Rng) -> (Vec<Vec3>, Vec<usize>) {
    let mut c: Vec<Vec3> = (0..k)
        .map(|_| x[(rng.next() * x.len() as f32) as usize % x.len()])
        .collect();
    let mut lab = vec![0; x.len()];
    for _ in 0..12 {
        for (i, p) in x.iter().enumerate() {
            lab[i] = (0..k)
                .min_by(|&a, &b| {
                    p.distance_squared(c[a])
                        .total_cmp(&p.distance_squared(c[b]))
                })
                .unwrap();
        }
        for (j, cj) in c.iter_mut().enumerate() {
            let (s, n) = x
                .iter()
                .zip(&lab)
                .filter(|(_, l)| **l == j)
                .fold((Vec3::ZERO, 0), |(s, n), (p, _)| (s + *p, n + 1));
            if n > 0 {
                *cj = s / n as f32;
            }
        }
    }
    (c, lab)
}

/// A broadleaf crown recipe.
#[derive(Clone, Copy)]
struct Broad {
    env_c: Vec3,
    env_r: Vec3,
    /// Height where the crown starts.
    base: f32,
    n_pts: usize,
    clumps: usize,
    clump_r: f32,
    trunk_r: f32,
    /// Upward pull on growth.
    trop: f32,
    /// Vertical squash of the clumps.
    flat: f32,
    /// Extra sub-lumps per clump.
    sub: usize,
    env_w: f32,
    d_inf: f32,
    bark: u8,
}

const BROAD: Broad = Broad {
    env_c: Vec3::new(0.0, 0.62, 0.0),
    env_r: Vec3::new(0.3, 0.3, 0.3),
    base: 0.4,
    n_pts: 380,
    clumps: 12,
    clump_r: 0.075,
    trunk_r: 0.04,
    trop: 0.15,
    flat: 0.85,
    sub: 2,
    env_w: 0.6,
    d_inf: 0.22,
    bark: MAT_BARK,
};

fn broadleaf(s: Broad, rng: &mut Rng) -> Model {
    let ph = rng.range(0.0, 6.0);
    let env = move |p: Vec3| {
        let q = (p - s.env_c) / s.env_r;
        let a = q.z.atan2(q.x);
        let lump = 1.0 + 0.12 * (a * 3.0 + ph).sin() * (q.y * 4.0).cos();
        q.length_squared() < lump * lump
    };
    let (nodes, parent) = colonize(
        &env,
        s.n_pts,
        Vec3::Y,
        rng,
        s.d_inf,
        0.05,
        0.03,
        Vec3::new(0.0, s.trop, 0.0),
    );
    let mut r = pipe_radii(&parent, 0.0028, 2.4);
    let k = s.trunk_r / r[0].max(1e-6);
    r.iter_mut().for_each(|v| *v *= k);
    let mut prims = Vec::new();
    for i in 1..nodes.len() {
        if r[i] > 0.008 {
            wood(
                &mut prims,
                nodes[parent[i]],
                nodes[i],
                r[parent[i]],
                r[i],
                s.bark,
            );
        }
    }
    let twig: Vec<Vec3> = nodes
        .iter()
        .zip(&r)
        .filter(|(n, rr)| **rr < 0.012 && n.y > s.base * 0.9)
        .map(|(n, _)| *n)
        .collect();
    let kc = s.clumps.min(twig.len()).max(1);
    let (centres, lab) = if twig.is_empty() {
        (vec![s.env_c], vec![])
    } else {
        kmeans(&twig, kc, rng)
    };
    let er = s.env_r * 1.05;
    for (j, c) in centres.iter().enumerate() {
        let members: Vec<Vec3> = twig
            .iter()
            .zip(&lab)
            .filter(|(_, l)| **l == j)
            .map(|(p, _)| *p)
            .collect();
        if members.is_empty() && !twig.is_empty() {
            continue;
        }
        let spread = if members.len() > 1 {
            (members.iter().map(|m| m.distance_squared(*c)).sum::<f32>() / members.len() as f32)
                .sqrt()
        } else {
            0.0
        };
        let rad = s.clump_r * rng.range(0.8, 1.2) + spread * 0.6;
        let leaf = |c: Vec3, r: Vec3| Prim {
            c,
            r,
            mat: MAT_BROADLEAF,
            grp: j as i32,
            ec: s.env_c,
            er,
            w: s.env_w,
        };
        prims.push(leaf(*c, Vec3::new(rad, rad * s.flat, rad)));
        for _ in 0..s.sub {
            let off = rng.unit();
            prims.push(leaf(*c + off * rad * 0.55, Vec3::splat(rad * 0.6)));
        }
    }
    let height = prims
        .iter()
        .map(|p| p.c.y + p.r.y)
        .fold(0.0f32, f32::max)
        .max(nodes.iter().map(|n| n.y).fold(0.0, f32::max));
    Model { prims, height }
}

/// A conifer recipe: leader and whorls of drooping branch pads.
#[derive(Clone, Copy)]
struct Coni {
    trunk_r: f32,
    tiers: usize,
    base: f32,
    radius: f32,
    branches: usize,
    pads: usize,
    droop: f32,
    pad_r: f32,
    pad_flat: f32,
    taper: f32,
    gap: f32,
    env_w: f32,
}

const CONI: Coni = Coni {
    trunk_r: 0.022,
    tiers: 10,
    base: 0.06,
    radius: 0.3,
    branches: 7,
    pads: 3,
    droop: 0.35,
    pad_r: 0.055,
    pad_flat: 0.55,
    taper: 0.95,
    gap: 0.12,
    env_w: 0.35,
};

fn conifer(s: Coni, rng: &mut Rng) -> Model {
    let mut prims = Vec::new();
    wood(
        &mut prims,
        Vec3::ZERO,
        Vec3::new(0.0, 0.97, 0.0),
        s.trunk_r,
        0.006,
        MAT_BARK,
    );
    let mut g = 0;
    for t in 0..s.tiers {
        let f = t as f32 / (s.tiers - 1) as f32;
        let y = s.base + f * (0.95 - s.base) + rng.range(-0.02, 0.02);
        let rr = (s.radius * (1.0 - f).powf(s.taper) + 0.03) * rng.range(0.85, 1.15);
        let nb = s.branches - usize::from(f > 0.6);
        let ph = rng.range(0.0, std::f32::consts::TAU);
        let ec = Vec3::new(0.0, y - 0.02, 0.0);
        let er = Vec3::new(rr * 1.6 + 0.08, 0.3, rr * 1.6 + 0.08);
        for b in 0..nb {
            if rng.next() < s.gap {
                continue;
            }
            let a = ph + b as f32 / nb as f32 * std::f32::consts::TAU + rng.range(-0.3, 0.3);
            let rb = rr * rng.range(0.75, 1.15);
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            for k in 0..s.pads {
                let sk = (k + 1) as f32 / s.pads as f32;
                let pos = Vec3::new(0.0, y, 0.0) + d * rb * sk * 0.85
                    - Vec3::Y * (s.droop * sk * sk * rb);
                let pr = s.pad_r * (1.15 - 0.4 * sk) * (0.6 + 0.6 * (1.0 - f));
                prims.push(Prim {
                    c: pos,
                    r: Vec3::new(pr * 1.3, pr * s.pad_flat, pr * 1.3),
                    mat: MAT_CONIFER,
                    grp: g,
                    ec,
                    er,
                    w: s.env_w,
                });
            }
            g += 1;
        }
    }
    prims.push(Prim {
        c: Vec3::new(0.0, 0.97, 0.0),
        r: Vec3::splat(0.03),
        mat: MAT_CONIFER,
        grp: g,
        ec: Vec3::new(0.0, 0.95, 0.0),
        er: Vec3::splat(0.05),
        w: 0.35,
    });
    Model {
        prims,
        height: 1.02,
    }
}

fn model(sp: Species) -> Model {
    let mut rng = Rng::new(1 + sp as u64 * 7919);
    let v3 = Vec3::new;
    match sp {
        Species::Spruce => conifer(CONI, &mut rng),
        Species::Fir => conifer(
            Coni {
                tiers: 8,
                base: 0.1,
                radius: 0.32,
                branches: 6,
                droop: 0.06,
                pad_r: 0.06,
                pad_flat: 0.35,
                taper: 1.2,
                gap: 0.18,
                ..CONI
            },
            &mut rng,
        ),
        Species::Larch => conifer(
            Coni {
                trunk_r: 0.02,
                tiers: 8,
                base: 0.12,
                radius: 0.26,
                branches: 6,
                droop: 0.2,
                gap: 0.2,
                pad_flat: 0.8,
                ..CONI
            },
            &mut rng,
        ),
        // A mature Scots pine: bare bole, flat-topped crown of a few clumps.
        Species::Pine => broadleaf(
            Broad {
                env_c: v3(0.04, 0.82, 0.0),
                env_r: v3(0.26, 0.14, 0.26),
                base: 0.64,
                n_pts: 240,
                clumps: 8,
                clump_r: 0.06,
                trunk_r: 0.03,
                trop: 0.1,
                flat: 0.6,
                env_w: 0.6,
                ..BROAD
            },
            &mut rng,
        ),
        Species::Oak => broadleaf(
            Broad {
                env_c: v3(0.0, 0.66, 0.0),
                env_r: v3(0.34, 0.3, 0.34),
                base: 0.38,
                n_pts: 420,
                clumps: 12,
                clump_r: 0.08,
                trunk_r: 0.05,
                trop: 0.1,
                d_inf: 0.26,
                ..BROAD
            },
            &mut rng,
        ),
        Species::Beech => broadleaf(
            Broad {
                env_c: v3(0.0, 0.66, 0.0),
                env_r: v3(0.32, 0.34, 0.32),
                base: 0.32,
                n_pts: 440,
                clumps: 15,
                clump_r: 0.07,
                trunk_r: 0.04,
                flat: 0.7,
                sub: 3,
                env_w: 0.7,
                ..BROAD
            },
            &mut rng,
        ),
        Species::Birch => broadleaf(
            Broad {
                env_c: v3(0.0, 0.62, 0.0),
                env_r: v3(0.17, 0.36, 0.17),
                base: 0.3,
                n_pts: 260,
                clumps: 11,
                clump_r: 0.045,
                trunk_r: 0.022,
                trop: 0.35,
                flat: 1.1,
                sub: 1,
                env_w: 0.45,
                bark: MAT_BIRCH_BARK,
                ..BROAD
            },
            &mut rng,
        ),
        Species::Willow => broadleaf(
            Broad {
                env_c: v3(0.0, 0.5, 0.0),
                env_r: v3(0.38, 0.32, 0.38),
                base: 0.25,
                n_pts: 420,
                clumps: 14,
                clump_r: 0.085,
                trunk_r: 0.055,
                trop: -0.15,
                flat: 1.05,
                env_w: 0.7,
                ..BROAD
            },
            &mut rng,
        ),
        Species::Umbrella => broadleaf(
            Broad {
                env_c: v3(0.0, 0.82, 0.0),
                env_r: v3(0.4, 0.11, 0.4),
                base: 0.65,
                n_pts: 360,
                clumps: 11,
                clump_r: 0.065,
                trunk_r: 0.04,
                trop: 0.0,
                flat: 0.55,
                env_w: 0.65,
                ..BROAD
            },
            &mut rng,
        ),
        Species::Poplar => broadleaf(
            Broad {
                env_c: v3(0.0, 0.56, 0.0),
                env_r: v3(0.12, 0.42, 0.12),
                base: 0.14,
                n_pts: 240,
                clumps: 10,
                clump_r: 0.05,
                trunk_r: 0.025,
                trop: 0.6,
                flat: 1.3,
                sub: 1,
                env_w: 0.75,
                ..BROAD
            },
            &mut rng,
        ),
    }
}

// ------------------------------------------------------------------------------- bake

struct Px {
    mat: u8,
    tone: f32,
    n: Vec3,
    lump: i32,
    depth: f32,
}

struct Sample {
    t: f32,
    prim: usize,
}

fn bake_cell(m: &Model, tier_px: usize, angle: usize) -> Vec<Option<Px>> {
    let yaw = angle as f32 * std::f32::consts::FRAC_PI_4;
    let pitch = PITCH_DEG.to_radians();
    let fwd = Vec3::new(
        yaw.sin() * pitch.cos(),
        -pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let right = Vec3::new(yaw.cos(), 0.0, yaw.sin());
    let up = right.cross(fwd).normalize();
    let up = if up.y < 0.0 { -up } else { up };
    let right = fwd.cross(up).normalize();
    let px_size = m.height * up.y / tier_px as f32; // model units per art pixel

    // Screen footprint of each primitive, for culling.
    let foot: Vec<(f32, f32, f32)> = m
        .prims
        .iter()
        .map(|p| {
            (
                p.c.dot(right) / px_size + CELL as f32 * 0.5,
                BASE_ROW + 0.5 - p.c.dot(up) / px_size,
                p.r.max_element() / px_size + 1.0,
            )
        })
        .collect();

    let mut out: Vec<Option<Px>> = (0..CELL * CELL).map(|_| None).collect();
    let mut cand = Vec::new();
    for py in 0..CELL {
        for px in 0..CELL {
            let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
            cand.clear();
            cand.extend(
                foot.iter()
                    .enumerate()
                    .filter(|(_, (fx, fy, fr))| {
                        (fx - cx).abs() < fr + 0.5 && (fy - cy).abs() < fr + 0.5
                    })
                    .map(|(i, _)| i),
            );
            if cand.is_empty() {
                continue;
            }
            let mut hits: Vec<Sample> = Vec::new();
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = px as f32 + (sx as f32 + 0.5) / SS as f32 - CELL as f32 * 0.5;
                    let fy = BASE_ROW - (py as f32 + (sy as f32 + 0.5) / SS as f32) + 0.5;
                    let o = right * (fx * px_size) + up * (fy * px_size) - fwd * 4.0;
                    let mut best = Sample {
                        t: f32::INFINITY,
                        prim: usize::MAX,
                    };
                    for &i in &cand {
                        let p = &m.prims[i];
                        let oc = (o - p.c) / p.r;
                        let d = fwd / p.r;
                        let a = d.dot(d);
                        let b = oc.dot(d);
                        let c = oc.dot(oc) - 1.0;
                        let disc = b * b - a * c;
                        if disc >= 0.0 {
                            let t = (-b - disc.sqrt()) / a;
                            if t > 0.0 && t < best.t {
                                best = Sample { t, prim: i };
                            }
                        }
                    }
                    if best.prim != usize::MAX {
                        hits.push(best);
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
            let is_wood = |s: &Sample| m.prims[s.prim].w == 0.0;
            let leaf = hits.iter().filter(|h| !is_wood(h)).count();
            let want_leaf = leaf * 2 >= hits.len();
            let sel: Vec<&Sample> = hits.iter().filter(|h| is_wood(h) != want_leaf).collect();
            let mat = m.prims[sel[0].prim].mat;
            let mut counts = std::collections::HashMap::new();
            for h in &sel {
                *counts.entry(m.prims[h.prim].grp).or_insert(0) += 1;
            }
            let lump = counts.into_iter().max_by_key(|&(g, c)| (c, -g)).unwrap().0;
            let (mut n_sum, mut occ_sum, mut depth) = (Vec3::ZERO, 0.0, 0.0);
            for h in &sel {
                let p = &m.prims[h.prim];
                let x = o_at(right, up, fwd, px, py, px_size) + fwd * h.t;
                let n_local = ((x - p.c) / (p.r * p.r)).normalize_or_zero();
                let n = if p.w > 0.0 {
                    let n_env = ((x - p.ec) / (p.er * p.er)).normalize_or_zero();
                    let q = ((x - p.ec) / p.er).length();
                    occ_sum += (1.0 - q).clamp(0.0, 1.0);
                    (n_env * p.w + n_local * (1.0 - p.w) + Vec3::Y * 0.15).normalize_or_zero()
                } else {
                    n_local
                };
                n_sum += n;
                depth += h.t;
            }
            let k = sel.len() as f32;
            let n_world = n_sum.normalize_or_zero();
            let n = Vec3::new(n_world.dot(right), n_world.dot(up), -n_world.dot(fwd))
                .normalize_or_zero();
            out[py * CELL + px] = Some(Px {
                mat,
                tone: -(occ_sum / k) * 1.6,
                n,
                lump,
                depth: depth / k,
            });
        }
    }

    // Orphan cleanup: a pixel with at most one opaque 4-neighbour is noise, not a shape.
    if tier_px >= 8 {
        let snap: Vec<bool> = out.iter().map(|p| p.is_some()).collect();
        for y in 0..CELL {
            for x in 0..CELL {
                if !snap[y * CELL + x] {
                    continue;
                }
                let nb = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .filter(|(dx, dy)| {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        nx >= 0
                            && ny >= 0
                            && (nx as usize) < CELL
                            && (ny as usize) < CELL
                            && snap[ny as usize * CELL + nx as usize]
                    })
                    .count();
                if nb <= 1 {
                    out[y * CELL + x] = None;
                }
            }
        }
    }

    // Tuck shading: directly below a different, nearer clump, step one shade down.
    if tier_px >= 6 {
        for y in (1..CELL).rev() {
            for x in 0..CELL {
                let a = out[(y - 1) * CELL + x]
                    .as_ref()
                    .map(|p| (p.lump, p.depth, p.mat));
                if let (Some((al, ad, am)), Some(p)) = (a, out[y * CELL + x].as_mut())
                    && p.lump >= 0
                    && al >= 0
                    && am == p.mat
                    && al != p.lump
                    && ad < p.depth
                {
                    p.tone -= 1.0;
                }
            }
        }
    }
    out
}

/// Ray origin at the centre of an art pixel (for normals; samples use their own origins).
fn o_at(right: Vec3, up: Vec3, fwd: Vec3, px: usize, py: usize, s: f32) -> Vec3 {
    let fx = px as f32 + 0.5 - CELL as f32 * 0.5;
    let fy = BASE_ROW - (py as f32 + 0.5) + 0.5;
    right * (fx * s) + up * (fy * s) - fwd * 4.0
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
        println!("{sp:?}: {} primitives", m.prims.len());
        for (ti, &tier) in TIERS.iter().enumerate() {
            for a in 0..ANGLES {
                let cell = bake_cell(&m, tier, a);
                let (cx, cy) = (a * CELL, (si * TIERS.len() + ti) * CELL);
                for y in 0..CELL {
                    for x in 0..CELL {
                        if let Some(p) = &cell[y * CELL + x] {
                            let i = ((cy + y) * w + cx + x) * 4;
                            mat_px[i] = p.mat;
                            let tone = p.tone.clamp(-4.0, 4.0);
                            mat_px[i + 1] = ((0.5 + tone * 0.125) * 255.0).round() as u8;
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
