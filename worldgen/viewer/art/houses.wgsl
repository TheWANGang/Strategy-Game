// ART DIRECTION: houses (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// A house is a signed distance field in its own frame (x along its length, y up from the
// floor, z across): walls with a footing, a gabled roof with eaves and a chimney. Parts keep
// to what an art pixel can show: eaves and chimney sink into the roof as they near two
// pixels, and the painted timber frame, door, windows and thatch courses appear only where
// they span a pixel. The engine (house_fields.wgsl) places houses, draws their boxes and
// traces this field. `sd_box` and `HouseF` come from the engine.

// x: distance, y: part (0 wall, 1 roof, 2 chimney).
fn house_sdf(q: vec3<f32>, h: HouseF, px: f32) -> vec2<f32> {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    let roof = h.dims.z;
    // Walls, with a footing running a little below the floor.
    let foot = 2.0;
    let walls = sd_box(q - vec3<f32>(0.0, (wall - foot) * 0.5, 0.0), vec3<f32>(len * 0.5, (wall + foot) * 0.5, wid * 0.5));
    // Roof: a gable prism. Its eaves overhang the walls by about half a metre (scaled with
    // the house), drawn back under the walls' line once the overhang is under two pixels.
    let eave_m = 0.12 * wid;
    let eave = eave_m * smoothstep(1.0, 2.0, eave_m / px);
    let half_z = wid * 0.5 + eave;
    let base_y = wall - roof * 0.24 * (eave / max(0.12 * wid, 1e-3));
    let apex_y = wall + roof;
    let slope = vec2<f32>(apex_y - base_y, half_z);       // across, up
    let nrm = normalize(vec2<f32>(slope.x, slope.y));      // outward normal of a slope (|z|, y)
    let plane = dot(vec2<f32>(abs(q.z), q.y - apex_y), nrm);
    let r2 = max(plane, base_y - q.y);
    let roof_d = max(r2, abs(q.x) - (len * 0.5 + eave));
    // Chimney near one gable; it sinks into the roof as it nears two pixels across.
    let cw = 0.06 * wid;
    let show = smoothstep(1.0, 2.0, 2.0 * cw / px);
    let c_top = mix(wall + roof * 0.5, wall + roof * 1.3, show);
    let chim = sd_box(
        q - vec3<f32>(0.34 * len, (wall + c_top) * 0.5, 0.12 * wid),
        vec3<f32>(max(0.04 * len, cw), (c_top - wall) * 0.5, cw),
    );
    var out = vec2<f32>(walls, 0.0);
    if roof_d < out.x {
        out = vec2<f32>(roof_d, 1.0);
    }
    if show > 0.0 && chim < out.x {
        out = vec2<f32>(chim, 2.0);
    }
    return out;
}

// Material and tone of a house surface point: the painted parts appear only where they
// span at least a pixel.
fn house_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, px: f32) -> vec2<f32> {
    let len = h.pos_yaw.w;
    let wid = h.dims.x;
    let wall = h.dims.y;
    if part == 2u {
        return vec2<f32>(f32(MAT_ROCK), 0.0);
    }
    if part == 1u {
        // Thatch courses: a darker row every third art pixel down the slope and a dark drip
        // line along the eaves, only where the roof is big enough for them to read.
        if wid > px * 9.0 {
            let course = i32(floor((q.y - wall) / (px * 0.8)));
            if course % 3 == 0 || abs(q.z) > wid * 0.58 {
                return vec2<f32>(f32(MAT_THATCH), -1.0);
            }
            return vec2<f32>(f32(MAT_THATCH), 0.0);
        }
        return vec2<f32>(f32(MAT_THATCH), 0.6); // small roofs: one bright, readable shape
    }
    if q.y < 0.0 {
        return vec2<f32>(f32(MAT_ROCK), 0.0); // stone footing where the ground falls away
    }
    var mat = MAT_PLASTER;
    var tone = 0.0;
    let long_wall = abs(n.z) > 0.7;
    // Timber frame: corner posts and a sill beam, each one art pixel.
    let along_m = len * 0.5 - abs(q.x);
    let across_m = wid * 0.5 - abs(q.z);
    if select(across_m, along_m, long_wall) < px * 0.9 || q.y < px * 0.6 {
        mat = MAT_BARK;
        tone = 0.5;
    }
    // Door on the long side facing the path; small dark windows either side.
    if long_wall && sign(q.z) == sign(h.dims.w) && abs(q.x) < 0.09 * len && q.y < wall * 0.75 {
        mat = MAT_BARK;
        tone = -1.0;
    }
    if long_wall && abs(abs(q.x) - 0.3 * len) < 0.06 * len && q.y > wall * 0.4 && q.y < wall * 0.68 {
        mat = MAT_ROCK;
        tone = -3.0;
    }
    return vec2<f32>(f32(mat), tone);
}

