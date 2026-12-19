//! Filip Strugar CDLOD quadtree selection (ADR 0029).
//!
//! Emits a flat list of visible node instances that share ONE static regular grid mesh.
//! No skirts, no stitching strips, no T-junctions: odd vertices morph to even neighbours
//! inside the vertex shader using `[morph_start, morph_end]`.

use glam::{DVec3, Vec2};

use super::config::{FloatingOrigin, ScaleConfig};

/// GPU-ready instance record for one visible CDLOD quadtree node.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NodeInstance {
    /// Camera-relative XZ origin of the node's min corner (metres).
    pub origin_local_xz: [f32; 2],
    /// Side length of the node in metres.
    pub size_m: f32,
    /// LOD level (0 = finest).
    pub lod: f32,
    /// Distance (metres) where morphing starts (0.0 -> 1.0 toward coarser grid).
    pub morph_start_m: f32,
    /// Distance (metres) where morphing completes.
    pub morph_end_m: f32,
    /// Reserved padding for 16-byte alignment.
    pub _pad: [f32; 2],
}

/// Canonical node rectangle used by CPU selection and unit tests.
#[derive(Debug, Clone, Copy)]
struct NodeBox {
    x0: f64,
    z0: f64,
    size: f64,
    lod: u32,
}

impl NodeBox {
    /// Minimum horizontal/3D distance from `point` to this node's footprint (at `y = 0`).
    fn min_dist_xz(&self, p: DVec3) -> f64 {
        let cx = p.x.clamp(self.x0, self.x0 + self.size);
        let cz = p.z.clamp(self.z0, self.z0 + self.size);
        let dx = p.x - cx;
        let dz = p.z - cz;
        (dx * dx + dz * dz).sqrt()
    }

    fn overlaps_rect(&self, min_x: f64, min_z: f64, max_x: f64, max_z: f64) -> bool {
        self.x0 <= max_x
            && self.x0 + self.size >= min_x
            && self.z0 <= max_z
            && self.z0 + self.size >= min_z
    }
}

/// Select visible CDLOD nodes covering `[view_min, view_max]` in canonical world metres.
pub fn select_nodes(
    scale: &ScaleConfig,
    origin: &FloatingOrigin,
    focus_world: DVec3,
    world_w_m: f64,
    world_h_m: f64,
    view_radius_m: f64,
) -> Vec<NodeInstance> {
    let min_x = (focus_world.x - view_radius_m).max(0.0);
    let max_x = (focus_world.x + view_radius_m).min(world_w_m);
    let min_z = (focus_world.z - view_radius_m).max(0.0);
    let max_z = (focus_world.z + view_radius_m).min(world_h_m);
    if max_x <= min_x || max_z <= min_z {
        return Vec::new();
    }

    let max_side = world_w_m.max(world_h_m);
    let top_lod = scale.lod_levels.saturating_sub(1);
    let root = NodeBox {
        x0: 0.0,
        z0: 0.0,
        size: max_side,
        lod: top_lod,
    };

    let mut out = Vec::with_capacity(256);
    visit(
        root,
        scale,
        origin,
        focus_world,
        (world_w_m, world_h_m),
        (min_x, min_z, max_x, max_z),
        &mut out,
    );
    out
}

fn visit(
    node: NodeBox,
    scale: &ScaleConfig,
    origin: &FloatingOrigin,
    focus: DVec3,
    world_size: (f64, f64),
    view_bounds: (f64, f64, f64, f64),
    out: &mut Vec<NodeInstance>,
) {
    let (ww, wh) = world_size;
    if node.x0 >= ww || node.z0 >= wh {
        return;
    }
    if !node.overlaps_rect(view_bounds.0, view_bounds.1, view_bounds.2, view_bounds.3) {
        return;
    }

    let range = scale.lod_range_m(node.lod);
    let dist = node.min_dist_xz(focus);

    // If we are inside the next finer level's range, subdivide into 4 children.
    if node.lod > 0 && dist < scale.lod_range_m(node.lod - 1) {
        let half = node.size * 0.5;
        let child_lod = node.lod - 1;
        for dz in 0..2 {
            for dx in 0..2 {
                let child = NodeBox {
                    x0: node.x0 + dx as f64 * half,
                    z0: node.z0 + dz as f64 * half,
                    size: half,
                    lod: child_lod,
                };
                visit(child, scale, origin, focus, world_size, view_bounds, out);
            }
        }
        return;
    }

    // Morph smoothly over the outer 30% of this LOD level's range.
    let morph_start = (range * 0.70) as f32;
    let morph_end = (range * 0.98) as f32;
    let local = Vec2::new(
        (node.x0 - origin.origin_m.x) as f32,
        (node.z0 - origin.origin_m.z) as f32,
    );

    out.push(NodeInstance {
        origin_local_xz: [local.x, local.y],
        size_m: node.size as f32,
        lod: node.lod as f32,
        morph_start_m: morph_start,
        morph_end_m: morph_end,
        _pad: [0.0, 0.0],
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadtree_selects_finer_nodes_near_focus_and_coarser_far() {
        let scale = ScaleConfig::default();
        let focus = DVec3::new(25_600.0, 0.0, 25_600.0);
        let origin = FloatingOrigin::snapped(focus, 16.0);
        let nodes = select_nodes(&scale, &origin, focus, 51_200.0, 51_200.0, 25_600.0);

        assert!(!nodes.is_empty());
        assert!(
            nodes.iter().any(|n| n.lod == 0.0),
            "expected finest LOD 0 near focus"
        );
        assert!(
            nodes.iter().any(|n| n.lod >= 3.0),
            "expected coarser LODs far away"
        );

        // Total area of selected nodes within world bounds must be non-zero and bounded.
        let area: f64 = nodes
            .iter()
            .map(|n| (n.size_m as f64) * (n.size_m as f64))
            .sum();
        assert!(area >= 51_200.0 * 51_200.0 * 0.99);
        assert!(area <= 51_200.0 * 51_200.0 * 1.01);
    }

    #[test]
    fn quadtree_culls_outside_view_radius() {
        let scale = ScaleConfig::default();
        let focus = DVec3::new(25_600.0, 0.0, 25_600.0);
        let origin = FloatingOrigin::snapped(focus, 16.0);
        let wide = select_nodes(&scale, &origin, focus, 51_200.0, 51_200.0, 25_600.0);
        let tight = select_nodes(&scale, &origin, focus, 51_200.0, 51_200.0, 1_000.0);
        assert!(tight.len() < wide.len());
    }
}
