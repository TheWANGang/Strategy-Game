//! The world view's camera: an orthographic look at a point of the world from a fixed
//! pitch, in the renderer's world metres (cdlod: x east, z south, cells of
//! `ScaleConfig::cell_m`). The renderer draws whatever this camera shows.

use glam::DVec3;

use crate::world::World;

/// Zoom range: half the picture's width, metres.
pub const MIN_HALF_W_M: f32 = 22.0;
pub const MAX_HALF_W_M: f32 = 20_000.0;
/// While some land is unseen, the view goes this much further out than what has been seen.
const ROUND_SEEN: f32 = 1.15;
/// The camera's tilt above the horizon, degrees: the same at every zoom.
pub const PITCH_DEG: f32 = 36.0;
/// Where a new world opens: the settlement, this close.
pub const HOME_HALF_W_M: f32 = 300.0;

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    /// The point looked at. Its height follows the ground under the view, eased (`settle`),
    /// so a close view over high ground looks at that ground, not at sea level far below.
    pub target: DVec3,
    /// False until the first `settle` has put the target on the ground (no slide in).
    pub grounded: bool,
    pub yaw_deg: f32,
    /// Where the camera is turning to: a multiple of the turn step.
    pub yaw_goal: f32,
    /// Half the picture's width, metres.
    pub half_m: f32,
}

impl Camera {
    /// The camera turns in steps of this many degrees.
    pub const TURN_STEP: f32 = 45.0;

    pub fn looking_at(target: DVec3) -> Self {
        Self {
            target: DVec3::new(target.x, 0.0, target.z),
            grounded: false,
            yaw_deg: 45.0,
            yaw_goal: 45.0,
            half_m: HOME_HALF_W_M,
        }
    }

    /// Keeps the view from going further out than shows the land that has been seen, of which `seen_m`
    /// is half the way across, on a screen `aspect` times as wide as it is high.
    pub fn stay_near(&mut self, seen_m: f32, aspect: f32) {
        // The ground is seen at a slant, so that more of it fits from top to bottom.
        let tall = aspect * PITCH_DEG.to_radians().sin();
        let most = (seen_m * ROUND_SEEN * tall.max(1.0)).max(HOME_HALF_W_M);
        self.half_m = self.half_m.min(most);
    }

    /// Turn the goal to the nearest step from where the camera points now.
    pub fn snap_turn(&mut self) {
        self.yaw_goal = (self.yaw_deg / Self::TURN_STEP).round() * Self::TURN_STEP;
    }

    /// Keep the zoom in range and the target over the world, ease the turn, and ease the
    /// target's height toward the ground under the view (`ground_goal`). The ease is slow
    /// (about half a second) and the goal is a wide average, so panning over a ridge lifts
    /// the view gently instead of jolting it.
    pub fn settle(&mut self, dt: f32, world_m: (f64, f64), ground: impl Fn(f64, f64) -> f64) {
        self.half_m = self.half_m.clamp(MIN_HALF_W_M, MAX_HALF_W_M);
        self.target.x = self.target.x.clamp(0.0, world_m.0);
        self.target.z = self.target.z.clamp(0.0, world_m.1);
        let goal = ground_goal(self.target, self.half_m, ground);
        if self.grounded {
            self.target.y += (goal - self.target.y) * (dt as f64 * 2.0).min(1.0);
            // It arrives once the rest is under half a pixel: an ease alone never quite does,
            // and a view that still creeps is drawn afresh every frame (cdlod `still`).
            if (goal - self.target.y).abs() < self.half_m as f64 * 5e-4 {
                self.target.y = goal;
            }
        } else {
            self.target.y = goal;
            self.grounded = true;
        }
        self.yaw_deg += (self.yaw_goal - self.yaw_deg) * (dt * 12.0).min(1.0);
        if (self.yaw_goal - self.yaw_deg).abs() < 0.05 {
            self.yaw_deg = self.yaw_goal;
        }
    }

    /// The camera's right and forward axes on the ground (`FloatingOrigin::ortho_view_proj`:
    /// the eye looks from `(sin yaw, cos yaw)`).
    fn axes(&self) -> (DVec3, DVec3) {
        let (sy, cy) = (self.yaw_deg as f64).to_radians().sin_cos();
        (DVec3::new(cy, 0.0, -sy), DVec3::new(-sy, 0.0, -cy))
    }

    /// Pan by a drag of `dx, dy` screen pixels of `m` metres each: the ground under the
    /// pointer moves with it.
    pub fn pan_pixels(&mut self, dx: f32, dy: f32, m: f32) {
        let (right, fwd) = self.axes();
        let pitch = (PITCH_DEG as f64).to_radians().sin();
        self.target += right * (-dx * m) as f64 + fwd * (dy as f64 * m as f64 / pitch);
    }

    /// The screen pixel a point of the world is drawn at: undoes `pick`.
    #[cfg_attr(not(feature = "ui"), allow(dead_code))]
    pub fn project(&self, screen: [u32; 2], p: DVec3) -> [f32; 2] {
        let (w, h) = (f64::from(screen[0].max(1)), f64::from(screen[1].max(1)));
        let (sy, cy) = f64::from(self.yaw_deg).to_radians().sin_cos();
        let (sp, cp) = f64::from(PITCH_DEG).to_radians().sin_cos();
        let right = DVec3::new(cy, 0.0, -sy);
        let up = right.cross(-DVec3::new(cp * sy, sp, cp * cy));
        let d = p - self.target;
        let px = w * 0.5 / f64::from(self.half_m);
        [(w * 0.5 + d.dot(right) * px) as f32, (h * 0.5 - d.dot(up) * px) as f32]
    }

    /// The ground point under screen pixel `at` (world metres): a ray from the camera,
    /// stepped onto the ground a few times.
    pub fn pick(&self, screen: [u32; 2], at: [f32; 2], ground: impl Fn(f64, f64) -> f64) -> DVec3 {
        let (w, h) = (screen[0].max(1) as f64, screen[1].max(1) as f64);
        let (sy, cy) = (self.yaw_deg as f64).to_radians().sin_cos();
        let (sp, cp) = (PITCH_DEG as f64).to_radians().sin_cos();
        let d = DVec3::new(cp * sy, sp, cp * cy);
        let right = DVec3::new(cy, 0.0, -sy);
        let up = right.cross(-d);
        let (nx, ny) = (at[0] as f64 / w * 2.0 - 1.0, 1.0 - at[1] as f64 / h * 2.0);
        let half_w = self.half_m as f64;
        let half_h = half_w * h / w;
        let p0 = self.target
            + right * (nx * half_w)
            + up * (ny * half_h);
        let mut t = p0.y / d.y;
        for _ in 0..8 {
            let q = p0 - d * t;
            t = (p0.y - ground(q.x, q.z)) / d.y;
        }
        p0 - d * t
    }
}

/// The height the view settles on: the ground averaged over the middle of the picture
/// (a cross of 9 points out to 0.6 of the half width, never under sea level), so small
/// bumps don't move the camera and a ridge lifts it as the ridge fills the view.
pub fn ground_goal(target: DVec3, half_m: f32, ground: impl Fn(f64, f64) -> f64) -> f64 {
    let r = half_m as f64 * 0.6;
    let mut sum = 0.0;
    for (dx, dz, w) in [
        (0.0, 0.0, 2.0),
        (r, 0.0, 1.0), (-r, 0.0, 1.0), (0.0, r, 1.0), (0.0, -r, 1.0),
        (r * 0.5, 0.0, 1.0), (-r * 0.5, 0.0, 1.0), (0.0, r * 0.5, 1.0), (0.0, -r * 0.5, 1.0),
    ] {
        sum += ground(target.x + dx, target.z + dz).max(0.0) * w;
    }
    sum / 10.0
}

/// The world's ground height (m) at world metres, bilinear over its cells: enough to
/// find the cell under the pointer.
pub fn ground_m(world: &World, cell_m: f64, x: f64, z: f64) -> f64 {
    let t = &world.terrain;
    let (fx, fz) = (x / cell_m - 0.5, z / cell_m - 0.5);
    let (x0, z0) = (fx.floor(), fz.floor());
    let (tx, tz) = (fx - x0, fz - z0);
    let at = |cx: f64, cz: f64| {
        let cx = (cx as i64).clamp(0, t.width as i64 - 1);
        let cz = (cz as i64).clamp(0, t.height as i64 - 1);
        t.index(cx, cz).map_or(0.0, |i| t.elevation_m[i] as f64)
    };
    let a = at(x0, z0) + (at(x0 + 1.0, z0) - at(x0, z0)) * tx;
    let b = at(x0, z0 + 1.0) + (at(x0 + 1.0, z0 + 1.0) - at(x0, z0 + 1.0)) * tx;
    a + (b - a) * tz
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdlod::config::FloatingOrigin;

    fn screen_of(cam: &Camera, p: DVec3, w: f32, h: f32) -> glam::Vec2 {
        let o = FloatingOrigin::snapped(cam.target, 16.0);
        let (vp, ..) = o.ortho_view_proj(cam.target, cam.yaw_deg, PITCH_DEG, cam.half_m, w / h);
        let c = vp * o.to_local(p).extend(1.0);
        glam::Vec2::new((c.x + 1.0) * 0.5 * w, (1.0 - c.y) * 0.5 * h)
    }

    /// A drag moves the ground under the pointer with it, at every turn.
    #[test]
    fn pan_keeps_ground_under_pointer() {
        let (w, h) = (1280.0_f32, 720.0_f32);
        for yaw in [0.0_f32, 45.0, 90.0, 135.0, 180.0, 270.0, 315.0] {
            let mut cam = Camera::looking_at(DVec3::new(5_000.0, 0.0, 7_000.0));
            cam.yaw_deg = yaw;
            cam.half_m = 900.0;
            let ground = DVec3::new(5_130.0, 0.0, 6_940.0);
            let before = screen_of(&cam, ground, w, h);
            cam.pan_pixels(37.0, -21.0, 2.0 * cam.half_m / w);
            let moved = screen_of(&cam, ground, w, h) - before;
            assert!(
                (moved - glam::Vec2::new(37.0, -21.0)).length() < 0.5,
                "yaw {yaw}: ground moved {moved:?} for a drag of (37, -21)"
            );
        }
    }

    /// Picking a pixel finds the ground point drawn there.
    #[test]
    fn pick_finds_the_drawn_point() {
        let (w, h) = (1280.0_f32, 720.0_f32);
        let ground = |x: f64, z: f64| 120.0 + 0.05 * x - 0.03 * z;
        for yaw in [0.0_f32, 45.0, 135.0, 270.0] {
            let mut cam = Camera::looking_at(DVec3::new(4_000.0, 0.0, 3_000.0));
            cam.yaw_deg = yaw;
            cam.half_m = 1_500.0;
            let p = DVec3::new(4_400.0, ground(4_400.0, 2_700.0), 2_700.0);
            let s = screen_of(&cam, p, w, h);
            let hit = cam.pick([w as u32, h as u32], [s.x, s.y], ground);
            let at = cam.project([w as u32, h as u32], p);
            assert!((glam::Vec2::from(at) - s).length() < 0.5, "yaw {yaw}: {at:?}, drawn at {s:?}");
            assert!(
                (hit - p).length() < 1.0,
                "yaw {yaw}: picked {hit:?}, drawn at {p:?}"
            );
        }
    }

    #[test]
    fn the_view_goes_out_as_far_as_the_land_that_has_been_seen() {
        for (w, h) in [(1400.0, 860.0), (3440.0, 1080.0), (400.0, 860.0)] {
            let mut last = 0.0;
            for seen_m in [2_500.0, 6_000.0] {
                let mut cam = Camera { half_m: MAX_HALF_W_M, ..Camera::looking_at(DVec3::ZERO) };
                cam.stay_near(seen_m, w / h);
                assert!(cam.half_m > last && cam.half_m < MAX_HALF_W_M);
                last = cam.half_m;
                // All of it is in the picture, whichever way it lies.
                for k in 0..16 {
                    let at = glam::DVec2::from_angle(f64::from(k) * 0.4) * f64::from(seen_m);
                    let p = screen_of(&cam, DVec3::new(at.x, 0.0, at.y), w, h);
                    assert!(p.x > 0.0 && p.x < w && p.y > 0.0 && p.y < h, "{p} of {w} x {h}");
                }
                let close = Camera { half_m: 200.0, ..cam };
                let mut same = close;
                same.stay_near(seen_m, w / h);
                assert_eq!(same.half_m, close.half_m);
            }
        }
    }
}
