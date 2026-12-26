// Hash and value noise shared by the terrain, the tile bake and the forest modules.

fn hash2(c: vec2<i32>, salt: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x9E3779B1u) ^ (bitcast<u32>(c.y) * 0x85EBCA77u) ^ (salt * 0x27D4EB2Fu);
    h ^= h >> 15u;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12u;
    return f32(h >> 8u) / 16777216.0;
}

fn vnoise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash2(i, salt);
    let b = hash2(i + vec2<i32>(1, 0), salt);
    let c = hash2(i + vec2<i32>(0, 1), salt);
    let d = hash2(i + vec2<i32>(1, 1), salt);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}
