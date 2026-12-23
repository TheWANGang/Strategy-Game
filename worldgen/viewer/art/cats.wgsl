// ART DIRECTION: the town's cats (ADR 0033; see art/README.md). Prepended to the forest shader
// after citizens.wgsl, whose solids they are made of: to the engine a cat is one more citizen,
// in `DRESS_CAT`, so they cost and are lit and shaded as people are.
//
// Lean, short-haired yard cats, in every coat such cats have. One in each village is Parson
// Puss, black with a white collar and bib, muzzle and socks, after the title in Jekyll's "Jamaican Song and Story"; and
// they are after lizards, as "Puss and Dog" in Beckwith's "Jamaica Anansi Stories" explains.
//
// At the closest zoom one is a dozen dabs long, so it is drawn as a sprite would be: a big head
// with two ears, a tail that says how it feels, a coat of two colours at most.
//
// Frame as a person's: x ahead, y up, z to the left. One unit is `CAT_M` in citizens.rs.

const COAT_GINGER: u32 = 0u;
const COAT_TABBY: u32 = 1u;
const COAT_GREY: u32 = 2u;
const COAT_BLACK: u32 = 3u;
const COAT_PATCHED: u32 = 4u; // white, with ginger and black
const COAT_PARSON: u32 = 5u;

const BONE_CAT: u32 = 8u; // legs, ears
const BONE_CAT_BODY: u32 = 9u;
const BONE_CAT_HEAD: u32 = 10u;
const BONE_CAT_PAW: u32 = 11u;
const BONE_CAT_TAIL: u32 = 12u;

fn cat_coat(id: u32, dress: u32) -> u32 {
    return select(u32(citizen_rnd(id, 3u) * 4.999), COAT_PARSON, dress == DRESS_PARSON);
}

fn cat_fur(coat: u32) -> Paint {
    switch coat {
        case COAT_GINGER: { return Paint(MAT_TILE, 0.5, 0.0); }
        case COAT_TABBY: { return Paint(MAT_THATCH, -0.3, 0.0); }
        case COAT_GREY: { return Paint(MAT_STEEL, -0.9, 0.0); }
        case COAT_PATCHED: { return Paint(MAT_LINEN, -0.4, 0.0); }
        case COAT_PARSON: { return Paint(MAT_IRON, -1.0, 0.0); }
        default: { return Paint(MAT_IRON, -0.4, 0.0); }
    }
}

// Where the joints are: 0 rump, 1 chest, 2 head, 3-4 front paws, 5-6 hind paws, 7-9 the tail.
const CAT_JOINTS: u32 = 10u;

fn cat_pose(act: u32, t: f32, own: f32) -> array<vec3<f32>, 10> {
    let flick = pow(max(sin(t * 1.3 + own), 0.0), 6.0) * sin(t * 9.0);
    switch act {
        case ACT_NAP: { // curled up, nose to tail
            return array<vec3<f32>, 10>(
                vec3<f32>(-0.07, 0.11, 0.0), vec3<f32>(0.05, 0.1, 0.0), vec3<f32>(0.19, 0.15, 0.09),
                vec3<f32>(0.1, 0.035, 0.13), vec3<f32>(0.03, 0.035, 0.14), vec3<f32>(-0.06, 0.035, 0.12), vec3<f32>(-0.12, 0.035, 0.1),
                vec3<f32>(-0.22, 0.05, 0.12), vec3<f32>(-0.08, 0.045, 0.21), vec3<f32>(0.08, 0.045, 0.21 + 0.02 * flick));
        }
        case ACT_HUNT: { // flat to the ground, hind end wriggling
            let ready = sin(t * 11.0 + own) * 0.018;
            return array<vec3<f32>, 10>(
                vec3<f32>(-0.2, 0.19, ready), vec3<f32>(0.15, 0.12, 0.0), vec3<f32>(0.34, 0.17, 0.0),
                vec3<f32>(0.27, 0.03, -0.06), vec3<f32>(0.21, 0.03, 0.06), vec3<f32>(-0.12, 0.03, -0.09), vec3<f32>(-0.16, 0.03, 0.09),
                vec3<f32>(-0.42, 0.13, ready), vec3<f32>(-0.55, 0.09, 0.03), vec3<f32>(-0.65, 0.12, 0.09 * sin(t * 5.0 + own)));
        }
        case ACT_SIT, ACT_GROOM: { // upright, tail round the feet
            var j = array<vec3<f32>, 10>(
                vec3<f32>(-0.08, 0.12, 0.0), vec3<f32>(0.07, 0.3, 0.0), vec3<f32>(0.14, 0.47, 0.0),
                vec3<f32>(0.14, 0.03, -0.045), vec3<f32>(0.14, 0.03, 0.045), vec3<f32>(0.07, 0.03, -0.11), vec3<f32>(0.07, 0.03, 0.11),
                vec3<f32>(-0.22, 0.04, 0.13), vec3<f32>(-0.05, 0.04, 0.22), vec3<f32>(0.12, 0.045 + 0.05 * abs(flick), 0.2));
            if act == ACT_GROOM {
                // A paw to the mouth, then over the ear.
                let lick = 0.5 + 0.5 * sin(t * 4.5 + own);
                j[2] = vec3<f32>(0.19, 0.42 - 0.02 * lick, -0.02);
                j[3] = vec3<f32>(0.27, 0.36 + 0.08 * lick * step(0.0, sin(t * 0.9 + own)), -0.05);
            }
            return j;
        }
        default: {
            return array<vec3<f32>, 10>(
                vec3<f32>(-0.2, 0.28, 0.0), vec3<f32>(0.17, 0.28, 0.0), vec3<f32>(0.35, 0.41, 0.0),
                vec3<f32>(0.18, 0.03, -0.055), vec3<f32>(0.18, 0.03, 0.055), vec3<f32>(-0.22, 0.03, -0.06), vec3<f32>(-0.22, 0.03, 0.06),
                vec3<f32>(-0.4, 0.4, 0.0), vec3<f32>(-0.45, 0.56, 0.02 * sin(t * 1.7 + own)), vec3<f32>(-0.39, 0.68, 0.05 * sin(t * 1.7 + own - 0.6)));
        }
    }
}

fn cat_figure(id: u32, act: u32, dress: u32, stride: f32, pace: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    var b: array<Bone, CITIZEN_BONES>;
    let own = citizen_rnd(id, 11u) * 100.0;
    let coat = cat_coat(id, dress);
    let fur = cat_fur(coat);
    let turn = stride * 6.2831853;
    let walk = select(0.0, pace, act == ACT_WALK);
    let nap = select(0.0, pace, act == ACT_NAP);
    let hunt = select(0.0, pace, act == ACT_HUNT);

    // From standing into whatever it does.
    var j = cat_pose(ACT_STAND, t, own);
    if act != ACT_WALK && act != ACT_STAND {
        let to = cat_pose(act, t, own);
        for (var i = 0u; i < CAT_JOINTS; i++) {
            j[i] = mix(j[i], to[i], pace);
        }
    }
    for (var i = 0u; i < 4u; i++) {
        // One side after the other, the front paw a quarter behind the hind one.
        let ph = turn + f32(i & 1u) * 3.14159265 + f32(i / 2u) * 1.5707963;
        j[3u + i] += vec3<f32>(0.15 * sin(ph), 0.07 * max(cos(ph), 0.0), 0.0) * walk;
    }
    j[0].y += 0.012 * sin(turn * 2.0) * walk;
    j[1].y += 0.012 * cos(turn * 2.0) * walk;
    j[2].x += 0.012 * sin(turn * 2.0) * walk;
    j[8].z += 0.04 * sin(turn) * walk;
    j[9].z += 0.07 * sin(turn - 0.7) * walk;

    // Now and then it springs, and the lizard is gone.
    let beat = fract(t * 0.13 + own);
    let leap = smoothstep(0.7, 0.73, beat) * (1.0 - smoothstep(0.73, 0.79, beat));
    for (var i = 0u; i < CAT_JOINTS; i++) {
        j[i] += vec3<f32>(0.16, 0.2, 0.0) * leap * hunt;
    }

    let breath = 1.0 + 0.04 * sin(t * 1.8 + own) * (0.3 + nap);
    let rump_r = mix(0.092, 0.15, nap) * breath;
    b[0] = taper(j[0], j[1], rump_r, mix(0.084, 0.13, nap) * breath, 1.0, fur.mat, fur.tone);
    b[0].what = BONE_CAT_BODY;

    let look = 0.9 * clamp(2.2 * sin(t * 0.5 + own) * sin(t * 0.23 + own * 2.0), -1.0, 1.0) * (1.0 - nap) * (1.0 - hunt) * (1.0 - 0.7 * walk);
    let turned = look + nap * 0.9;
    let face = vec3<f32>(cos(turned), 0.0, sin(turned));
    let side = vec3<f32>(-face.z, 0.0, face.x);
    // From afar the head is drawn larger, as people's are.
    let hr = 0.1 * mix(1.25, 1.0, smoothstep(6.0, 20.0, tall));
    b[1] = blob(j[2], hr, hr * 0.88, fur.mat, fur.tone + 0.1);
    b[1].axis = face;
    b[1].what = select(BONE_CAT_HEAD, BONE_CAT, nap > 0.5); // (eyes shut)
    b[2] = taper(j[1] + vec3<f32>(0.0, 0.02, 0.0), j[2], 0.07, 0.055, 1.0, select(fur.mat, MAT_LINEN, coat == COAT_PARSON), select(fur.tone, 0.2, coat == COAT_PARSON));
    b[2].what = BONE_CAT;

    if tall > 4.0 {
        b[3] = taper(j[0] + vec3<f32>(-0.07, 0.03, 0.0), j[7], 0.04, 0.038, 1.0, fur.mat, fur.tone - 0.1);
        b[4] = taper(j[7], j[8], 0.038, 0.036, 1.0, fur.mat, fur.tone - 0.1);
        b[5] = taper(j[8], j[9], 0.036, 0.034, 1.0, fur.mat, fur.tone - 0.7);
        for (var i = 3u; i < 6u; i++) {
            b[i].what = BONE_CAT_TAIL;
        }
        for (var i = 0u; i < 4u; i++) {
            let front = i < 2u;
            let z = select(-1.0, 1.0, (i & 1u) == 1u) * select(0.055, 0.045, front);
            let top = select(j[0], j[1], front) + vec3<f32>(0.0, -0.03, z);
            b[6u + i] = taper(top, j[3u + i], select(0.06, 0.042, front), 0.03, 1.0, fur.mat, fur.tone - select(0.15, 0.0, front));
            b[6u + i].what = BONE_CAT_PAW;
        }
    }
    if tall > 5.5 {
        for (var i = 0u; i < 2u; i++) {
            let s = select(-1.0, 1.0, i == 1u);
            let at = j[2] + side * s * hr * 0.78 - face * hr * 0.1 + vec3<f32>(0.0, hr * 1.05, 0.0);
            b[10u + i] = taper(at - vec3<f32>(0.0, hr * 0.4, 0.0), at + vec3<f32>(0.0, hr * 0.35, 0.0), hr * 0.34, hr * 0.16, 1.0, fur.mat, fur.tone - 0.3);
        }
    }
    if tall > 9.0 {
        b[12] = blob(j[2] + face * hr * 0.75 - vec3<f32>(0.0, hr * 0.3, 0.0), hr * 0.42, hr * 0.32, select(fur.mat, MAT_LINEN, coat != COAT_BLACK), select(fur.tone + 0.4, 0.0, coat != COAT_BLACK));
    }
    if hunt > 0.9 && tall > 7.0 && beat < 0.86 {
        // Still, a few quick steps, still; then off for good.
        let run = floor(beat * 9.0) * 0.04 + smoothstep(0.71, 0.86, beat) * 1.6;
        let at = vec3<f32>(0.62 + run * 0.5, 0.03, 0.35 * sin(run * 4.0));
        b[13] = taper(at, at + vec3<f32>(0.09, 0.0, 0.02), 0.012, 0.022, 1.0, MAT_MOSS, 0.9);
    }
    return b;
}

fn cat_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dress: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    let coat = cat_coat(id, dress);
    let along = dot(q - bone.c, bone.axis);
    let striped = coat == COAT_GINGER || coat == COAT_TABBY || coat == COAT_GREY;
    if bone.what == BONE_CAT_BODY {
        if striped && dab < 0.09 && n.y > -0.3 && fract(along * 5.5 + citizen_rnd(id, 4u)) < 0.4 {
            o.tone -= 1.0;
        }
        if coat == COAT_PARSON && n.x > 0.25 && along > -0.04 {
            return Paint(MAT_LINEN, 0.2, 0.0);
        }
        if coat == COAT_PATCHED {
            let p = citizen_rnd(id, 5u) * 6.0;
            if along > 0.02 + 0.05 * sin(p + n.z * 2.0) && n.y > -0.1 {
                return Paint(MAT_TILE, 0.5, 0.0);
            }
            if along < -0.1 && n.z * sin(p) > -0.2 {
                return Paint(MAT_IRON, 0.0, 0.0);
            }
        }
    } else if bone.what == BONE_CAT_HEAD {
        let ahead = dot(n, bone.axis);
        let across = dot(n, vec3<f32>(-bone.axis.z, 0.0, bone.axis.x));
        if dab < 0.075 && ahead > 0.55 && abs(abs(across) - 0.45) < 0.2 && abs(n.y - 0.15) < 0.22 {
            return Paint(MAT_WELD, 0.4, 0.0);
        }
        if coat == COAT_PATCHED && n.y > 0.2 {
            return Paint(select(MAT_IRON, MAT_TILE, across > 0.0), 0.2, 0.0);
        }
        if striped && dab < 0.05 && n.y > 0.45 && fract(across * 2.5 + 0.2) < 0.4 {
            o.tone -= 0.8;
        }
    } else if bone.what == BONE_CAT_PAW {
        // White socks on some.
        if dab < 0.1 && along > bone.ry * 0.45 && (coat == COAT_PATCHED || coat == COAT_PARSON || (striped && citizen_rnd(id, 6u) < 0.5)) {
            return Paint(MAT_LINEN, -0.3, 0.0);
        }
    } else if bone.what == BONE_CAT_TAIL && striped && dab < 0.05 && fract(along * 9.0) < 0.4 {
        o.tone -= 0.8;
    }
    return o;
}
