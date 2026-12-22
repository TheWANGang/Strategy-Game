// What the player knows of the world (fog.rs), read by every pass that must not show more.
// Shared by the terrain, forest, fog and light modules (shaders.rs).
//
// One texel per world cell: x: metres into the unknown (negative on land the player has
// seen), y: metres out of sight (negative where someone is looking now), z: the height the fog
// lies on (m; guessed from known land only), w: 1 while fog is on.
@group(0) @binding(16) var vision_map: texture_2d<f32>;

// Quadratic B-spline over the 3x3 cells round a point, the rule parcel borders use, so an edge
// rounds the 100 m cell staircase off. Past the map's edge nothing is known: the unknown deepens
// with the way out.
fn vision_at(world_xz: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(vision_map));
    let cell_m = u.world.y / f32(dims.x);
    let c = world_xz / cell_m - 0.5;
    let i0 = vec2<i32>(round(c));
    let t = c - vec2<f32>(i0);
    var wx = array<f32, 3>(0.5 * (0.5 - t.x) * (0.5 - t.x), 0.75 - t.x * t.x, 0.5 * (0.5 + t.x) * (0.5 + t.x));
    var wz = array<f32, 3>(0.5 * (0.5 - t.y) * (0.5 - t.y), 0.75 - t.y * t.y, 0.5 * (0.5 + t.y) * (0.5 + t.y));
    var s = vec4<f32>(0.0);
    for (var k = 0; k < 9; k++) {
        let q = clamp(i0 + vec2<i32>(k % 3 - 1, k / 3 - 1), vec2<i32>(0), dims - 1);
        s += textureLoad(vision_map, q, 0) * wx[k % 3] * wz[k / 3];
    }
    let out = max(max(-world_xz, world_xz - u.world.yz), vec2<f32>(0.0));
    let far = length(out);
    return s + vec4<f32>(far, far, 0.0, 0.0);
}

fn fog_is_on() -> bool {
    return textureLoad(vision_map, vec2<i32>(0), 0).w > 0.5;
}

// How far into the unknown (m) land still hints at itself: faintly through thin fog close by,
// and as mountain tops standing out of it. Nothing further out is ever drawn. Keep in step with
// fog.rs `HINT_M`.
const HINT_M: f32 = 3000.0;
// What people built is no hint: it is hidden from here on.
const BUILT_CUT_M: f32 = 40.0;

fn unknown_beyond(local_xz: vec2<f32>, m: f32) -> bool {
    return fog_is_on() && vision_at(local_xz + u.origin.xz).x > m;
}

// Is this place (local m) hidden from the player altogether?
fn is_unknown(local_xz: vec2<f32>) -> bool {
    return unknown_beyond(local_xz, HINT_M);
}
