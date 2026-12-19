//! Authored material palettes (ADR 0028 §3, onboarding brief 5.1).
//!
//! Every lit pixel comes from a small hand-picked ramp per material, stored as data in
//! `assets/palettes/materials.gpl` (GIMP/Aseprite palette format, editable by an artist).
//! The G-buffer carries a material id and a tone offset, not a colour; the light pass turns
//! light into a ramp index and reads the colour from this table. Colours are never multiplied.

use eframe::egui_wgpu::wgpu;

/// Shades per ramp, darkest (cool) to lightest (warm).
pub const SHADES: usize = 6;

/// Material ids, in the row order of the palette texture. Keep in step with the `MAT_*`
/// constants in the WGSL shaders (id = row + 1; id 0 means "no material").
pub const MATERIALS: &[&str] = &[
    "grass",
    "steppe",
    "soil",
    "sand",
    "rock",
    "snow",
    "lush",
    "marsh",
    "heather",
    "mud",
    "conifer",
    "broadleaf",
    "autumn",
    "bark",
    "water",
    "thatch",
    "plaster",
    "ember",
];

pub const MATERIALS_GPL: &str = include_str!("../../assets/palettes/materials.gpl");

/// Parses a `.gpl` palette into `MATERIALS.len()` rows of `SHADES` RGBA colours.
/// Entries are matched by name (`"<material> <shade>"`), so their order in the file is free.
pub fn parse_gpl(src: &str) -> Result<Vec<[[u8; 4]; SHADES]>, String> {
    let mut rows = vec![[[0u8; 4]; SHADES]; MATERIALS.len()];
    let mut seen = vec![[false; SHADES]; MATERIALS.len()];
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("GIMP")
            || line.starts_with("Name:")
            || line.starts_with("Columns:")
        {
            continue;
        }
        let mut it = line.split_whitespace();
        let mut rgb = [0u8; 3];
        for c in &mut rgb {
            *c = it
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("bad colour in palette line: {line}"))?;
        }
        let (Some(name), Some(shade)) = (it.next(), it.next()) else {
            continue; // unnamed swatch: allowed, ignored
        };
        let Some(m) = MATERIALS.iter().position(|&n| n == name) else {
            return Err(format!("unknown material `{name}` in palette"));
        };
        let s: usize = shade
            .parse()
            .map_err(|_| format!("bad shade in palette line: {line}"))?;
        if s >= SHADES {
            return Err(format!("shade {s} out of range for `{name}`"));
        }
        rows[m][s] = [rgb[0], rgb[1], rgb[2], 255];
        seen[m][s] = true;
    }
    for (m, s) in seen.iter().enumerate() {
        if let Some(k) = s.iter().position(|&x| !x) {
            return Err(format!("palette is missing `{} {k}`", MATERIALS[m]));
        }
    }
    Ok(rows)
}

/// Uploads the palette as a `SHADES × materials` Rgba8Unorm texture (read with `textureLoad`).
pub fn create_palette_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let rows = parse_gpl(MATERIALS_GPL).expect("assets/palettes/materials.gpl");
    let size = wgpu::Extent3d {
        width: SHADES as u32,
        height: rows.len() as u32,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("material palette"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = rows
        .iter()
        .flat_map(|r| r.iter().flatten().copied())
        .collect();
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * SHADES as u32),
            rows_per_image: Some(rows.len() as u32),
        },
        size,
    );
    tex.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_palette_has_every_ramp() {
        let rows = parse_gpl(MATERIALS_GPL).unwrap();
        assert_eq!(rows.len(), MATERIALS.len());
    }

    #[test]
    fn ramps_get_lighter_from_shadow_to_highlight() {
        let luma = |c: [u8; 4]| 0.3 * c[0] as f32 + 0.59 * c[1] as f32 + 0.11 * c[2] as f32;
        for (m, r) in parse_gpl(MATERIALS_GPL).unwrap().iter().enumerate() {
            for s in 1..SHADES {
                assert!(
                    luma(r[s]) > luma(r[s - 1]),
                    "{} shade {s} is not lighter",
                    MATERIALS[m]
                );
            }
        }
    }

    #[test]
    fn wgsl_material_ids_match_the_palette_rows() {
        for src in [
            include_str!("cdlod.wgsl"),
            include_str!("cdlod_light.wgsl"),
            include_str!("trees.wgsl"),
            include_str!("props.wgsl"),
            include_str!("voxel.wgsl"),
        ] {
            for (row, name) in MATERIALS.iter().enumerate() {
                let decl = format!("const MAT_{}: u32 = {}u;", name.to_uppercase(), row + 1);
                if src.contains(&format!("const MAT_{}:", name.to_uppercase())) {
                    assert!(src.contains(&decl), "expected `{decl}`");
                }
            }
        }
    }
}
