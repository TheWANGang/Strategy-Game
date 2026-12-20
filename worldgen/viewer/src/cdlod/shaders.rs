//! Which files make up each shader module. The `art/` files hold the look (art/README.md);
//! the files beside this one are the engine. WGSL declarations may come in any order.

macro_rules! art {
    ($f:literal) => {
        include_str!(concat!("../../art/", $f))
    };
}

pub const TERRAIN: &str = concat!(
    art!("materials.wgsl"),
    art!("ground.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("cdlod.wgsl")
);

pub const LIGHT: &str = concat!(
    art!("materials.wgsl"),
    art!("light.wgsl"),
    include_str!("cdlod_light.wgsl")
);

pub const TILE_SYNTH: &str = include_str!("tile_synth.wgsl");

pub const FOREST_MAP: &str = concat!(
    art!("materials.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("forest_common.wgsl"),
    include_str!("forest_map.wgsl")
);

pub const TREE_PARTS: &str = concat!(
    art!("materials.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("forest_common.wgsl"),
    art!("trees.wgsl"),
    include_str!("tree_parts.wgsl")
);

pub const FOREST: &str = concat!(
    art!("materials.wgsl"),
    include_str!("cover.wgsl"),
    include_str!("canopy.wgsl"),
    include_str!("forest_common.wgsl"),
    art!("houses.wgsl"),
    art!("props.wgsl"),
    include_str!("house_fields.wgsl"),
    include_str!("forest.wgsl"),
    include_str!("prop_fields.wgsl")
);

pub const ALL: [&str; 6] = [TERRAIN, LIGHT, TILE_SYNTH, FOREST_MAP, TREE_PARTS, FOREST];
