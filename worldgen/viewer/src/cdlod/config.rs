//! Canonical world scale and camera-relative floating origin (ADR 0029).
//!
//! World truth stays in `f64` canonical metres on CPU; every frame snaps a floating
//! origin near the camera so the GPU only ever sees small local `f32` coordinates.

use glam::{DVec3, Mat4, Vec3};

/// Explicit, self-contained physical scale table shared by CPU quadtree selection,
/// river SDF extraction, and GPU tile synthesis.
#[derive(Debug, Clone, Copy)]
pub struct ScaleConfig {
    /// Physical width of one worldgen raster cell in metres.
    pub cell_m: f64,
    /// Vertical relief exaggeration applied cleanly inside tile synthesis.
    pub relief_scale: f32,
    /// Minimum half-width of a carved river channel in metres.
    pub river_min_half_width_m: f32,
    /// Maximum half-width of a large lowland estuary river in metres.
    pub river_max_half_width_m: f32,
    /// Maximum river bed carve depth in metres.
    pub river_max_depth_m: f32,
    /// Number of nested CDLOD quadtree levels (0 = finest).
    pub lod_levels: u32,
    /// Static grid resolution per CDLOD node (must be even; quads = res × res).
    pub node_grid_res: u32,
    /// Multiplier for distance threshold at each coarser LOD level.
    pub lod_range_base_m: f64,
}

impl Default for ScaleConfig {
    fn default() -> Self {
        Self {
            // 100 m cells -> 512x512 world = 51.2 km x 51.2 km.
            cell_m: 100.0,
            relief_scale: 1.0,
            river_min_half_width_m: 14.0,
            river_max_half_width_m: 95.0,
            river_max_depth_m: 18.0,
            lod_levels: 7,
            node_grid_res: 32,
            lod_range_base_m: 1400.0,
        }
    }
}

impl ScaleConfig {
    /// Physical span of a square world with `width × height` cells.
    pub fn world_size_m(&self, width: usize, height: usize) -> (f64, f64) {
        (width as f64 * self.cell_m, height as f64 * self.cell_m)
    }

    /// Distance at which LOD `level` transitions cleanly into `level + 1`.
    pub fn lod_range_m(&self, level: u32) -> f64 {
        self.lod_range_base_m * (2.0_f64).powi(level as i32)
    }
}

/// Camera-relative floating origin keeping GPU `f32` coordinates small and rock-steady.
#[derive(Debug, Clone, Copy)]
pub struct FloatingOrigin {
    /// Canonical `f64` origin subtracted from all world coordinates before upload.
    pub origin_m: DVec3,
    /// Snap quantum in metres (prevents sub-texel crawl while panning).
    pub snap_m: f64,
}

impl FloatingOrigin {
    pub fn snapped(camera_target: DVec3, snap_m: f64) -> Self {
        let s = snap_m.max(0.01);
        let ox = (camera_target.x / s).floor() * s;
        let oz = (camera_target.z / s).floor() * s;
        Self {
            origin_m: DVec3::new(ox, 0.0, oz),
            snap_m: s,
        }
    }

    /// Convert a canonical `f64` world point into a small camera-relative `f32` GPU position.
    #[inline]
    pub fn to_local(&self, world_m: DVec3) -> Vec3 {
        let d = world_m - self.origin_m;
        Vec3::new(d.x as f32, d.y as f32, d.z as f32)
    }

    /// Build an orthographic isometric view-projection matrix in local floating-origin space.
    pub fn ortho_view_proj(
        &self,
        target_world: DVec3,
        yaw_deg: f32,
        pitch_deg: f32,
        half_width_m: f32,
        aspect: f32,
    ) -> (Mat4, Vec3, Vec3, Vec3) {
        let target_local = self.to_local(target_world);
        let yaw = yaw_deg.to_radians();
        let pitch = pitch_deg.to_radians();
        // Vector pointing from target toward the eye.
        let eye_dir = Vec3::new(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        )
        .normalize();
        let cam_dist = (half_width_m * 4.5).max(800.0);
        let eye_pos = target_local + eye_dir * cam_dist;
        // Build right-handed look-at and orthographic matrices directly (glam 0.34).
        let f = (target_local - eye_pos).normalize();
        let right = f.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(f).normalize_or(Vec3::Y);
        let view = Mat4::from_cols(
            glam::Vec4::new(right.x, up.x, -f.x, 0.0),
            glam::Vec4::new(right.y, up.y, -f.y, 0.0),
            glam::Vec4::new(right.z, up.z, -f.z, 0.0),
            glam::Vec4::new(-right.dot(eye_pos), -up.dot(eye_pos), f.dot(eye_pos), 1.0),
        );
        let half_h = half_width_m / aspect.max(0.1);
        let near = 1.0;
        let far = cam_dist * 3.5 + 12_000.0;
        let proj = Mat4::from_cols(
            glam::Vec4::new(1.0 / half_width_m, 0.0, 0.0, 0.0),
            glam::Vec4::new(0.0, 1.0 / half_h, 0.0, 0.0),
            glam::Vec4::new(0.0, 0.0, -1.0 / (far - near), 0.0),
            glam::Vec4::new(0.0, 0.0, -near / (far - near), 1.0),
        );
        (proj * view, eye_dir, right, up)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_origin_preserves_submillimetre_precision_far_from_zero() {
        // 500 km away from canonical origin: plain f32 would lose ~3 cm precision.
        let far = DVec3::new(500_000.375, 120.5, 420_000.125);
        let fo = FloatingOrigin::snapped(far, 16.0);
        let local = fo.to_local(far);
        assert!(local.x.abs() <= 16.0);
        assert!(local.z.abs() <= 16.0);
        let reconstructed = fo.origin_m + DVec3::new(local.x as f64, local.y as f64, local.z as f64);
        assert!((reconstructed - far).length() < 1e-4);
    }
}
