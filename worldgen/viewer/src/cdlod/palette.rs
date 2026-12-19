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
    "smoke",
    "floor",
    // Foliage by species (cover.wgsl `foliage_mat`); conifer and broadleaf cover the rest.
    "pine",
    "beech",
    "oak",
    "birch",
    "willow",
    "holm",
    "larch",
    // Pale, dark-banded birch bark (baked into the tree atlas).
    "birchbark",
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

/// Swatch size in texels (one texel per art pixel).
pub const SWATCH: usize = 32;

/// Ground swatches (brief 5.2): 32×32 greyscale PNGs, one per ground material, drawn at
/// art-pixel size. Grey encodes a shade offset: 0 = −2, 64 = −1, 128 = base, 192 = +1, 255 = +2.
pub const SWATCH_PNGS: &[(&str, &[u8])] = &[
    ("grass", include_bytes!("../../assets/swatches/grass.png")),
    ("steppe", include_bytes!("../../assets/swatches/steppe.png")),
    ("soil", include_bytes!("../../assets/swatches/soil.png")),
    ("sand", include_bytes!("../../assets/swatches/sand.png")),
    ("rock", include_bytes!("../../assets/swatches/rock.png")),
    ("snow", include_bytes!("../../assets/swatches/snow.png")),
    ("lush", include_bytes!("../../assets/swatches/lush.png")),
    ("marsh", include_bytes!("../../assets/swatches/marsh.png")),
    (
        "heather",
        include_bytes!("../../assets/swatches/heather.png"),
    ),
    ("mud", include_bytes!("../../assets/swatches/mud.png")),
    // Forest floor shares the lush clusters (moss and leaf litter) until it gets its own.
    ("floor", include_bytes!("../../assets/swatches/lush.png")),
];

/// Decodes one swatch to `SWATCH²` grey bytes (8-bit greyscale or RGB(A); red is used).
pub fn decode_swatch(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("png too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    if info.width as usize != SWATCH || info.height as usize != SWATCH {
        return Err(format!(
            "swatch is {}×{}, expected {SWATCH}×{SWATCH}",
            info.width, info.height
        ));
    }
    let ch = info.color_type.samples();
    Ok(buf[..info.buffer_size()].chunks(ch).map(|p| p[0]).collect())
}

/// Uploads all swatches as one R8Unorm atlas, `SWATCH` wide, one `SWATCH`-tall band per
/// material row. Materials without a swatch are flat (128).
pub fn create_swatch_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let mut atlas = vec![128u8; SWATCH * SWATCH * MATERIALS.len()];
    for (name, bytes) in SWATCH_PNGS {
        let row = MATERIALS
            .iter()
            .position(|m| m == name)
            .expect("swatch for unknown material");
        let px = decode_swatch(bytes).unwrap_or_else(|e| panic!("assets/swatches/{name}.png: {e}"));
        atlas[row * SWATCH * SWATCH..(row + 1) * SWATCH * SWATCH].copy_from_slice(&px);
    }
    let size = wgpu::Extent3d {
        width: SWATCH as u32,
        height: (SWATCH * MATERIALS.len()) as u32,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ground swatches"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &atlas,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SWATCH as u32),
            rows_per_image: Some(size.height),
        },
        size,
    );
    tex.create_view(&Default::default())
}

/// Baked tree impostor atlases (examples/bake_trees.rs): material + tone, and view normals.
pub const TREE_MAT_PNG: &[u8] = include_bytes!("../../assets/trees/trees_mat.png");
pub const TREE_NRM_PNG: &[u8] = include_bytes!("../../assets/trees/trees_nrm.png");

/// Decodes an 8-bit RGBA PNG and uploads it as an Rgba8Unorm texture (read with `textureLoad`).
pub fn create_rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bytes: &[u8],
    label: &str,
) -> wgpu::TextureView {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = dec.read_info().expect(label);
    let mut buf = vec![0; reader.output_buffer_size().expect(label)];
    let info = reader.next_frame(&mut buf).expect(label);
    assert_eq!(
        info.color_type,
        png::ColorType::Rgba,
        "{label}: expected RGBA"
    );
    let size = wgpu::Extent3d {
        width: info.width,
        height: info.height,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &buf[..info.buffer_size()],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * info.width),
            rows_per_image: Some(info.height),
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
    fn shipped_swatches_decode() {
        for (name, bytes) in SWATCH_PNGS {
            let px = decode_swatch(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(px.len(), SWATCH * SWATCH, "{name}");
        }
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
            include_str!("houses.wgsl"),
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
