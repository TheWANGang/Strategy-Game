// Ground stage 3, LIGHT: the stored world round a dab -> its light level and palette colour.
// Part of the TERRAIN module (shaders.rs): the files share one namespace.

// Light, once per dab, against the world itself (the lattice store) instead of the screen's
// depth buffer: sky visibility is the horizon over the stored ground round the dab, the
// contrast budget's broad light averages the neighbouring dabs' normals, and crag lips and
// canopy outlines look at the neighbouring dab on screen. The cast shadow is the shadow map
// (ground and the things on it). The result is a palette colour (art/light.wgsl decides).
@group(1) @binding(3) var lt_shadow_map: texture_depth_2d;
@group(1) @binding(4) var lt_shadow_samp: sampler_comparison;
@group(1) @binding(5) var lt_palette: texture_2d<f32>;

fn lt_sunlit(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let bias_m = clamp(u.eye.w * 0.8, 0.5, 10.0);
    let s = u.sun_view_proj * vec4<f32>(p + n * bias_m, 1.0);
    let uv = vec2<f32>(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || s.z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(lt_shadow_map, lt_shadow_samp, uv, s.z - 0.00004);
}

fn lt_shade(id: u32, idx: i32) -> vec3<f32> {
    return textureLoad(lt_palette, vec2<i32>(clamp(idx, 0, 5), i32(id) - 1), 0).rgb;
}

// The stored dab nearest a world point: its surface height and normal + class.
fn lt_at(xz: vec2<f32>) -> LatPoint {
    return lat_out[lat_slot(vec2<i32>(round(xz / lat.b.x)))];
}

// How much snow the season lays at a world point (art/weather.wgsl `winter_snow`).
fn lt_winter(xz: vec2<f32>) -> f32 {
    if !is_frosty() {
        return 0.0;
    }
    let q = xz / cover_cell_m() - 0.5;
    let c = vec2<i32>(floor(q));
    let row0 = vec2<u32>(cover_texel(c).a, cover_texel(c + vec2<i32>(1, 0)).a) >> vec2<u32>(8u);
    let row1 = vec2<u32>(cover_texel(c + vec2<i32>(0, 1)).a, cover_texel(c + vec2<i32>(1, 1)).a) >> vec2<u32>(8u);
    return winter_snow(cold_between(row0, row1, fract(q)));
}

const CANOPY_TOP_M: f32 = 12.0;

@compute @workgroup_size(8, 8)
fn cs_light_dab(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let on = is_handed(TO_LIGHT, wid);
    let b = work.list[handed(TO_LIGHT, wid)];
    let slot = block_slot(b);
    let c = b * 8 + vec2<i32>(lid.xy);
    let idx = lat_slot(c);
    // Clouds, rain and lightning change the light on land even when the view is still.
    let weather_moves = max(u.weather.x, max(u.weather.y, u.weather.w)) * sky_share() > 0.0;
    // (A dab newly grown in whose look is still to come stays unlit: its pixels show the next.)
    if on && lat_weight(c) > 0.01 && lat_out[idx].pk.y != 0u
        && (weather_moves || abs(blocks[slot].rev.y) != lat.d.w || is_water_dab(lat_out[idx].pk.x)) {
        light_dab(c, idx);
    }
    workgroupBarrier();
    if on && li == 0u {
        blocks[slot].rev.y = select(-lat.d.w, lat.d.w, blocks[slot].whole == 1u);
    }
}

fn light_dab(c: vec2<i32>, idx: u32) {
    let pt = lat_out[idx];
    let xz = clamp(vec2<f32>(c) * lat.b.x, vec2<f32>(0.0), u.world.yz);
    let y0 = surface_y(pt.f0);
    let pos = vec3<f32>(xz.x - u.origin.x, y0, xz.y - u.origin.z);
    let g = unpack4x8unorm(pt.pk.x);
    let nk = unpack4x8unorm(pt.pk.y);
    var id = u32(round(g.r * 255.0));
    let tone = (g.g - 0.5) * 8.0;
    let sclass = nk.w;
    var col = vec3<f32>(1.0, 0.0, 1.0);
    var level = 3.0;
    if id == 0u {
        lat_out[idx].pk.z = pack4x8unorm(vec4<f32>(col, level / 8.0));
        return;
    }
    let art = max(u.eye.w, GROUND_PX_MIN_M);
    if g.b > 0.5 {
        col = lt_shade(id, emissive_shade(tone));
    } else if is_water_mat(id) {
        // Water's level (art/ground.wgsl water_look) steps into the palette with a narrow,
        // world-fixed dither (2 art px cells) that only frays the band edges, and cast shadow takes a shade off it (foam stays white).
        var wl = g.g * 5.0;
        // (The test point steps toward the sun, not up: a flat surface under a low sun
        // tested along its normal shadows itself in stripes, shadow acne.)
        if wl < 4.5 && lt_sunlit(pos, u.sun.xyz) < 0.5 {
            wl -= 1.0;
        }
        // A cloud takes one whole shade off water, with no rim, so the shape stays clean.
        if wl < 4.5 {
            wl += splash(xz, y0, art) + 3.0 * lightning_at(xz) - STORM_GLOOM * u.weather.w * sky_share() - floor(cloud_at(vec3<f32>(xz.x, y0, xz.y)));
        }
        col = lt_shade(id, clamp(water_shade(i32(floor(wl + 0.5))), 0, 5));
    } else {
        let n0 = normalize(nk.xyz * 2.0 - 1.0);
        // Facets: the ground is lit as world-fixed cells (never under an art pixel), each
        // tilted its own way at three nested sizes, the way a crown's leaf cells each face
        // the sun their own way. How faceted a material is is art's (art/ground.wgsl).
        if snow_covers(n0, xz, art, lt_winter(xz)) {
            id = MAT_SNOW;
        }
        var n = n0;
        if sclass < 0.53 || sclass > 0.57 { // worked ground (SURF_WORKED) has a shape of its own
            n = ground_facet(id, n0, xz, art);
        }
        let top0 = y0 + select(0.0, CANOPY_TOP_M, sclass > 0.85);
        // Sky: the horizon over the stored ground in eight directions, near (2 art px) and
        // far (9 art px), as the depth taps measured it.
        let reach_near = max(art * 5.0, 7.0);
        let reach_far = max(art * 20.0, 34.0);
        var occ_near = 0.0;
        var occ_far = 0.0;
        // The taps turn and stretch per dab, so a bump's horizon doesn't ring at fixed radii.
        let jr = hash2(vec2<i32>(floor(xz / art)), 91u);
        let jk = 1.0 + 0.6 * hash2(vec2<i32>(floor(xz / art)), 92u);
        for (var k = 0; k < 8; k++) {
            let a = (f32(k) + jr) * 0.7853982;
            let d = vec2<f32>(cos(a), sin(a)) * jk;
            let q0 = lt_at(xz + d * art * 2.0);
            let h0 = surface_y(q0.f0) + select(0.0, CANOPY_TOP_M, unpack4x8unorm(q0.pk.y).w > 0.85);
            let v0 = vec3<f32>(d.x * art * 2.0, h0 - top0, d.y * art * 2.0);
            let l0 = length(v0);
            if l0 > 0.15 && l0 < reach_near {
                occ_near += max(dot(n, v0 / l0) - 0.12, 0.0) * (1.0 - l0 / reach_near);
            }
            let q1 = lt_at(xz + d * art * 9.0);
            let q1c = unpack4x8unorm(q1.pk.y).w;
            let h1 = surface_y(q1.f0) + select(0.0, CANOPY_TOP_M, q1c > 0.85);
            let v1 = vec3<f32>(d.x * art * 9.0, h1 - top0, d.y * art * 9.0);
            let l1 = length(v1);
            if l1 > 0.5 && l1 < reach_far {
                let boost = select(1.0, 1.45, q1c > 0.85 && sclass < 0.85);
                occ_far += max(v1.y / l1, 0.0) * (1.0 - l1 / reach_far) * boost;
            }
        }
        let sky_vis = clamp(1.0 - (occ_near * 0.16 + occ_far * 0.14), 0.28, 1.0);

        // Screen directions on the ground, one art pixel long: right, and up (away, foreshortened).
        let right = normalize(u.cam_right.xz) * art;
        let up = -normalize(u.eye.xz) * art / max(u.eye.y, 0.2);

        var li: LightIn;
        li.id = id;
        li.tone = tone;
        li.sun = sun_level(n, u.sun.xyz);
        li.sun_vis = lt_sunlit(pos, n);
        li.sky_vis = sky_vis;
        li.contact = clamp(g.a, 0.0, 0.48);
        li.ground = sclass < 0.85;
        li.pos = pos;
        li.hearth = u.hearth;
        li.half_width_m = u.sun.w;
        li.cloud = cloud_at(vec3<f32>(xz.x, y0, xz.y));
        li.lift = weather_lift(id, xz, li.cloud, 1.0) + splash(xz, y0, art);
        // Broad light: the normals of the dabs two art pixels round, on the same surface.
        var nsum = n;
        let offs = array<vec2<f32>, 4>(right * 2.0, -right * 2.0, up * 2.0, -up * 2.0);
        for (var k = 0; k < 4; k++) {
            let q = unpack4x8unorm(lt_at(xz + offs[k]).pk.y);
            if abs(q.w - sclass) < 0.01 {
                nsum += normalize(q.xyz * 2.0 - 1.0);
            }
        }
        li.broad = sun_level(normalize(nsum), u.sun.xyz);
        // Far canopy lies on the ground (no depth step), so it takes no outline: the depth
        // test that drew outlines never fired on it.
        li.outline = false;
        // Crag lip: rock breaking over an edge, lit side up (the dab one art pixel up-screen).
        li.crag_lip = false;
        if sclass > 0.70 && sclass < 0.84 {
            let nq = unpack4x8unorm(lt_at(xz + up).pk.y);
            let nn = normalize(nq.xyz * 2.0 - 1.0);
            li.crag_lip = nq.w > 0.45 && dot(n, nn) < CRAG_LIP_COS && n.y > nn.y;
        }
        level = light_level(li);
        col = lt_shade(id, i32(floor(level + 0.5)));
    }
    lat_out[idx].pk.z = pack4x8unorm(vec4<f32>(col, clamp(level / 8.0, 0.0, 1.0)));
}
