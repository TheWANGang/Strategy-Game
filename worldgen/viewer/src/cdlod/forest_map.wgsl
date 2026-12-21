// Forest map: one texel per 24 m lattice cell around the view, written once per view change.
// Each texel says whether a tree stands in the cell and what it is:
//   x, z: the trunk foot's offset from the cell centre (m), y: ground height under it (m),
//   w: 0 for no tree, else height_m + 100 * (foliage material + 32 * form).
// What grows here is a worldgen fact (land cover, cover.wgsl); this pass only places each tree
// and keeps it off water, channels, cliffs, paths and plots.

// Settlement decoration (settlement.rs): path segments and plots in local metres.
struct Deco {
    counts: vec4<u32>,                 // x: segments, y: plots
    segs: array<vec4<f32>, 256>,       // p0.xz, p1.xz
    plots: array<vec4<f32>, 128>,      // [cx, cz, yaw, kind], [half x, half z, 0, 0]
}
@group(0) @binding(6) var<storage, read> deco: Deco;
@group(1) @binding(2) var forest_out: texture_storage_2d<rgba32float, write>;

// The cells holding a tree, appended as the map is written, with the indirect draw's
// arguments (6 vertices per tree box).
struct TreeList {
    vertex_count: u32,
    instance_count: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
}
@group(1) @binding(3) var<storage, read_write> tree_args: TreeList;
@group(1) @binding(4) var<storage, read_write> tree_cells: array<u32>;

fn list_tree(texel: vec2<i32>) {
    let k = atomicAdd(&tree_args.instance_count, 1u);
    tree_cells[k] = u32(texel.y) * u32(fu.map.w) + u32(texel.x);
}

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ba = b - a;
    let h = clamp(dot(p - a, ba) / max(dot(ba, ba), 1e-4), 0.0, 1.0);
    return length(p - a - ba * h);
}

fn plot_local(p: vec2<f32>, k: u32) -> vec2<f32> {
    let c = deco.plots[k * 2u];
    let d = p - c.xy;
    let cs = cos(c.z);
    let sn = sin(c.z);
    return vec2<f32>(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
}

fn cleared(local_xz: vec2<f32>) -> bool {
    var hit = u.hearth.w > 0.5 && length(local_xz - u.hearth.xz) < 28.0;
    let n_plots = min(deco.counts.y, 64u);
    for (var k = 0u; k < n_plots; k++) {
        let q = plot_local(local_xz, k);
        let half = deco.plots[k * 2u + 1u].xy + vec2<f32>(6.0);
        hit = hit || (abs(q.x) < half.x && abs(q.y) < half.y);
    }
    let n_segs = min(deco.counts.x, 256u);
    for (var k = 0u; k < n_segs; k++) {
        let sg = deco.segs[k];
        hit = hit || seg_dist(local_xz, sg.xy, sg.zw) < 9.0;
    }
    return hit;
}

// Added to a tree's code when it turns early (see forest.wgsl).
const AUTUMN_FLAG: f32 = 25600.0;

fn tree_code(h: f32, mat: u32, form: u32) -> f32 {
    return h + 100.0 * f32(mat + 32u * form);
}

@compute @workgroup_size(8, 8)
fn cs_forest_map(@builtin(global_invocation_id) gid: vec3<u32>) {
    let side = u32(fu.map.w);
    if gid.x >= side || gid.y >= side {
        return;
    }
    let sp_m = fu.map.z;
    let texel = vec2<i32>(gid.xy);
    let centre = fu.map.xy + (vec2<f32>(gid.xy) + 0.5) * sp_m;
    let seed = tree_seed(fu.cell0.xy + texel);

    // A planted landmark (the big oak on a settlement green) takes over its cell.
    for (var k = 0; k < fu.cell0.z; k++) {
        let lm = fu.landmarks[k];
        if all(vec2<i32>(floor((lm.xz - fu.map.xy) / sp_m)) == texel) {
            let off = lm.xz - centre;
            let bed = ground_at(lm.xz + u.origin.xz);
            textureStore(forest_out, texel, vec4<f32>(off.x, bed, off.y, tree_code(lm.w, foliage_mat(SP_OAK), FORM_BROADLEAF)));
            list_tree(texel);
            return;
        }
    }

    let jit = vec2<f32>(seed_rnd(seed, 1u), seed_rnd(seed, 2u)) - 0.5;
    let off = jit * 0.82 * sp_m;
    let local_xz = centre + off;
    let world_xz = local_xz + u.origin.xz;
    let none = vec4<f32>(0.0);

    if !in_tile(world_xz) || cleared(local_xz) {
        textureStore(forest_out, texel, none);
        return;
    }

    // The ground at the foot and four neighbours, in one loop so `synth_at` is inlined once.
    let step_m = max(synth_texel(), 1.0);
    var dirs = array<vec2<f32>, 5>(vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(-1.0, 0.0), vec2<f32>(0.0, -1.0));
    var g: array<vec4<f32>, 5>;
    for (var k = 0; k < 5; k++) {
        g[k] = sample_tile(world_xz + dirs[k] * step_m);
    }
    let s = g[0];
    let bed = s.r;
    let is_water = s.g > NO_WATER * 0.5 && s.g >= bed - 0.5;
    let slope = 1.0 - normalize(vec3<f32>(g[3].r - g[1].r, 2.0 * step_m, g[4].r - g[2].r)).y;

    let cv = cover_at(world_xz);
    if is_water || s.b < 14.0 || slope > 0.3 || cv.sp_a == SP_NONE {
        textureStore(forest_out, texel, none);
        return;
    }

    // Canopy decides how many lattice sites hold a tree: closed stands keep them all, open
    // woodland and scrub thin out.
    let canopy = cv.canopy * settlement_keep(local_xz);
    if seed_rnd(seed, 3u) > smoothstep(0.03, 0.72, canopy) {
        textureStore(forest_out, texel, none);
        return;
    }

    // Forest edge: a mantle of lower trees where the canopy falls away within about 60 m.
    let around = min(
        min(canopy_at(world_xz + vec2<f32>(60.0, 0.0)), canopy_at(world_xz - vec2<f32>(60.0, 0.0))),
        min(canopy_at(world_xz + vec2<f32>(0.0, 60.0)), canopy_at(world_xz - vec2<f32>(0.0, 60.0))),
    );
    let edge = clamp((canopy - around) * 2.5 + (1.0 - settlement_keep(local_xz)) * 2.0, 0.0, 1.0);

    // The stand's dominant species, with its companion mixed in by share.
    let sp = select(cv.sp_b, cv.sp_a, seed_rnd(seed, 4u) < cv.mix || cv.sp_b == SP_NONE);

    // Stature: young stands are low; edges and sparse ground carry smaller trees.
    let stature = (0.5 + 0.5 * smoothstep(0.0, 0.6, cv.age))
        * (1.0 - 0.4 * edge)
        * (0.75 + 0.25 * smoothstep(0.15, 0.8, canopy))
        * (0.85 + 0.3 * seed_rnd(seed, 5u));
    // Height: true size times the shared exaggeration (mod.rs SIZE_EXAGGERATION = 2).
    let h = 18.0 * 1.1 * 2.0 * (0.82 + 0.44 * seed_rnd(seed, 6u)) * stature;
    // A few deciduous trees turn early; flagged, so the trace can keep them green while they
    // are too small to read as a tree rather than a speck.
    let autumn = species_is_deciduous(sp) && seed_rnd(seed, 7u) > 0.97;
    let code = tree_code(min(h, 99.0), foliage_mat(sp), tree_form(sp)) + select(0.0, AUTUMN_FLAG, autumn);
    textureStore(forest_out, texel, vec4<f32>(off.x, bed, off.y, code));
    list_tree(texel);
}
