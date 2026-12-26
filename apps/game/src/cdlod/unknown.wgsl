// Covers land that nobody has seen, after everything else is drawn (unknown.rs). The pass is
// left out altogether while all land is known.
//
// A pixel is covered by where on the ground its dab stands, so a tree at the edge is covered as a
// whole. The bank itself is a height field on a level plane over the land, shaded by its slope: it
// shows nothing of the ground under it. It is worked out once for each art pixel, on a grid pinned
// to the world, so that it does not crawl while panning.

struct Bank {
    grid: vec4<f32>, // xy: the pixel of a corner of the grid, z: art pixel (screen pixels), w: time (s)
    world: vec4<f32>, // x: the side of a cell (m)
}

@group(0) @binding(1) var<uniform> bank: Bank;
@group(0) @binding(2) var g_depth: texture_depth_2d;
@group(0) @binding(3) var g_dab: texture_2d<f32>;
@group(0) @binding(4) var palette: texture_2d<f32>;
// For each cell, how far into the unknown its middle is (m): less than 0 on known land.
@group(0) @binding(5) var into_map: texture_2d<f32>;

@vertex
fn vs_unknown(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((k << 1u) & 2u), f32(k & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// The quadratic B-spline that borders use, so that the cells do not show. Off the map, nothing is
// known.
fn into_unknown(world_xz: vec2<f32>) -> f32 {
    let last = vec2<i32>(textureDimensions(into_map)) - 1;
    let c = world_xz / bank.world.x - 0.5;
    let i = vec2<i32>(round(c));
    let t = c - vec2<f32>(i);
    let wx = vec3<f32>(0.5 * (0.5 - t.x) * (0.5 - t.x), 0.75 - t.x * t.x, 0.5 * (0.5 + t.x) * (0.5 + t.x));
    let wz = vec3<f32>(0.5 * (0.5 - t.y) * (0.5 - t.y), 0.75 - t.y * t.y, 0.5 * (0.5 + t.y) * (0.5 + t.y));
    var sum = 0.0;
    for (var k = 0; k < 9; k++) {
        let q = clamp(i + vec2<i32>(k % 3 - 1, k / 3 - 1), vec2<i32>(0), last);
        sum += textureLoad(into_map, q, 0).r * wx[k % 3] * wz[k / 3];
    }
    let off = length(max(max(-world_xz, world_xz - vec2<f32>(last + 1) * bank.world.x), vec2<f32>(0.0)));
    return select(sum, max(sum, off), off > 0.0);
}

// The world place (m) that a pixel shows at a height over the sea.
fn place_at(px: vec2<f32>, y: f32) -> vec2<f32> {
    let ndc = vec2<f32>(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0);
    let p = (u.inv_view_proj * vec4<f32>(ndc, 0.5, 1.0)).xyz;
    let up = (y - u.origin.y - p.y) / max(u.eye.y, 0.1);
    return p.xz + u.eye.xz * up + u.origin.xz;
}

// Round heaps of one size, 0 to 1 high (x), and how they rise along each axis (yz).
fn heaps(q0: vec2<f32>, salt: u32) -> vec3<f32> {
    let q = q0 + (vec2<f32>(vnoise(q0 * 1.7, salt + 5u), vnoise(q0 * 1.7, salt + 6u)) - 0.5) * 0.3;
    let i = vec2<i32>(floor(q));
    var top = 0.0;
    var rise = vec2<f32>(0.0);
    for (var k = 0; k < 9; k++) {
        let c = i + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let o = vec2<f32>(hash2(c, salt), hash2(c, salt + 1u)) * 0.8 + 0.1;
        let r = 0.5 + 0.45 * hash2(c, salt + 4u);
        let v = vec2<f32>(c) + o - q;
        let z = sqrt(max(r * r - dot(v, v), 0.0));
        if z > top {
            rise = v / max(z, 0.12);
        }
        // They run into each other where they meet.
        let m = max(0.12 - abs(top - z), 0.0) / 0.12;
        top = max(top, z) + m * m * 0.03;
    }
    return vec3<f32>(clamp(top, 0.0, 1.0), rise);
}

struct BankAt {
    rise: vec2<f32>, // along x and z
    high: f32,       // 0 in a fold, 1 on a crown
}

fn bank_at(xz: vec2<f32>, d: f32, finest: f32) -> BankAt {
    var rise = vec2<f32>(0.0);
    var high = 0.0;
    var all = 0.0;
    for (var k = 0; k < BANK_SIZES; k++) {
        let wide = BANK_WIDE[k];
        let stands = bank_stands(wide, d);
        if wide < finest || stands <= 0.0 {
            continue;
        }
        let h = heaps((xz - BANK_WIND * bank.grid.w) / wide, 821u + u32(k) * 7u);
        rise += h.yz * (BANK_TALL[k] * stands / wide);
        let w = stands / (1.0 + 0.004 * wide);
        high += h.x * w;
        all += w;
    }
    return BankAt(rise, high / max(all, 1e-3));
}

@fragment
fn fs_unknown(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let depth = textureLoad(g_depth, px, 0);
    let dab = textureLoad(g_dab, px, 0);
    var ground: vec2<f32>;
    if depth >= 1.0 {
        ground = place_at(frag.xy, u.world.w); // past the edge of the world
    } else if dab.w > 0.5 {
        ground = dab_unpack(dab, frag.xy, depth).xz + u.origin.xz;
    } else {
        let uv = frag.xy / u.screen.xy;
        ground = (u.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0)).xz + u.origin.xz;
    }
    let d = into_unknown(ground);
    if d <= -BANK_SHADOW_M {
        discard;
    }
    let art = bank.grid.z;
    let at = bank.grid.xy + (floor((frag.xy - bank.grid.xy) / art) + 0.5) * art;
    let xz = place_at(at, u.world.w + 250.0);
    let px_m = max(u.eye.w, 0.05);
    let finest = px_m * 9.0;
    let here = bank_at(xz, d, finest);
    // Loose puffs first, closing up further in.
    let cover = bank_cover(d);
    if cover <= 0.0 || here.high < 0.62 * (1.0 - cover) {
        return vec4<f32>(BANK_SHADOW, bank_shadow(d));
    }
    let n = normalize(vec3<f32>(-here.rise.x, 1.0, -here.rise.y));
    let shade = clamp(floor(bank_shade(dot(n, u.sun.xyz) - u.sun.y, here.high, d) + 0.5), 0.0, 5.0);
    return vec4<f32>(textureLoad(palette, vec2<i32>(i32(shade), i32(MAT_CLOUDBANK) - 1), 0).rgb, 1.0);
}
