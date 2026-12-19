//! The close view (ADR 0028): a piece of the world around the settlement, drawn in art
//! pixels. The ground, rivers, plants and hamlet come from the detail field and are the
//! same every time for a world; people, smoke and flood water move on top.
//!
//! Positions here are metres from the chunk's corner (x east, y up, z south), which keeps
//! numbers small enough for exact pixels.

pub mod field;
pub mod geom;
pub mod palette;
pub mod render;
#[cfg(not(target_arch = "wasm32"))]
pub mod snapshot;

use worldgen::detail::{self, Coarse, DetailChunk};
use worldgen::hamlet::{self, Hamlet};

use crate::world::World;

/// Side of the chunk, metres (one texel per metre).
pub const CHUNK_M: usize = 640;
/// People are drawn a little larger than life so they read at this pixel size.
pub const FIGURE_SCALE: f32 = 1.4;
/// Flood simulation cell, metres.
pub const FLOOD_CELL: f32 = 4.0;

/// Camera for the close view: an orthographic look at a point, from a fixed pitch.
#[derive(Debug, Clone, Copy)]
pub struct CloseCamera {
    pub target: glam::Vec3,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    /// Half the view's height, metres of ground: what the player asks for. The picture is
    /// drawn at the nearest zoom level (a fixed size of art pixel in metres).
    pub half_m: f32,
    /// Where the camera is turning to: a multiple of the turn step.
    pub yaw_goal: f32,
    /// Art pixel size the picture is shown at right now (metres); eases towards the level's,
    /// so a change of level is a quick zoom rather than a jump. 0 until first shown.
    pub shown_art: f32,
}

impl CloseCamera {
    /// The finest art pixel (metres): closer than this, pixels would show more detail than
    /// the shapes have.
    pub const FINEST_ART_M: f32 = 0.1;
    /// Zoom steps: art pixels of FINEST_ART_M times powers of this. Steps are small and
    /// the view eases between them, so zooming is continuous.
    pub const LEVEL_RATIO: f32 = 1.189_207_1; // 2^(1/4)
    pub const LEVELS: i32 = 48;
    /// The camera turns in steps of this many degrees.
    pub const TURN_STEP: f32 = 45.0;

    /// Art pixel size (metres) of the zoom level nearest to what is asked for, on a screen
    /// `h` pixels high with art pixels of `px` screen pixels.
    pub fn level_art(&self, h: f32, px: f32) -> f32 {
        let want = 2.0 * self.half_m * px / h.max(1.0);
        let k = ((want / Self::FINEST_ART_M).ln() / Self::LEVEL_RATIO.ln())
            .round()
            .clamp(0.0, Self::LEVELS as f32);
        Self::FINEST_ART_M * Self::LEVEL_RATIO.powf(k)
    }

    /// Keep the asked-for zoom within the levels, and ease the shown zoom and the turn.
    pub fn settle(&mut self, dt: f32, h: f32, px: f32) {
        let per = h.max(1.0) / (2.0 * px);
        let top = Self::FINEST_ART_M * Self::LEVEL_RATIO.powi(Self::LEVELS);
        self.half_m = self
            .half_m
            .clamp(Self::FINEST_ART_M * per * 0.84, top * per * 1.19);
        let art = self.level_art(h, px);
        if self.shown_art <= 0.0 {
            self.shown_art = art;
        }
        let k = (dt * 14.0).min(1.0);
        self.shown_art *= (art / self.shown_art).powf(k);
        if (self.shown_art / art - 1.0).abs() < 0.004 {
            self.shown_art = art;
        }
        // Low and scenic close up, steeper and more like a map far out, smoothly between.
        self.pitch_deg = Self::pitch_for(self.shown_art);
        self.yaw_deg += (self.yaw_goal - self.yaw_deg) * (dt * 12.0).min(1.0);
        if (self.yaw_goal - self.yaw_deg).abs() < 0.05 {
            self.yaw_deg = self.yaw_goal;
        }
    }

    /// Camera tilt (degrees above the horizon) for an art pixel of `art` metres.
    pub fn pitch_for(art: f32) -> f32 {
        let t = ((art.log2() - 0.4f32.log2()) / (40f32.log2() - 0.4f32.log2())).clamp(0.0, 1.0);
        32.0 + 24.0 * t * t * (3.0 - 2.0 * t)
    }

    /// Turn the goal to the nearest step from where the camera points now.
    pub fn snap_turn(&mut self) {
        self.yaw_goal = (self.yaw_deg / Self::TURN_STEP).round() * Self::TURN_STEP;
    }

    /// From the target towards the eye.
    pub fn eye_dir(&self) -> glam::Vec3 {
        let (y, p) = (self.yaw_deg.to_radians(), self.pitch_deg.to_radians());
        glam::Vec3::new(p.cos() * y.cos(), p.sin(), p.cos() * y.sin())
    }

    /// Move the target by a drag of `dx, dy` screen pixels of `m` metres each.
    pub fn pan_pixels(&mut self, dx: f32, dy: f32, m: f32) {
        let d = self.eye_dir();
        let right = glam::Vec3::Y.cross(d).normalize();
        let fwd = glam::Vec3::new(-d.x, 0.0, -d.z).normalize();
        let pitch = self.pitch_deg.to_radians().sin().max(0.2);
        self.target += right * (-dx * m) + fwd * (dy * m / pitch);
    }
}

/// What the view looks like right now: sun, wind and sky. Cosmetic only.
#[derive(Debug, Clone, Copy)]
pub struct Weather {
    /// Sun direction: compass bearing and height above the horizon, degrees.
    pub sun_bearing: f32,
    pub sun_height: f32,
    /// Wind direction (degrees) and strength (m/s).
    pub wind_bearing: f32,
    pub wind_speed: f32,
    /// 0 = clear sky, 1 = mostly cloud.
    pub clouds: f32,
    pub outlines: bool,
    /// Screen pixels per art pixel.
    pub pixel_px: u32,
    pub shadows: bool,
    /// Ground mist, 0 to 1.
    pub mist: f32,
    /// How fully pixels are put into the master palette, 0 to 1.
    pub palette: f32,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            sun_bearing: 300.0,
            sun_height: 35.0,
            wind_bearing: 60.0,
            wind_speed: 2.5,
            clouds: 0.0,
            outlines: true,
            pixel_px: 3,
            shadows: true,
            mist: 0.0,
            palette: 0.0,
        }
    }
}

impl Weather {
    pub fn sun_dir(&self) -> glam::Vec3 {
        let (b, h) = (self.sun_bearing.to_radians(), self.sun_height.to_radians());
        glam::Vec3::new(h.cos() * b.sin(), h.sin(), -h.cos() * b.cos()).normalize()
    }

    /// The wind now: a steady direction with slow gusts.
    pub fn wind_at(&self, t: f32) -> [f32; 2] {
        let gust = 1.0 + 0.35 * (t * 0.21).sin() + 0.15 * (t * 0.77 + 1.3).sin();
        let b = (self.wind_bearing + 12.0 * (t * 0.05).sin()).to_radians();
        let s = self.wind_speed * gust;
        [b.sin() * s, -b.cos() * s]
    }
}

/// Small fast random numbers for cosmetic motion.
#[derive(Debug, Clone)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed | 1)
    }

    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Doing {
    /// Following `route` towards its end.
    Walking,
    /// Standing or sitting by the fire.
    Resting,
    /// Hoeing a garden.
    Working,
}

#[derive(Debug, Clone)]
pub struct Person {
    pub pos: [f32; 2],
    pub facing: f32,
    pub doing: Doing,
    pub route: Vec<[f32; 2]>,
    pub until: f32,
    /// Walk cycle, radians.
    pub phase: f32,
    pub speed: f32,
    pub height: f32,
    pub tunic: [f32; 3],
    pub legs: [f32; 3],
    pub skin: [f32; 3],
    pub hair: [f32; 3],
    pub sits: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub pos: glam::Vec3,
    pub vel: glam::Vec3,
    pub age: f32,
    pub life: f32,
    pub size: f32,
    pub spark: bool,
}

/// Shallow water on a coarse grid, by the "virtual pipes" method (Mei et al. 2007):
/// water flows between neighbouring cells through pipes driven by the difference in
/// water surface. Flood water sits on top of the ground and of the rivers' usual water.
#[derive(Debug, Clone)]
pub struct Flood {
    pub n: usize,
    /// Ground (or usual water surface) per cell, metres.
    pub base: Vec<f32>,
    pub depth: Vec<f32>,
    /// Flow out to the east, south, west and north, m³/s.
    flux: Vec<[f32; 4]>,
    /// Where flood water comes in, and how much (m³/s).
    pub source: Option<(usize, f32)>,
    pub rain_mm_h: f32,
    /// True while any water is out, so idle scenes cost nothing.
    pub active: bool,
}

impl Flood {
    fn new(ch: &DetailChunk) -> Self {
        let k = (FLOOD_CELL / ch.texel_m) as usize;
        let n = ch.size / k;
        let mut base = vec![0.0; n * n];
        for j in 0..n {
            for i in 0..n {
                let mut sum = 0.0;
                for dj in 0..k {
                    for di in 0..k {
                        let t = ch.index(i * k + di, j * k + dj);
                        sum += ch.ground_m[t].max(ch.water_m[t]);
                    }
                }
                base[j * n + i] = sum / (k * k) as f32;
            }
        }
        Self {
            n,
            base,
            depth: vec![0.0; n * n],
            flux: vec![[0.0; 4]; n * n],
            source: None,
            rain_mm_h: 0.0,
            active: false,
        }
    }

    pub fn clear(&mut self) {
        self.depth.iter_mut().for_each(|d| *d = 0.0);
        self.flux.iter_mut().for_each(|f| *f = [0.0; 4]);
        self.source = None;
        self.rain_mm_h = 0.0;
        self.active = false;
    }

    /// Flood depth at a point (metres from the chunk corner).
    pub fn depth_at(&self, x: f32, z: f32) -> f32 {
        let i = (x / FLOOD_CELL) as isize;
        let j = (z / FLOOD_CELL) as isize;
        if i < 0 || j < 0 || i >= self.n as isize || j >= self.n as isize {
            return 0.0;
        }
        self.depth[j as usize * self.n + i as usize]
    }

    /// Advance by `dt` seconds of simulated time.
    pub fn step(&mut self, dt: f32) {
        if !self.active && self.source.is_none() && self.rain_mm_h <= 0.0 {
            return;
        }
        let n = self.n;
        let l = FLOOD_CELL;
        let area = l * l;
        // Keep each sub-step stable for waves up to a few metres deep.
        let steps = (dt / 0.25).ceil().max(1.0) as usize;
        let h = dt / steps as f32;
        let g = 9.81;
        for _ in 0..steps {
            if let Some((cell, q)) = self.source {
                self.depth[cell] += q * h / area;
            }
            if self.rain_mm_h > 0.0 {
                let r = self.rain_mm_h / 1000.0 / 3600.0 * h * 60.0; // a minute of rain each second
                self.depth.iter_mut().for_each(|d| *d += r);
            }
            // Pipes.
            for j in 0..n {
                for i in 0..n {
                    let c = j * n + i;
                    let surf = self.base[c] + self.depth[c];
                    let nb = [
                        (i + 1 < n).then(|| c + 1),
                        (j + 1 < n).then(|| c + n),
                        (i > 0).then(|| c - 1),
                        (j > 0).then(|| c - n),
                    ];
                    let mut f = self.flux[c];
                    for (k, o) in nb.iter().enumerate() {
                        f[k] = match o {
                            Some(o) => {
                                let dh = surf - (self.base[*o] + self.depth[*o]);
                                (f[k] * 0.995 + h * l * g * dh).max(0.0)
                            }
                            // The edge of the chunk lets water out downhill freely.
                            None => (f[k] * 0.995 + h * l * g * self.depth[c] * 0.5).max(0.0),
                        };
                    }
                    let out = (f[0] + f[1] + f[2] + f[3]) * h;
                    let have = self.depth[c] * area;
                    if out > have && out > 0.0 {
                        let s = have / out;
                        f.iter_mut().for_each(|v| *v *= s);
                    }
                    self.flux[c] = f;
                }
            }
            // Depths.
            let mut any = false;
            for j in 0..n {
                for i in 0..n {
                    let c = j * n + i;
                    let f = self.flux[c];
                    let mut inflow = 0.0;
                    if i > 0 {
                        inflow += self.flux[c - 1][0];
                    }
                    if j > 0 {
                        inflow += self.flux[c - n][1];
                    }
                    if i + 1 < n {
                        inflow += self.flux[c + 1][2];
                    }
                    if j + 1 < n {
                        inflow += self.flux[c + n][3];
                    }
                    let outflow = f[0] + f[1] + f[2] + f[3];
                    // A little soaks in.
                    let d = (self.depth[c] + h * (inflow - outflow) / area - h * 0.000_08).max(0.0);
                    self.depth[c] = d;
                    any |= d > 0.01;
                }
            }
            self.active = any;
        }
    }
}

/// Everything in the close view.
pub struct CloseScene {
    pub chunk: DetailChunk,
    pub hamlet: Hamlet,
    /// Metres from the world origin to the chunk's corner: view positions are measured
    /// from there.
    pub origin_m: [f32; 2],
    /// The whole world's ground, water and cover.
    pub field: field::WorldField,
    pub people: Vec<Person>,
    pub particles: Vec<Particle>,
    pub flood: Flood,
    /// Ground that remembers: wetness the flood leaves behind, 0 to 1, per flood cell.
    pub soaked: Vec<f32>,
    pub time: f32,
    /// Set when the wetness changed enough to send to the GPU again.
    pub wet_dirty: bool,
    rng: Rng,
    smoke_clock: f32,
    pub seed: u64,
}

impl CloseScene {
    /// Build the view around the world's settlement site.
    pub fn new(w: &World) -> Self {
        let t = &w.terrain;
        let mpc = w.manifest.params.metres_per_cell;
        let seed = w.manifest.chosen_seed;
        let coarse = Coarse {
            width: t.width,
            height: t.height,
            metres_per_cell: mpc,
            seed,
            elevation_m: &t.elevation_m,
            water_level_m: &t.water_level_m,
            material_id: &t.material_id,
            moisture: &t.moisture,
            temperature_c: &t.temperature_c,
            flow_accum: &t.flow_accum,
            flow_dir: &t.flow_dir,
            flags: &t.flags,
        };
        let site = site(w);
        let centre = [site[0] * mpc, site[1] * mpc];
        let mut chunk = detail::generate(&coarse, centre, CHUNK_M);
        let cold = t
            .index(site[0] as i64, site[1] as i64)
            .is_some_and(|i| t.temperature_c[i] < 6.0);
        let hamlet = hamlet::grow(&mut chunk, centre, 7, cold, seed as u32 ^ 0x5eed);
        // Work in metres from the chunk's corner.
        let origin_m = chunk.origin_m;
        chunk.origin_m = [0.0, 0.0];
        for p in &mut chunk.plants {
            p.x -= origin_m[0];
            p.z -= origin_m[1];
        }
        let hamlet = localise(hamlet, origin_m);
        let flood = Flood::new(&chunk);
        let n = flood.n;
        let mut s = Self {
            chunk,
            hamlet,
            origin_m,
            field: field::WorldField::new(w),
            people: Vec::new(),
            particles: Vec::new(),
            flood,
            soaked: vec![0.0; n * n],
            time: 0.0,
            wet_dirty: false,
            rng: Rng::new(seed as u32 ^ 0xC105E),
            smoke_clock: 0.0,
            seed,
        };
        s.spawn_people();
        s
    }

    /// Where the camera starts: the fire, at the closest zoom.
    pub fn home_camera(&self) -> CloseCamera {
        let [x, z] = self.hamlet.fire;
        CloseCamera {
            target: glam::Vec3::new(x, self.chunk.ground_at(x, z), z),
            yaw_deg: 45.0,
            pitch_deg: 38.0,
            half_m: 22.0,
            yaw_goal: 45.0,
            shown_art: 0.0,
        }
    }

    /// Ground height at view metres: the chunk's own inside it, the world's outside,
    /// blended over the chunk's border (as field.wgsl does).
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        let size = self.chunk.size as f32 * self.chunk.texel_m;
        let edge = x.min(z).min(size - x).min(size - z);
        let c = (edge / 40.0).clamp(0.0, 1.0);
        if c >= 1.0 {
            return self.chunk.ground_at(x, z);
        }
        let w = self
            .field
            .ground(x + self.origin_m[0], z + self.origin_m[1]);
        if c <= 0.0 {
            return w;
        }
        w + (self.chunk.ground_at(x, z) - w) * c
    }

    fn spawn_people(&mut self) {
        // Plant dyes, strong enough to read at a few pixels: madder, woad, weld, undyed.
        let tunics = [
            [0.72, 0.26, 0.2],
            [0.26, 0.4, 0.66],
            [0.82, 0.66, 0.26],
            [0.84, 0.8, 0.68],
            [0.46, 0.3, 0.56],
            [0.36, 0.56, 0.34],
            [0.62, 0.4, 0.24],
        ];
        let skins = [
            [0.86, 0.68, 0.54],
            [0.76, 0.56, 0.42],
            [0.6, 0.42, 0.3],
            [0.9, 0.74, 0.62],
        ];
        let hairs = [
            [0.2, 0.14, 0.1],
            [0.36, 0.24, 0.14],
            [0.62, 0.48, 0.3],
            [0.12, 0.1, 0.1],
            [0.7, 0.68, 0.64],
        ];
        let count = (self.hamlet.houses.len() * 3).clamp(6, 24);
        for k in 0..count {
            let r = &mut self.rng;
            let house = self.hamlet.houses.get(k % self.hamlet.houses.len().max(1));
            let pos = house.map_or(self.hamlet.fire, |h| door(h, 1.5));
            let tunic = tunics[(r.next() * tunics.len() as f32) as usize % tunics.len()];
            let tint = r.range(0.85, 1.1);
            let legs = [
                tunic[0] * 0.55 * tint,
                tunic[1] * 0.5 * tint,
                tunic[2] * 0.45 * tint,
            ];
            let p = Person {
                pos,
                facing: r.range(0.0, std::f32::consts::TAU),
                doing: Doing::Resting,
                route: Vec::new(),
                until: r.range(0.0, 4.0),
                phase: r.range(0.0, 6.0),
                speed: r.range(1.1, 1.5),
                height: r.range(1.55, 1.8) * FIGURE_SCALE,
                tunic: tunic.map(|c| c * tint),
                legs,
                skin: skins[(r.next() * 4.0) as usize % 4],
                hair: hairs[(r.next() * 5.0) as usize % 5],
                sits: false,
            };
            self.people.push(p);
        }
    }

    /// Choose what a person does next.
    fn next_task(&mut self, k: usize) {
        let roll = self.rng.next();
        let here = self.people[k].pos;
        let h = &self.hamlet;
        let fire = h.fire;
        let (goal, doing, sits) = if roll < 0.3 {
            // Sit or stand at the fire.
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let r = self.rng.range(2.4, 3.6);
            (
                [fire[0] + a.cos() * r, fire[1] + a.sin() * r],
                Doing::Resting,
                self.rng.next() < 0.6,
            )
        } else if roll < 0.55 && !h.gardens.is_empty() {
            let g =
                h.gardens[(self.rng.next() * h.gardens.len() as f32) as usize % h.gardens.len()];
            let (u, v) = (self.rng.range(-0.4, 0.4), self.rng.range(-0.35, 0.35));
            let (c, s) = (g.yaw.cos(), g.yaw.sin());
            let p = [
                g.x + c * u * g.length - s * v * g.width,
                g.z + s * u * g.length + c * v * g.width,
            ];
            (p, Doing::Working, false)
        } else if roll < 0.8 && !h.paths.is_empty() {
            // Along a path: to the water or out to the woods, part of the way.
            let path = &h.paths[(self.rng.next() * h.paths.len() as f32) as usize % h.paths.len()];
            let at = (self.rng.range(0.2, 0.9) * path.len() as f32) as usize;
            (path[at.min(path.len() - 1)], Doing::Resting, false)
        } else if let Some(house) = h
            .houses
            .get((self.rng.next() * h.houses.len() as f32) as usize % h.houses.len().max(1))
        {
            (door(house, 1.4), Doing::Resting, false)
        } else {
            (fire, Doing::Resting, false)
        };
        let route = self.walk_route(here, goal);
        let p = &mut self.people[k];
        p.route = route;
        p.doing = Doing::Walking;
        p.sits = sits;
        p.until = match doing {
            Doing::Working => -1.0,
            _ => -2.0,
        };
    }

    /// A walking route: along the nearest path if it helps, else straight.
    fn walk_route(&self, from: [f32; 2], to: [f32; 2]) -> Vec<[f32; 2]> {
        let d2 = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
        let mut best: Option<Vec<[f32; 2]>> = None;
        let straight = d2(from, to).sqrt();
        for path in &self.hamlet.paths {
            let near = |p: [f32; 2]| {
                (0..path.len())
                    .min_by(|&a, &b| d2(path[a], p).total_cmp(&d2(path[b], p)))
                    .unwrap_or(0)
            };
            let (a, b) = (near(from), near(to));
            let along: f32 = if a <= b {
                path[a..=b].windows(2).map(|w| d2(w[0], w[1]).sqrt()).sum()
            } else {
                path[b..=a].windows(2).map(|w| d2(w[0], w[1]).sqrt()).sum()
            };
            let total = d2(from, path[a]).sqrt() + along + d2(path[b], to).sqrt();
            if total < straight * 1.35 && d2(from, path[a]).sqrt() < 30.0 && along > 15.0 {
                let mut r: Vec<[f32; 2]> = if a <= b {
                    path[a..=b].to_vec()
                } else {
                    path[b..=a].iter().rev().copied().collect()
                };
                r.push(to);
                best = Some(r);
                break;
            }
        }
        best.unwrap_or_else(|| vec![to])
    }

    /// Advance the living layers by `dt` seconds, with the weather given.
    pub fn step(&mut self, dt: f32, weather: &Weather) {
        let dt = dt.clamp(0.0, 0.1);
        self.time += dt;
        let wind = weather.wind_at(self.time);
        self.step_people(dt);
        self.step_smoke(dt, wind);
        self.flood.step(dt * 4.0);
        self.remember_wet(dt);
    }

    fn step_people(&mut self, dt: f32) {
        for k in 0..self.people.len() {
            let p = &mut self.people[k];
            match p.doing {
                Doing::Walking => {
                    let Some(&next) = p.route.first() else {
                        p.doing = if p.until == -1.0 {
                            Doing::Working
                        } else {
                            Doing::Resting
                        };
                        p.until = self.time + self.rng.range(6.0, 22.0);
                        if p.doing == Doing::Resting && p.sits {
                            let f = self.hamlet.fire;
                            p.facing = (f[1] - p.pos[1]).atan2(f[0] - p.pos[0]);
                        }
                        continue;
                    };
                    let d = [next[0] - p.pos[0], next[1] - p.pos[1]];
                    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
                    // Slower in flood water.
                    let wade =
                        (1.0 - self.flood.depth_at(p.pos[0], p.pos[1]) * 1.5).clamp(0.35, 1.0);
                    let step = p.speed * wade * dt;
                    if len <= step.max(0.05) {
                        p.pos = next;
                        p.route.remove(0);
                    } else {
                        p.pos[0] += d[0] / len * step;
                        p.pos[1] += d[1] / len * step;
                        let want = d[1].atan2(d[0]);
                        let mut turn = want - p.facing;
                        while turn > std::f32::consts::PI {
                            turn -= std::f32::consts::TAU;
                        }
                        while turn < -std::f32::consts::PI {
                            turn += std::f32::consts::TAU;
                        }
                        p.facing += turn * (dt * 8.0).min(1.0);
                    }
                    p.phase += step / (0.42 * p.height / FIGURE_SCALE) * std::f32::consts::PI;
                }
                Doing::Working => {
                    p.phase += dt * 3.2;
                    if self.time > p.until {
                        self.next_task(k);
                    }
                }
                Doing::Resting => {
                    if self.time > p.until {
                        self.next_task(k);
                    }
                }
            }
        }
    }

    /// Chimney tops and the fire, where smoke comes from.
    pub fn smoke_sources(&self) -> Vec<(glam::Vec3, bool)> {
        let mut v: Vec<(glam::Vec3, bool)> = self
            .hamlet
            .houses
            .iter()
            .filter(|h| h.chimney)
            .map(|h| (geom::chimney_top(h), false))
            .collect();
        let [x, z] = self.hamlet.fire;
        v.push((glam::Vec3::new(x, self.ground(x, z) + 0.4, z), true));
        v
    }

    fn step_smoke(&mut self, dt: f32, wind: [f32; 2]) {
        self.smoke_clock += dt;
        let rate = 1.0 / 5.0;
        let sources = self.smoke_sources();
        while self.smoke_clock > rate {
            self.smoke_clock -= rate;
            for (k, &(at, fire)) in sources.iter().enumerate() {
                // Each chimney breathes at its own pace.
                let puff = ((self.time * 0.6 + k as f32 * 1.7).sin() * 0.5 + 0.5) * 0.6 + 0.4;
                if self.rng.next() > puff {
                    continue;
                }
                let r = &mut self.rng;
                self.particles.push(Particle {
                    pos: at + glam::Vec3::new(r.range(-0.15, 0.15), 0.0, r.range(-0.15, 0.15)),
                    vel: glam::Vec3::new(r.range(-0.1, 0.1), r.range(1.0, 1.4), r.range(-0.1, 0.1)),
                    age: 0.0,
                    life: r.range(8.0, 13.0),
                    size: r.range(0.7, 1.0),
                    spark: false,
                });
                if fire && r.next() < 0.5 {
                    self.particles.push(Particle {
                        pos: at + glam::Vec3::new(r.range(-0.4, 0.4), 0.1, r.range(-0.4, 0.4)),
                        vel: glam::Vec3::new(
                            r.range(-0.2, 0.2),
                            r.range(1.4, 2.4),
                            r.range(-0.2, 0.2),
                        ),
                        age: 0.0,
                        life: r.range(0.6, 1.4),
                        size: 0.12,
                        spark: true,
                    });
                }
            }
        }
        let t = self.time;
        let w = glam::Vec3::new(wind[0], 0.0, wind[1]);
        for p in &mut self.particles {
            p.age += dt;
            // Rise slows as the smoke cools; the wind takes it, more so higher up.
            let lift = if p.spark { 0.0 } else { 0.55 };
            p.vel.y += (lift - p.vel.y) * dt * 0.35;
            let reach = (p.age * 0.2).min(1.0);
            let curl = glam::Vec3::new(
                (p.pos.y * 0.9 + t * 0.8 + p.pos.z * 0.3).sin(),
                0.0,
                (p.pos.y * 0.7 - t * 0.6 + p.pos.x * 0.3).cos(),
            ) * 0.35;
            let target = w * reach * 0.8 + curl;
            p.vel.x += (target.x - p.vel.x) * dt * 0.8;
            p.vel.z += (target.z - p.vel.z) * dt * 0.8;
            p.pos += p.vel * dt;
            if !p.spark {
                p.size += dt * 0.32 / (1.0 + p.age * 0.15);
            }
        }
        self.particles.retain(|p| p.age < p.life);
        if self.particles.len() > 1500 {
            let extra = self.particles.len() - 1500;
            self.particles.drain(..extra);
        }
    }

    /// Ground stays dark where water has been, then slowly dries.
    fn remember_wet(&mut self, dt: f32) {
        let mut changed = 0.0;
        for (s, d) in self.soaked.iter_mut().zip(&self.flood.depth) {
            let before = *s;
            if *d > 0.02 {
                *s = 1.0;
            } else {
                *s = (*s - dt * 0.004).max(0.0);
            }
            changed += (*s - before).abs();
        }
        if changed > 0.5 || (changed > 0.0 && self.flood.active) {
            self.wet_dirty = true;
        }
    }

    /// Start a flash flood: water pours in on the highest ground near the hamlet and
    /// runs down through it.
    pub fn start_flood(&mut self, cubic_m_per_s: f32) {
        let f = &self.flood;
        let n = f.n;
        let [fx, fz] = self.hamlet.fire;
        let cell = (0..n * n)
            .filter(|&c| {
                let (x, z) = (
                    ((c % n) as f32 + 0.5) * FLOOD_CELL,
                    ((c / n) as f32 + 0.5) * FLOOD_CELL,
                );
                ((x - fx).powi(2) + (z - fz).powi(2)).sqrt() < 140.0
            })
            .max_by(|&a, &b| f.base[a].total_cmp(&f.base[b]))
            .unwrap_or(0);
        self.flood.source = Some((cell, cubic_m_per_s));
        self.flood.active = true;
    }

    pub fn stop_flood(&mut self) {
        self.flood.source = None;
    }
}

/// Where the hamlet grows: dry, gentle ground near the first start, with a stream two or
/// three cells away (people settle near water, but not in it).
pub fn site(w: &World) -> [f32; 2] {
    let t = &w.terrain;
    let (cx, cz) = w
        .manifest
        .starts
        .first()
        .map_or((t.width as i64 / 2, t.height as i64 / 2), |s| {
            (i64::from(s.x), i64::from(s.y))
        });
    let river = |x: i64, z: i64| {
        t.index(x, z)
            .is_some_and(|i| t.flags[i] & worldgen::types::cell_flags::IS_RIVER != 0)
    };
    for r in 0..16_i64 {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dz.abs() != r {
                    continue;
                }
                let (x, z) = (cx + dx, cz + dz);
                if !crate::lab::dry(w, x, z) {
                    continue;
                }
                let near = (-3..=3_i64).any(|a| (-3..=3_i64).any(|b| river(x + a, z + b)));
                if near {
                    return [x as f32 + 0.5, z as f32 + 0.5];
                }
            }
        }
    }
    crate::lab::site(w)
}

/// A spot just outside a house's door.
pub fn door(h: &hamlet::House, out: f32) -> [f32; 2] {
    let (c, s) = (h.yaw.cos(), h.yaw.sin());
    let across = h.width / 2.0 + out;
    [
        h.x - s * across * h.door_side,
        h.z + c * across * h.door_side,
    ]
}

fn localise(mut h: Hamlet, o: [f32; 2]) -> Hamlet {
    h.fire = [h.fire[0] - o[0], h.fire[1] - o[1]];
    for x in &mut h.houses {
        x.x -= o[0];
        x.z -= o[1];
    }
    for g in &mut h.gardens {
        g.x -= o[0];
        g.z -= o[1];
    }
    for p in &mut h.paths {
        for q in p.iter_mut() {
            q[0] -= o[0];
            q[1] -= o[1];
        }
    }
    h
}
