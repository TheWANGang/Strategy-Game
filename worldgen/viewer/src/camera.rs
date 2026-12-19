//! Orthographic isometric camera with rotation (yaw), zoom and pan, plus picking.
//! World axes: x = east (cells), z = south (cells), y = up (units).

use glam::{Mat4, Vec3, Vec4};

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    /// Point looked at, in cells (x east, z south).
    pub target: Vec3,
    /// Rotation around the vertical axis, degrees. 0 = looking north.
    pub yaw_deg: f32,
    /// Angle above the horizon, degrees.
    pub pitch_deg: f32,
    /// Half the view height, in world units.
    pub zoom: f32,
}

impl Camera {
    pub fn fit(width: usize, height: usize) -> Self {
        Self {
            target: Vec3::new(width as f32 / 2.0, 0.0, height as f32 / 2.0),
            yaw_deg: 0.0,
            pitch_deg: 45.0,
            zoom: width.max(height) as f32 * 0.45,
        }
    }

    /// Unit vector from the target towards the camera.
    pub fn eye_dir(&self) -> Vec3 {
        let yaw = self.yaw_deg.to_radians();
        let pitch = self.pitch_deg.to_radians();
        Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        )
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let dist = 3000.0;
        let eye = self.target + self.eye_dir() * dist;
        let view = glam::camera::rh::view::look_at_mat4(eye, self.target, Vec3::Y);
        let h = self.zoom;
        let w = h * aspect;
        let proj = glam::camera::rh::proj::directx::orthographic(-w, w, -h, h, 1.0, dist * 2.0);
        proj * view
    }

    /// This camera with its zoom snapped so that one cell covers a whole number of pixels
    /// (or one pixel covers a whole number of cells), for crisp pixel art.
    pub fn snapped(&self, view_h_px: f32) -> Self {
        let mut c = *self;
        let ppc = view_h_px / (2.0 * self.zoom);
        let ppc = if ppc >= 1.0 {
            ppc.round()
        } else {
            1.0 / (1.0 / ppc).round()
        };
        c.zoom = view_h_px / (2.0 * ppc);
        c
    }

    /// Move the view by a screen-space drag, in pixels of a view `view_h` pixels tall.
    pub fn pan_pixels(&mut self, dx: f32, dy: f32, view_h: f32) {
        let k = 2.0 * self.zoom / view_h.max(1.0);
        let yaw = self.yaw_deg.to_radians();
        let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let forward = -Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let sinp = self.pitch_deg.to_radians().sin().max(0.2);
        self.target -= right * dx * k;
        self.target += forward * dy * k / sinp;
    }

    /// Ray for a point in normalised device coordinates (x right, y up, -1..1).
    pub fn ray(&self, aspect: f32, ndc: [f32; 2]) -> (Vec3, Vec3) {
        let inv = self.view_proj(aspect).inverse();
        let a = inv * Vec4::new(ndc[0], ndc[1], 0.0, 1.0);
        let b = inv * Vec4::new(ndc[0], ndc[1], 1.0, 1.0);
        let a = a.truncate() / a.w;
        let b = b.truncate() / b.w;
        (a, (b - a).normalize())
    }
}

/// Camera tilt for a zoom level: low and scenic close up, steeper (more map-like) far out.
pub fn auto_pitch(zoom: f32) -> f32 {
    let t = ((zoom.max(1.0).ln() - 6f32.ln()) / (150f32.ln() - 6f32.ln())).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    28.0 + (56.0 - 28.0) * t
}

/// March a ray through a height field; `height(x, z)` returns the surface height of the cell
/// containing (x, z), or None outside the world. Returns the hit cell.
pub fn pick(
    origin: Vec3,
    dir: Vec3,
    max_height: f32,
    min_height: f32,
    height: impl Fn(i64, i64) -> Option<f32>,
) -> Option<(i64, i64)> {
    if dir.y >= 0.0 {
        return None;
    }
    // Start where the ray crosses the highest possible surface; stop below the lowest.
    let t0 = ((origin.y - max_height) / -dir.y).max(0.0);
    let t1 = (origin.y - min_height) / -dir.y;
    let step = 0.2;
    let mut t = t0;
    while t <= t1 {
        let p = origin + dir * t;
        let cx = p.x.floor() as i64;
        let cz = p.z.floor() as i64;
        if let Some(h) = height(cx, cz) {
            if p.y <= h {
                return Some((cx, cz));
            }
        }
        t += step;
    }
    None
}
