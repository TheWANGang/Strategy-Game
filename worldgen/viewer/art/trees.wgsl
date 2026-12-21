// ART DIRECTION: tree shapes (see art/README.md). Prepended to the tree-parts pass
// (src/cdlod/shaders.rs).
//
// A tree is a hierarchy of simple solids: a crown, which seen more finely is clumps, which
// seen more finely are smaller clumps; a conifer is a cone, which seen more finely is its
// whorled tiers. These functions decide the shape, proportions and tone of the parts and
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

// A broadleaf crown (spheroid at `cc`, radii r, ry), refined to the pixel. Seen from afar it
// is one leafy mass; finer, seven clumps; finer, each four clumps; finer still, each of those
// four. Every clump hangs on a branch from its parent's centre (the first from the fork of
// the trunk), so the skeleton is there at every level: it shows where the leaves thin out
// (close up, forest.wgsl `leaf_gap`, and in winter), and is drawn only then and only while
// a branch is a third of a pixel wide or more. A clump's leaves shrink with the season
// (`t.leaf`); bare, only the branches remain.
fn broadleaf(t: TreeCtx, cc: vec3<f32>, r: f32, ry: f32, mat: u32, ang: f32, px: f32) {
    // Branches only matter where the leaves let them show: thin leaves or gaps close up.
    let bare = t.leaf < 0.97 || leaf_gaps(px) > 0.0;
    let ls = mix(0.25, 1.0, t.leaf); // clump size by leaf amount
    let has_leaves = t.leaf > 0.02;
    let rc = 0.55 * r;
    let rcy = 0.6 * ry;
    let t1 = select(emergence(2.0 * rc, px), 1.0, !has_leaves);
    if t1 <= 0.0 {
        emit(t, cc, r, ry, PART_SPHEROID, mat, t.tone);
        return;
    }
    let r2 = 0.6 * rc;
    let r2y = 0.6 * rcy;
    let t2 = select(emergence(2.0 * r2, px), 1.0, !has_leaves);
    let r3 = 0.55 * r2;
    let r3y = 0.55 * r2y;
    let t3 = select(emergence(2.0 * r3, px), 1.0, !has_leaves);
    // Branches thin by about half a level, and reach past the clump centres to the crown's
    // edge, where the twigs carry the leaves.
    let b1 = 0.45 * t.limb_r;
    let b2 = 0.22 * t.limb_r;
    let b3 = 0.1 * t.limb_r;
    for (var k = 0u; k < 7u; k++) {
        // Six round the crown, alternately high and low, and one on top.
        let jit = seed_rnd(t.seed, 20u + k);
        let a = ang + f32(k) * 1.0471976 + (jit - 0.5) * 0.6;
        var off = vec3<f32>(cos(a) * 0.5 * r, select(-0.22, 0.24, (k & 1u) == 0u) * ry, sin(a) * 0.5 * r);
        if k == 6u {
            off = vec3<f32>(0.0, 0.46 * ry, 0.0);
        }
        let c1 = cc + off * t1;
        let s1 = mix(r, rc, t1);
        let s1y = mix(ry, rcy, t1);
        // Clumps differ a little in shade, so they read once they show.
        let tone1 = t.tone + (jit - 0.5) * 0.5 * t1;
        if bare && branch_shows(b1, px) {
            emit_limb(t, t.fork, cc + off * 1.3, b1, -0.3);
        }
        if t2 <= 0.0 {
            if has_leaves {
                emit(t, c1, s1 * ls, s1y * ls, PART_SPHEROID, mat, tone1);
            }
            continue;
        }
        for (var j = 0u; j < 4u; j++) {
            let jit2 = seed_rnd(t.seed, 40u + k * 4u + j);
            let a2 = a + f32(j) * 1.5707963 + (jit2 - 0.5) * 0.8;
            let off2 = vec3<f32>(cos(a2) * 0.45 * rc, select(-0.1, 0.3, (j & 1u) == 0u) * rcy, sin(a2) * 0.45 * rc);
            let c2 = c1 + off2 * t2;
            let s2 = mix(s1, r2, t2);
            let s2y = mix(s1y, r2y, t2);
            let tone2 = tone1 + (jit2 - 0.5) * 0.4 * t2;
            if bare && branch_shows(b2, px) {
                emit_limb(t, cc + off * 0.9, cc + off * 1.3 + off2 * 1.4, b2, -0.3);
            }
            if t3 <= 0.0 {
                if has_leaves {
                    emit(t, c2, s2 * ls, s2y * ls, PART_SPHEROID, mat, tone2);
                }
                continue;
            }
            // The finest clumps lean outward and up, away from the crown's middle.
            let out2 = normalize(off + off2 + vec3<f32>(0.0, 0.3 * ry, 0.0));
            for (var m = 0u; m < 4u; m++) {
                let jit3 = seed_rnd(t.seed, 80u + (k * 4u + j) * 4u + m);
                let a3 = a2 + f32(m) * 1.5707963 + (jit3 - 0.5) * 1.2;
                let off3 = 0.5 * r2 * normalize(vec3<f32>(cos(a3), select(-0.3, 0.5, (m & 1u) == 0u), sin(a3)) + 0.8 * out2);
                if bare && branch_shows(b3, px) {
                    let base = cc + off * 1.3 + off2 * 1.0;
                    emit_limb(t, base, base + off2 * 0.4 + off3 * 1.6, b3, -0.3);
                }
                if has_leaves {
                    emit(t, c2 + off3 * t3, mix(s2, r3, t3) * ls, mix(s2y, r3y, t3) * ls, PART_SPHEROID, mat,
                        tone2 + (jit3 - 0.5) * 0.3 * t3);
                }
            }
        }
    }
}

// A conifer: one cone from y0 to the top, refined to the pixel into whorled tiers, each a
// flatter cone widest at its foot. A cone part is stored by its middle, base radius and half
// height.
fn conifer(t: TreeCtx, y0: f32, rb: f32, nt: u32, mat: u32, px: f32) {
    let h = t.h;
    let th = (h - y0) / f32(nt);
    let tt = smoothstep(1.5, 4.0, th / px);
    if tt <= 0.0 {
        emit(t, t.foot + vec3<f32>(0.0, (y0 + h) * 0.5, 0.0), rb, (h - y0) * 0.5, PART_CONE, mat, t.tone);
        return;
    }
    for (var i = 0u; i < nt; i++) {
        let base = y0 + f32(i) * th;
        let apex = min(base + 1.9 * th, h);
        let rad = rb * (1.0 - f32(i) * th / (h - y0)) * 1.08;
        let b = mix(y0, base, tt);
        let a = mix(h, apex, tt);
        let rr = mix(rb, rad, tt);
        // Lower tiers sit in the shade of those above.
        let tone_i = t.tone - (1.0 - f32(i) / f32(nt)) * 0.3 * tt;
        emit(t, t.foot + vec3<f32>(0.0, (a + b) * 0.5, 0.0), rr, (a - b) * 0.5, PART_CONE, mat, tone_i);
    }
}

