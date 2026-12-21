// ART DIRECTION: tree shapes (see art/README.md). Prepended to the tree-parts pass
// (src/cdlod/shaders.rs).
//
// A tree is a hierarchy of simple solids: a crown, which seen more finely is clumps, which
// seen more finely are smaller clumps; a conifer is a cone, which seen more finely is its
// whorls of boughs (conifers.wgsl). These functions decide the shape, proportions and tone of the parts and
// when each child grows out of its parent; the engine (tree_parts.wgsl) walks the forest,
// culls, and calls them. `emit`, `TreeCtx`, `seed_rnd` and `PART_*` come from the engine.

// How far a child has grown out of its parent, from its size in art pixels: 0 while it is
// under about a pixel and a half across (only the parent is drawn), 1 from 3 px.
fn emergence(diameter_m: f32, px: f32) -> f32 {
    return smoothstep(1.5, 3.0, diameter_m / px);
}

// Whether a branch of radius `r` (m) is drawn: from about 0.7 px wide, and then at least a
// whole pixel wide (`emit_limb` draws it no thinner), so a twig is a crisp line, not dashes.
fn branch_shows(r: f32, px: f32) -> bool {
    return 2.0 * r >= 0.7 * px;
}

fn rnd3(seed: u32, salt: u32) -> vec3<f32> {
    return vec3<f32>(seed_rnd(seed, salt), seed_rnd(seed, salt + 1u), seed_rnd(seed, salt + 2u)) - 0.5;
}

// The crown's outline (spheroid at `cc`, radii r, ry) in the unit direction `d`.
fn envelope(cc: vec3<f32>, r: f32, ry: f32, d: vec3<f32>) -> vec3<f32> {
    return cc + vec3<f32>(d.x * r, d.y * ry, d.z * r);
}

// A branch grows from `p0` towards `aim` in `n` (<= 4) bent steps: it sets off along its
// first heading (`dir0`: sagging or leaning), then each step turns partly towards the aim
// and partly by a seeded knot, so it bends, kinks and still ends near its aim. Returns the
// joints 0..n.
fn branch_path(p0: vec3<f32>, dir0: vec3<f32>, aim: vec3<f32>, n: u32, knot: f32, seed: u32, salt: u32) -> array<vec3<f32>, 5> {
    var j: array<vec3<f32>, 5>;
    j[0] = p0;
    let step = length(aim - p0) / f32(n);
    var d = dir0;
    var p = p0;
    for (var i = 1u; i <= 4u; i++) {
        if i <= n {
            let want = normalize(aim - p + vec3<f32>(0.0, 1e-4, 0.0));
            d = normalize(mix(d, want, 0.5) + knot * rnd3(seed, salt + 3u * i));
            p += d * step;
        }
        j[i] = p;
    }
    return j;
}

// Draws a branch's path as capsules, tapering from r0 to r1; a branch under about 10 px long
// shows as one straight capsule (its bends are finer than a pixel can show).
fn emit_path(t: TreeCtx, j: array<vec3<f32>, 5>, n: u32, r0: f32, r1: f32, px: f32) {
    if !branch_shows(r0, px) {
        return;
    }
    if length(j[n] - j[0]) < 10.0 * px {
        emit_limb(t, j[0], j[n], 0.5 * (r0 + r1), -0.3);
        return;
    }
    for (var i = 0u; i < 4u; i++) {
        if i < n {
            let r = mix(r0, r1, (f32(i) + 0.5) / f32(n));
            if branch_shows(r, px) {
                emit_limb(t, j[i], j[i + 1u], r, -0.3);
            }
        }
    }
}

// A broadleaf tree, grown rather than assembled. The bole leans and bends up to the fork,
// where it splits into two uneven leaders; four limbs leave the leaders on a spiral (the
// golden angle), lower ones flatter. Every leader and limb carries four branches from its
// joints, every branch three twigs, and each reaches out to the crown's outline (`cc`,
// radii r, ry) along a bent, knotted path; radii thin by the pipe rule. A branch is drawn
// while it is wide enough to see. The leaves are one part, the crown (forest.wgsl
// `crown_hit`): a lobed volume of small leaf cells round the twigs' reach, as dense as the
// season allows, so the wood shows through wherever the leaves are thin.
fn broadleaf(t: TreeCtx, cc_in: vec3<f32>, r: f32, ry: f32, mat: u32, ang: f32, px: f32, bole: bool) {
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let s = t.seed;
    let R = t.limb_r;

    // The bole: leaning, with a bend, from its foot to the fork.
    let lean = rnd3(s, 100u) * vec3<f32>(0.1, 0.0, 0.1) * t.h;
    let fork = t.fork + lean - vec3<f32>(0.0, 0.12 * t.h, 0.0);
    // The crown rides over the lean, so it sits on its bole.
    let cc = cc_in + lean * 1.4;
    if bole {
        let bj = branch_path(t.bole0, normalize(up + 0.15 * rnd3(s, 104u)), fork, 3u, 0.12, s, 106u);
        emit_path(t, bj, 3u, R, 0.85 * R, px);
    }
    if t.leaf > 0.02 {
        emit(t, cc, r, ry, PART_CROWN, mat, t.tone);
    }
    // Wood finer than a pixel adds nothing: stop at the level that no longer shows.
    if !branch_shows(0.62 * R, px) {
        return;
    }

    // The two leaders, then the four limbs that leave them.
    var lead: array<array<vec3<f32>, 5>, 2>;
    for (var li = 0u; li < 2u; li++) {
        let a = ang + f32(li) * 3.14159 + (seed_rnd(s, 110u + li) - 0.5) * 1.2;
        let pol = 0.35 + 0.35 * seed_rnd(s, 112u + li);
        let d = vec3<f32>(cos(a) * sin(pol), cos(pol), sin(a) * sin(pol));
        let aim = envelope(cc, r, ry, d) - (envelope(cc, r, ry, d) - cc) * 0.12;
        lead[li] = branch_path(fork, normalize(up + 0.5 * d), aim, 4u, 0.18, s, 120u + 20u * li);
    }
    for (var k = 0u; k < 6u; k++) {
        let sk = s ^ (k * 0x632BE5ABu + 0x1234567u);
        var j1: array<vec3<f32>, 5>;
        var r0 = 0.0;
        if k < 2u {
            j1 = lead[k];
            r0 = select(0.62, 0.48, k == 1u) * R;
        } else {
            // A limb leaves a leader's joint: lower ones flatter, all on the golden spiral.
            let li = k % 2u;
            let base = lead[li][(k - 2u) / 2u + 1u];
            let a = ang + f32(k) * 2.39996 + (seed_rnd(sk, 1u) - 0.5) * 0.7;
            let pol = mix(1.45, 1.05, f32((k - 2u) / 2u)) + (seed_rnd(sk, 2u) - 0.5) * 0.3;
            let d = vec3<f32>(cos(a) * sin(pol), cos(pol), sin(a) * sin(pol));
            let aim = envelope(cc, r, ry, d) - (envelope(cc, r, ry, d) - cc) * 0.12;
            // Set off sagging a little, then rise towards the light.
            let d0 = normalize(vec3<f32>(d.x, -0.15, d.z));
            j1 = branch_path(base, d0, aim, 4u, 0.22, sk, 10u);
            r0 = 0.4 * R;
        }
        emit_path(t, j1, 4u, r0, 0.3 * r0, px);
        if !branch_shows(0.45 * r0, px) {
            continue;
        }
        let dl = normalize((j1[4] - cc) / vec3<f32>(r, ry, r) + vec3<f32>(0.0, 1e-4, 0.0));
        for (var m = 0u; m < 4u; m++) {
            let sm = sk ^ (m * 0x2545F491u + 0x9E37u);
            let base = j1[m + 1u];
            let rb = r0 * mix(0.45, 0.3, f32(m) / 3.0);
            // Branches spread round their limb and out to the crown's outline.
            let d = normalize(dl + 0.9 * rnd3(sm, 4u) + vec3<f32>(0.0, 0.15, 0.0));
            let aim = envelope(cc, r, ry, d);
            let j2 = branch_path(base, normalize(d - 0.2 * up), aim, 3u, 0.3, sm, 10u);
            emit_path(t, j2, 3u, rb, 0.35 * rb, px);
            if !branch_shows(0.3 * rb, px) {
                continue;
            }
            for (var q = 0u; q < 3u; q++) {
                let sq = sm ^ (q * 0x68E31DA4u + 0x51u);
                let tb = j2[q + 1u];
                // A twig: a short kinked spray outward and up from its branch.
                let dt = normalize(normalize(tb - cc + vec3<f32>(0.0, 1e-4, 0.0)) + 0.8 * rnd3(sq, 4u) + vec3<f32>(0.0, 0.3, 0.0));
                let j3 = branch_path(tb, dt, tb + dt * 0.3 * r, 2u, 0.35, sq, 10u);
                emit_path(t, j3, 2u, 0.3 * rb, 0.15 * rb, px);
            }
        }
    }
}

// A conifer: a straight leader through a crown of boughs (art/conifers.wgsl). The needles are
// one part, like a broadleaf's crown; the wood shows where they leave gaps.
fn conifer(t: TreeCtx, y0: f32, rb: f32, mat: u32, px: f32) {
    let c = conifer_of(rb, t.h - y0, t.seed % 512u);
    let base = t.foot + vec3<f32>(0.0, y0, 0.0);
    emit_needles(t, base + vec3<f32>(0.0, 0.5 * c.h, 0.0), rb, 0.5 * c.h, mat);
    let up = vec3<f32>(0.0, 1.0, 0.0);
    // The leader, tapering to the tip; its foot draws back into the crown as the tree shrinks.
    let low = t.bole0.y - t.foot.y;
    for (var i = 0u; i < 4u; i++) {
        let r = t.limb_r * (1.0 - 0.28 * f32(i));
        if low < y0 && (i == 0u || branch_shows(r, px)) {
            let a = mix(low, 0.8 * t.h, f32(i) * 0.25);
            let b = mix(low, 0.8 * t.h, f32(i + 1u) * 0.25);
            emit_limb(t, t.foot + up * a, t.foot + up * b, r, -0.3);
        }
    }
    for (var i = 0; i < i32(c.whorls); i++) {
        for (var k = 0; k < BOUGHS; k++) {
            let b = bough_of(c, i, k);
            let r = 0.016 * b.len;
            if !branch_shows(r, px) {
                continue;
            }
            // Just under the spray it carries.
            var p0 = base + up * (b.y0 - r);
            for (var m = 1; m <= 2; m++) {
                let d = 0.25 * f32(m) * b.len;
                let p1 = base + vec3<f32>(b.dir.x * d, b.y0 + bough_rise(b, d) - 0.05 * b.len, b.dir.y * d);
                emit_limb(t, p0, p1, r * (1.3 - 0.4 * f32(m)), -0.6);
                p0 = p1;
            }
        }
    }
}
