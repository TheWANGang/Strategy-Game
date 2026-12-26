// The tree lattice and the far canopy, shared by the ground shader (cdlod.wgsl), the forest
// map (forest_map.wgsl) and the tree shader (forest.wgsl). cover.wgsl comes first (mod.rs).
//
// Every tree stands on a world-fixed 24 m lattice cell, with its jitter, thinning and seed
// from the cell. Close up each tree is a field traced inside its own screen box (forest.wgsl).
// Where the lattice spans under 2 art pixels the trees hand over, cell by cell, to the
// canopy drawn by the ground: a height field of crown groups whose finest octave is the same
// trees as domes, each octave fading in once it spans about 3 px. A cell shows either its
// tree or its patch of canopy, never both, decided by one random number per cell against the
// zoom's tree share, so the handover moves one lattice cell (about a pixel) at a time.

const TREE_SPACING_M: f32 = 24.0;

fn hash_u(x: u32) -> u32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}

// A tree's seed from its global lattice cell.
fn tree_seed(c: vec2<i32>) -> u32 {
    return hash_u(bitcast<u32>(c.x) ^ hash_u(bitcast<u32>(c.y) ^ 0x7F4A7C15u));
}

fn seed_rnd(seed: u32, salt: u32) -> f32 {
    return f32(hash_u(seed ^ (salt * 0x9E3779B9u)) & 0xffffffu) / 16777216.0;
}

// Share of lattice cells drawn as single trees at this art pixel size (m): all of them while
// the lattice spans 2 px or more, none once it spans 1 px or less.
fn tree_share_at(px: f32) -> f32 {
    return smoothstep(0.0, 1.0, clamp(TREE_SPACING_M / max(px, 1e-3) - 1.0, 0.0, 1.0));
}

// Whether the lattice cell with this seed shows its single tree (else its canopy patch).
fn cell_shows_tree(seed: u32, share: f32) -> bool {
    return share >= 1.0 || seed_rnd(seed, 10u) < share;
}

// Crowns seen as domes on a world-fixed jittered lattice of spacing `lam` (m): 1 at a dome's
// top, 0 in the gaps between domes.
fn domes(world: vec2<f32>, lam: f32, salt: u32) -> f32 {
    let q = world / lam;
    let c = vec2<i32>(floor(q));
    var best = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let k = c + vec2<i32>(i, j);
            let centre = vec2<f32>(k) + 0.5 + (vec2<f32>(cv_hash(k, salt), cv_hash(k, salt + 1u)) - 0.5) * 0.7;
            let r = 0.62 + 0.2 * cv_hash(k, salt + 2u);
            let d = length(q - centre) / r;
            best = max(best, 1.0 - d * d);
        }
    }
    return best;
}

// The real trees seen as domes: the same lattice, jitter and thinning as the forest map.
fn tree_domes(world: vec2<f32>, dens: f32) -> f32 {
    let c = vec2<i32>(floor(world / TREE_SPACING_M));
    var best = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let k = c + vec2<i32>(i, j);
            let seed = tree_seed(k);
            if seed_rnd(seed, 3u) > dens {
                continue;
            }
            let jit = vec2<f32>(seed_rnd(seed, 1u), seed_rnd(seed, 2u)) - 0.5;
            let centre = (vec2<f32>(k) + 0.5 + jit * 0.82) * TREE_SPACING_M;
            let d = length(world - centre) / (0.56 * TREE_SPACING_M);
            best = max(best, 1.0 - d * d);
        }
    }
    return best;
}

struct Canopy {
    occ: f32,  // > 0 where canopy stands
    top: f32,  // canopy height above the ground (m)
    mat: u32,
    tone: f32,
}

// The canopy at a world point (`local_xz` in floating-origin metres, `px` the art pixel in
// metres). `ok`: whether trees may stand here at all (dry land in the loaded tile).
fn canopy_at_px(world: vec2<f32>, local_xz: vec2<f32>, px: f32, ok: bool) -> Canopy {
    var o: Canopy;
    let cv = cover_at(world);
    let c = cv.canopy * settlement_keep(local_xz);
    let dens = smoothstep(0.03, 0.72, c);
    var fbm = (cv_noise(world / 192.0, 401u) - 0.5) * 0.5;
    fbm += (cv_noise(world / 96.0, 402u) - 0.5) * 0.32 * smoothstep(2.0, 4.0, 96.0 / px);
    fbm += (cv_noise(world / 48.0, 403u) - 0.5) * 0.22 * smoothstep(2.0, 4.0, 48.0 / px);
    o.occ = select(-1.0, dens - 0.5 + fbm * 1.4, ok && cv.sp_a != SP_NONE);
    let hs = 36.0 * (0.5 + 0.5 * smoothstep(0.0, 0.6, cv.age)) * (0.75 + 0.25 * smoothstep(0.15, 0.8, c));
    // Crown groups at four scales, from stands down to the trees themselves.
    let fs = smoothstep(2.5, 6.0, 192.0 / px);
    let f0 = smoothstep(2.5, 6.0, 96.0 / px);
    let f1 = smoothstep(2.0, 4.0, 48.0 / px);
    let f2 = smoothstep(1.4, 2.6, TREE_SPACING_M / px);
    // From far away the regular lattices read as a weave; a loose roll of the canopy instead.
    let far = far_view(px);
    var bump = 0.6 * far * (cv_noise(world / 430.0, 404u) * 0.6 + cv_noise(world / 210.0, 405u) * 0.4 - 0.5);
    if fs > 0.0 {
        bump += 0.5 * fs * (1.0 - far) * (domes(world, 192.0, 400u) - 0.5);
    }
    if f0 > 0.0 {
        bump += 0.4 * f0 * (domes(world, 96.0, 410u) - 0.5);
    }
    if f1 > 0.0 {
        bump += 0.3 * f1 * (domes(world, 48.0, 420u) - 0.5);
    }
    if f2 > 0.0 {
        bump += 0.35 * f2 * (tree_domes(world, dens) - 0.5);
    }
    o.top = hs * (1.0 + bump * 0.7);
    // The stand's two species in world-fixed patches, broader from far away, where the wood's
    // own leading colour takes over (art/materials.wgsl `wood_mat`); low parts of the canopy lie in its own
    // shade, so gaps between crown groups step darker.
    let patchy = mix(cv_noise(world / 70.0, 406u), cv_noise(world / 330.0, 407u), far);
    let sp = select(cv.sp_b, cv.sp_a, patchy < cv.mix || cv.sp_b == SP_NONE);
    o.mat = foliage_mat(sp);
    if patchy < far * 0.72 {
        o.mat = wood_mat(habitat_at(world, px), o.mat);
    }
    o.tone = (cv_noise_px(world, 130.0, 408u, px) - 0.5) * 0.5 + bump * 2.2 - 2.1;
    // Deciduous stands follow the season like their trees: turned in autumn, and in winter
    // bare crowns in the floor's muted tones, as single bare trees over their floor read.
    if species_is_deciduous(sp) && sp != SP_LARCH {
        let leaf = leaf_amount(cv_noise(world / 90.0, 409u) - 0.5);
        if has_turned(cv_noise(world / 70.0, 411u)) {
            o.mat = MAT_AUTUMN;
        } else if is_fresh(cv_noise(world / 40.0, 413u)) {
            o.mat = MAT_BIRCH;
        }
        if leaf < 0.12 {
            // Bare crowns: the same stands, in the brown of twigs and fallen leaves.
            o.mat = select(MAT_BARK, MAT_LITTER, cv_noise(world / 24.0, 412u) > 0.62);
            o.tone = o.tone * 0.6 + 0.3;
        }
    }
    return o;
}
