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
    art!("weather.wgsl"),
    art!("ground.wgsl"),
    art!("farms.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("rail_ground.wgsl"),
    include_str!("synth.wgsl"),
    include_str!("deco.wgsl"),
    include_str!("cdlod.wgsl"),
    include_str!("ground_expand.wgsl"),
    include_str!("ground_material.wgsl"),
    include_str!("ground_light.wgsl"),
    include_str!("ground_surface.wgsl"),
    include_str!("ground_plants.wgsl")
);

pub const LIGHT: &str = concat!(
    art!("materials.wgsl"),
    art!("light.wgsl"),
    art!("weather.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("atlas.wgsl"),
    include_str!("cdlod_light.wgsl")
);

pub const TREE_PARTS: &str = concat!(
    art!("materials.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("rail_ground.wgsl"),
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
    include_str!("rail_ground.wgsl"),
    include_str!("synth.wgsl"),
    include_str!("deco.wgsl"),
    include_str!("forest_common.wgsl"),
    art!("conifers.wgsl"),
    art!("houses.wgsl"),
    art!("farm_plants.wgsl"),
    art!("railway.wgsl"),
    art!("ships.wgsl"),
    art!("boats.wgsl"),
    art!("props.wgsl"),
    art!("fire.wgsl"),
    art!("citizens.wgsl"),
    art!("cats.wgsl"),
    art!("sheep.wgsl"),
    art!("cattle.wgsl"),
    art!("birds.wgsl"),
    art!("wolves.wgsl"),
    art!("wagons.wgsl"),
    include_str!("house_fields.wgsl"),
    include_str!("forest.wgsl"),
    include_str!("rail_fields.wgsl"),
    include_str!("ship_fields.wgsl"),
    include_str!("prop_fields.wgsl"),
    include_str!("citizen_fields.wgsl"),
    include_str!("bird_fields.wgsl")
);

pub const THINGS: &str = concat!(include_str!("atlas.wgsl"), include_str!("things.wgsl"));

pub const UNKNOWN: &str = concat!(
    art!("materials.wgsl"),
    art!("unknown.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("noise.wgsl"),
    include_str!("unknown.wgsl")
);

pub const ALL: [&str; 6] = [TERRAIN, LIGHT, TREE_PARTS, FOREST, THINGS, UNKNOWN];

/// The files of each module, relative to the viewer crate, in the order of the consts above.
const FILES: [&[&str]; 6] = [
    &["art/materials.wgsl", "art/light.wgsl", "art/weather.wgsl", "art/ground.wgsl", "art/farms.wgsl", "src/cdlod/cover.wgsl", "src/cdlod/canopy.wgsl", "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl", "src/cdlod/rail_ground.wgsl", "src/cdlod/synth.wgsl", "src/cdlod/deco.wgsl", "src/cdlod/cdlod.wgsl", "src/cdlod/ground_expand.wgsl", "src/cdlod/ground_material.wgsl", "src/cdlod/ground_light.wgsl", "src/cdlod/ground_surface.wgsl", "src/cdlod/ground_plants.wgsl"],
    &["art/materials.wgsl", "art/light.wgsl", "art/weather.wgsl", "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl", "src/cdlod/atlas.wgsl", "src/cdlod/cdlod_light.wgsl"],
    &[
        "art/materials.wgsl",
        "src/cdlod/cover.wgsl",
        "src/cdlod/canopy.wgsl",
        "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl",
        "src/cdlod/rail_ground.wgsl",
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
        "src/cdlod/rail_ground.wgsl",
        "src/cdlod/synth.wgsl",
        "src/cdlod/deco.wgsl",
        "src/cdlod/forest_common.wgsl",
        "art/conifers.wgsl",
        "art/houses.wgsl",
        "art/farm_plants.wgsl",
        "art/railway.wgsl",
        "art/ships.wgsl",
        "art/boats.wgsl",
        "art/props.wgsl",
        "art/fire.wgsl",
        "art/citizens.wgsl",
        "art/cats.wgsl",
        "art/sheep.wgsl",
        "art/cattle.wgsl",
        "art/birds.wgsl",
        "art/wolves.wgsl",
        "art/wagons.wgsl",
        "src/cdlod/house_fields.wgsl",
        "src/cdlod/forest.wgsl",
        "src/cdlod/rail_fields.wgsl",
        "src/cdlod/ship_fields.wgsl",
        "src/cdlod/prop_fields.wgsl",
        "src/cdlod/citizen_fields.wgsl",
        "src/cdlod/bird_fields.wgsl",
    ],
    &["src/cdlod/atlas.wgsl", "src/cdlod/things.wgsl"],
    &["art/materials.wgsl", "art/unknown.wgsl", "src/cdlod/frame.wgsl", "src/cdlod/noise.wgsl", "src/cdlod/unknown.wgsl"],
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

/// The light module with its bind groups moved up by two, for pipelines whose vertex shader is the
/// forest's, with groups of its own.
pub fn light_after_forest() -> String {
    source(1).replace("@group(1)", "@group(3)").replace("@group(0)", "@group(2)")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use wgpu::naga;

    #[test]
    fn citizen_slots_match_the_shader() {
        let want = format!("const MAX_CITIZENS: u32 = {}u;", super::super::citizens::MAX_CITIZENS);
        assert!(super::FOREST.contains(&want), "prop_fields.wgsl should have `{want}`");
    }

    /// Calls in a block, nested blocks included.
    fn calls(b: &naga::Block, out: &mut Vec<naga::Handle<naga::Function>>) {
        use naga::Statement as S;
        for s in b {
            match s {
                S::Call { function, .. } => out.push(*function),
                S::Block(b) => calls(b, out),
                S::If { accept, reject, .. } => {
                    calls(accept, out);
                    calls(reject, out);
                }
                S::Switch { cases, .. } => cases.iter().for_each(|c| calls(&c.body, out)),
                S::Loop { body, continuing, .. } => {
                    calls(body, out);
                    calls(continuing, out);
                }
                _ => {}
            }
        }
    }

    /// Shader compilers inline every call, so a pipeline holds one copy of `synth_at` per path
    /// that reaches it. Six copies took 20 s to compile and Chrome killed its GPU process.
    #[test]
    fn each_entry_point_holds_the_ground_at_most_once() {
        for src in super::ALL {
            let m = naga::front::wgsl::parse_str(src).unwrap();
            // Functions are stored after the ones they call.
            let mut copies = HashMap::new();
            let count = |f: &naga::Function, copies: &HashMap<_, u32>| {
                let mut c = Vec::new();
                calls(&f.body, &mut c);
                c.iter().map(|h| copies[h]).sum::<u32>()
            };
            for (h, f) in m.functions.iter() {
                let n = if f.name.as_deref() == Some("synth_at") { 1 } else { count(f, &copies) };
                copies.insert(h, n);
            }
            for e in &m.entry_points {
                let n = count(&e.function, &copies);
                assert!(n <= 1, "{} inlines synth_at {n} times", e.name);
            }
        }
    }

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
