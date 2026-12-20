// ART DIRECTION: props (see art/README.md). Prepended to the forest shader.
//
// What a boulder, cobble, reed bed, shrub and hearth is made of: a few simple solids each.
// The engine (prop_fields.wgsl) decides sites, draws boxes and hits the solids. `Site`,
// `PART_*` and `u` come from the engine.

// One solid of a prop: centre (local m), radius across, half-height, part kind (PART_*),
// material and tone. r = 0: no solid.
struct Prim {
    c: vec3<f32>,
    r: f32,
    ry: f32,
    kind: u32,
    mat: u32,
    tone: f32,
}

fn prop_prim(s: Site, k: u32) -> Prim {
    var p: Prim;
    p.r = 0.0;
    p.kind = PART_SPHEROID;
    let w = s.size;
    // Seeded offsets round the base, the same every frame.
    let a = (f32(k) + s.seed * 6.0) * 2.39996; // golden angle
    let j = fract(s.seed * 7.31 + f32(k) * 0.618);
    let ring = vec3<f32>(cos(a), 0.0, sin(a));
    switch s.kind {
        case 0u: { // boulder: a main stone and a smaller one leaning on it, half sunk
            if k < 2u {
                let r = w * select(0.5, 0.3, k == 1u);
                p.c = s.base + select(vec3<f32>(0.0), ring * w * 0.42, k == 1u) + vec3<f32>(0.0, r * 0.25, 0.0);
                p.r = r;
                p.ry = r * (0.62 + j * 0.2);
                p.mat = MAT_ROCK;
                p.tone = (s.seed - 0.5) + select(0.0, -0.3, k == 1u);
            }
        }
        case 1u: { // cobble: one flat stone just out of the water
            if k == 0u {
                p.c = s.base + vec3<f32>(0.0, w * 0.08, 0.0);
                p.r = w * 0.5;
                p.ry = w * 0.22;
                p.mat = MAT_ROCK;
                p.tone = s.seed - 0.3;
            }
        }
        case 2u: { // reeds: a clump of upright blades
            if k < 5u {
                let hgt = w * (0.9 + j * 0.6);
                p.kind = PART_CONE;
                p.r = max(w * 0.12, u.eye.w * 0.35);
                p.ry = hgt * 0.5;
                p.c = s.base + ring * w * 0.38 * (0.3 + j) + vec3<f32>(0.0, hgt * 0.5, 0.0);
                p.mat = MAT_MARSH;
                p.tone = (j - 0.5) * 0.8;
            }
        }
        case 3u: { // shrub: three clumps, the middle one highest
            if k < 3u {
                let r = w * select(0.3, 0.38, k == 0u);
                p.c = s.base + select(ring * w * 0.3, vec3<f32>(0.0), k == 0u) + vec3<f32>(0.0, r * select(0.8, 1.1, k == 0u), 0.0);
                p.r = r;
                p.ry = r * 0.85;
                p.mat = MAT_LUSH;
                p.tone = (s.seed - 0.5) + select(-0.3, 0.2, k == 0u);
            }
        }
        default: { // hearth: a ring of stones round a fire
            if k < 5u {
                let ang = f32(k) * 1.2566 + s.seed;
                let r = w * 0.16;
                p.c = s.base + vec3<f32>(cos(ang), 0.0, sin(ang)) * w * 0.42 + vec3<f32>(0.0, r * 0.3, 0.0);
                p.r = r;
                p.ry = r * 0.7;
                p.mat = MAT_ROCK;
                p.tone = -0.8;
            } else {
                p.kind = PART_CONE;
                p.r = w * 0.34;
                p.ry = w * 0.45;
                p.c = s.base + vec3<f32>(0.0, w * 0.45, 0.0);
                p.mat = MAT_EMBER;
                p.tone = 0.6;
            }
        }
    }
    return p;
}


// Rock forms from worldgen (landmarks.rs), drawn by prop_fields.wgsl. Kind 0: a sea stack,
// a jointed column from the sea floor with a turf cap. Kind 1: a granite tor, a pile of
// rounded blocks. `base` is on the ground, `top` the height of the top (local m).
fn rock_form_prim(kind: u32, base: vec3<f32>, top: f32, r: f32, seed: f32, k: u32) -> Prim {
    var p: Prim;
    p.r = 0.0;
    p.kind = PART_SPHEROID;
    p.mat = MAT_ROCK;
    let j = fract(seed * 7.31 + f32(k) * 0.618);
    let a = (f32(k) + seed * 6.0) * 2.39996;
    let lean = vec3<f32>(cos(a), 0.0, sin(a));
    let h = max(top - base.y, r * 0.5);
    if kind == 0u {
        // Stack: three jointed blocks, each narrower and set a little off the one below,
        // standing from the sea floor; a thin turf cap on top.
        let sea = u.world.w;
        let above = top - sea;
        if k < 3u {
            let lo = select(base.y, sea + above * (f32(k) / 3.0) - r * 0.1, k > 0u);
            let hi = sea + above * (f32(k + 1u) / 3.0);
            p.kind = PART_TRUNK;
            p.r = r * (1.0 - 0.14 * f32(k)) * (0.9 + j * 0.2);
            p.ry = (hi - lo) * 0.5;
            p.c = vec3<f32>(base.x, (lo + hi) * 0.5, base.z) + lean * r * 0.12 * f32(k);
            p.tone = (seed - 0.5) * 0.6 + (j - 0.5) * 0.5;
        } else {
            p.r = r * 0.66;
            p.ry = r * 0.12;
            p.c = vec3<f32>(base.x, top, base.z) + lean * r * 0.24;
            p.mat = MAT_GRASS;
            p.tone = 0.2;
        }
    } else if k < 4u { // tor: blocks stacked, each smaller and set a little off
        let f = 1.0 - f32(k) * 0.22;
        let bh = h / 3.2;
        p.r = r * f * (0.85 + j * 0.3);
        p.ry = bh * 0.62;
        p.c = base + vec3<f32>(0.0, bh * (f32(k) + 0.45), 0.0) + lean * r * 0.18 * f32(k);
        p.tone = (j - 0.5) * 0.8 - f32(k) * 0.1;
    }
    return p;
}
