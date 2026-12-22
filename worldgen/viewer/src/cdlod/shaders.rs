//! Which files make up each shader module. The `art/` files hold the look (art/README.md);
//! the files beside this one are the engine. WGSL declarations may come in any order.

macro_rules! art {
    ($f:literal) => {
        include_str!(concat!("../../art/", $f))
    };
}

pub const TERRAIN: &str = concat!(
    art!("materials.wgsl"),
    art!("light.wgsl"),
    art!("ground.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("synth.wgsl"),
    include_str!("deco.wgsl"),
    include_str!("cdlod.wgsl"),
    include_str!("ground_expand.wgsl"),
    include_str!("ground_material.wgsl"),
    include_str!("ground_light.wgsl"),
    include_str!("ground_surface.wgsl")
);

pub const LIGHT: &str = concat!(
    art!("materials.wgsl"),
    art!("light.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("cdlod_light.wgsl")
);

pub const TREE_PARTS: &str = concat!(
    art!("materials.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("synth.wgsl"),
    include_str!("deco.wgsl"),
    include_str!("forest_common.wgsl"),
    include_str!("forest_map.wgsl"),
    art!("conifers.wgsl"),
    art!("trees.wgsl"),
    include_str!("tree_parts.wgsl")
);

pub const FOREST: &str = concat!(
    art!("materials.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("synth.wgsl"),
    include_str!("deco.wgsl"),
    include_str!("forest_common.wgsl"),
    art!("conifers.wgsl"),
    art!("houses.wgsl"),
    art!("props.wgsl"),
    include_str!("house_fields.wgsl"),
    include_str!("forest.wgsl"),
    include_str!("prop_fields.wgsl")
);

pub const ALL: [&str; 4] = [TERRAIN, LIGHT, TREE_PARTS, FOREST];

/// The files of each module, relative to the viewer crate, in the order of the consts above.
const FILES: [&[&str]; 4] = [
    &["art/materials.wgsl", "art/light.wgsl", "art/ground.wgsl", "src/cdlod/cover.wgsl", "src/cdlod/canopy.wgsl", "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl", "src/cdlod/synth.wgsl", "src/cdlod/deco.wgsl", "src/cdlod/cdlod.wgsl", "src/cdlod/ground_expand.wgsl", "src/cdlod/ground_material.wgsl", "src/cdlod/ground_light.wgsl", "src/cdlod/ground_surface.wgsl"],
    &["art/materials.wgsl", "art/light.wgsl", "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl", "src/cdlod/cdlod_light.wgsl"],
    &[
        "art/materials.wgsl",
        "src/cdlod/cover.wgsl",
        "src/cdlod/canopy.wgsl",
        "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl",
        "src/cdlod/synth.wgsl",
        "src/cdlod/deco.wgsl",
        "src/cdlod/forest_common.wgsl",
        "src/cdlod/forest_map.wgsl",
        "art/conifers.wgsl",
        "art/trees.wgsl",
        "src/cdlod/tree_parts.wgsl",
    ],
    &[
        "art/materials.wgsl",
        "src/cdlod/cover.wgsl",
        "src/cdlod/canopy.wgsl",
        "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl",
        "src/cdlod/synth.wgsl",
        "src/cdlod/deco.wgsl",
        "src/cdlod/forest_common.wgsl",
        "art/conifers.wgsl",
        "art/houses.wgsl",
        "art/props.wgsl",
        "src/cdlod/house_fields.wgsl",
        "src/cdlod/forest.wgsl",
        "src/cdlod/prop_fields.wgsl",
    ],
];

/// Shaders for the next renderer made come from this viewer crate dir (`--anim-ab`'s A side).
#[cfg(not(target_arch = "wasm32"))]
pub static OVERRIDE_DIR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Shader source for module `i` of `ALL`. With `VIEWER_SHADER_DIR=<viewer crate dir>` set
/// (native only), the files are read from disk at startup, so a shader edit needs no rebuild.
pub fn source(i: usize) -> std::borrow::Cow<'static, str> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(dir) = OVERRIDE_DIR.lock().unwrap().clone().or_else(|| std::env::var("VIEWER_SHADER_DIR").ok()) {
        let mut s = String::new();
        for f in FILES[i] {
            let path = std::path::Path::new(&dir).join(f);
            match std::fs::read_to_string(&path) {
                Ok(t) => s.push_str(&t),
                Err(e) => {
                    eprintln!("VIEWER_SHADER_DIR: {}: {e}; using built-in shaders", path.display());
                    return ALL[i].into();
                }
            }
        }
        return s.into();
    }
    ALL[i].into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_lists_match_the_built_in_modules() {
        let dir = env!("CARGO_MANIFEST_DIR");
        for (i, files) in super::FILES.iter().enumerate() {
            let s: String =
                files.iter().map(|f| std::fs::read_to_string(std::path::Path::new(dir).join(f)).unwrap()).collect();
            assert_eq!(s, super::ALL[i], "module {i}");
        }
    }
}
