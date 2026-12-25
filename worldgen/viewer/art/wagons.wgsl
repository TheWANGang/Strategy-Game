// ART DIRECTION: ox carts (see art/README.md). Prepended to the forest shader after
// citizens.wgsl, whose solids they are made of: to the engine a wagon is one more citizen, in
// `DRESS_WAGON`. The oxen before it are cattle (cattle.wgsl), and whoever leads them is a person.
// Where they go is citizens_carts.rs.
//
// Plain working carts of bare timber under the open sky, told by what they carry: sacks of
// grain, logs, casks of meat or crates of fruit. Nearer come the big wheels, larger behind than in front, whose
// spokes turn as it rolls.
//
// Frame as a person's: x ahead, y up from the ground, z to the side; the middle lies half way
// between the axles. One unit is `WAGON_M` in citizens.rs, about the length of the bed.

const WAGON_AXLE: f32 = 0.3; // each axle from the middle; `AXLE_M` in citizens_carts.rs
const WHEEL_BACK: f32 = 0.195; // its girth is `WAGON_STRIDE` in citizens.rs
const WHEEL_FRONT: f32 = 0.14625; // three quarters: turns 4/3 as fast, so 9 spokes repeat with the back's
const WHEEL_SPOKES: f32 = 9.0;
const WHEEL_OUT: f32 = 0.2; // from the middle of the axle
const POLE: f32 = 0.73; // from the front axle to the yoke; `YOKE_M` in citizens_carts.rs

const BONE_WHEEL: u32 = 24u;
const BONE_LOG: u32 = 25u;
const BONE_BED: u32 = 26u;
const BONE_CASK: u32 = 27u;

// `half`: along, up and across.
fn crate_(c: vec3<f32>, half: vec3<f32>, mat: u32, tone: f32) -> Bone {
    return Bone(c, half.z, vec3<f32>(1.0, 0.0, 0.0), half.x, PART_BOX, mat, tone, BONE_BED, half.y, 1.0);
}

fn wheel(c: vec3<f32>, axle: vec3<f32>, r: f32, roll: f32) -> Bone {
    return Bone(c, r, axle, 0.017, PART_WHEEL, MAT_BARK, 1.5, BONE_WHEEL, r, roll);
}

// `steer`: how far the pole and the front wheels are turned (radians, towards +z).
fn wagon_figure(id: u32, load: u32, stride: f32, steer: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    var b: array<Bone, CITIZEN_BONES>;
    let turn = stride * 6.2831853;
    let shade = (citizen_rnd(id, 31u) - 0.5) * 0.6;
    // The bed jolts a little as it rolls, and not when it stands.
    let jolt = 0.0035 * (sin(turn * 3.0) + sin(turn * 5.0));
    let up = vec3<f32>(0.0, jolt, 0.0);

    // A shallow bed of boards; the pale rail along its top is what gives it an edge.
    b[0] = crate_(vec3<f32>(0.0, 0.3, 0.0) + up, vec3<f32>(0.47, 0.055, 0.155), MAT_BARK, 0.9 + shade);
    let ahead = vec3<f32>(cos(steer), 0.0, sin(steer));
    let across = vec3<f32>(-ahead.z, 0.0, ahead.x);
    let back = vec3<f32>(-WAGON_AXLE, WHEEL_BACK, 0.0);
    let front = vec3<f32>(WAGON_AXLE, WHEEL_FRONT, 0.0);
    let side = vec3<f32>(0.0, 0.0, 1.0);
    b[2] = wheel(back - side * WHEEL_OUT, side, WHEEL_BACK, turn);
    b[3] = wheel(back + side * WHEEL_OUT, side, WHEEL_BACK, turn);
    b[4] = wheel(front - across * WHEEL_OUT, across, WHEEL_FRONT, turn * 4.0 / 3.0);
    b[5] = wheel(front + across * WHEEL_OUT, across, WHEEL_FRONT, turn * 4.0 / 3.0);

    // The pole runs up between the oxen to the yoke on their necks.
    let yoke = front + ahead * POLE + vec3<f32>(0.0, 0.47 - WHEEL_FRONT, 0.0);
    b[8] = rod(front + ahead * 0.02, yoke, 0.013, MAT_BARK, 1.0);
    b[9] = rod(yoke - across * 0.21, yoke + across * 0.21, 0.02, MAT_BARK, 1.7);
    if tall > 14.0 {
        b[6] = rod(back - side * 0.19, back + side * 0.19, 0.018, MAT_BARK, 0.0);
        b[7] = rod(front - across * 0.19, front + across * 0.19, 0.018, MAT_BARK, 0.0);
        // The bench in front, and the feed box slung behind.
        b[10] = crate_(vec3<f32>(0.5, 0.36, 0.0) + up, vec3<f32>(0.035, 0.014, 0.14), MAT_BARK, 1.6);
        b[11] = crate_(vec3<f32>(-0.51, 0.285, 0.0) + up, vec3<f32>(0.04, 0.045, 0.12), MAT_BARK, 1.3);
        b[12] = rod(vec3<f32>(-0.47, 0.36, -0.158) + up, vec3<f32>(0.47, 0.36, -0.158) + up, 0.012, MAT_BARK, 1.8);
        b[13] = rod(vec3<f32>(-0.47, 0.36, 0.158) + up, vec3<f32>(0.47, 0.36, 0.158) + up, 0.012, MAT_BARK, 1.8);
    }
    if tall > 20.0 {
        // A water butt on one side; a pail that swings from the back axle.
        let s = select(-1.0, 1.0, citizen_rnd(id, 33u) < 0.5);
        b[14] = taper(vec3<f32>(0.03, 0.25, 0.2 * s) + up, vec3<f32>(0.03, 0.33, 0.2 * s) + up, 0.042, 0.042, 1.0, MAT_BARK, 1.2);
        b[14].what = BONE_CASK;
        let swing = 0.02 * sin(turn * 2.0) + 0.003 * sin(t * 1.3);
        b[15] = rod(vec3<f32>(-0.4 + swing, 0.155, 0.05), vec3<f32>(-0.4 + swing * 0.8, 0.185, 0.05), 0.026, MAT_WOAD, 0.4);
    }

    if load == LOAD_BASKET {
        // Salt meat.
        for (var i = 0u; i < 6u; i++) {
            // Five on their sides, and one on top.
            let x = select(-0.34 + 0.17 * f32(i), -0.085, i == 5u);
            let y = select(0.43, 0.565, i == 5u);
            let k = select(1u, 15u + i, i > 0u);
            b[k] = rod(vec3<f32>(x, y, -0.06) + up, vec3<f32>(x, y, 0.06) + up, 0.078, MAT_BARK, 1.2 + 0.7 * (citizen_rnd(id, 40u + i) - 0.5));
            b[k].what = BONE_CASK;
        }
    } else if load == LOAD_WOOD {
        // Three below and two on them, their sawn ends not quite level.
        for (var i = 0u; i < 5u; i++) {
            let top = i > 2u;
            let z = select(-0.098 + 0.098 * f32(i), -0.049 + 0.098 * (f32(i) - 3.0), top);
            let y = select(0.405, 0.49, top);
            let slip = (citizen_rnd(id, 40u + i) - 0.5) * 0.1;
            let k = select(1u, 15u + i, i > 0u);
            b[k] = rod(vec3<f32>(-0.47 + slip, y, z) + up, vec3<f32>(0.4 + slip, y, z) + up, 0.049, MAT_BARK, 0.5 + 0.8 * citizen_rnd(id, 46u + i));
            b[k].what = BONE_LOG;
        }
    } else if load == LOAD_CASE {
        // Fruit, heaped in four crates.
        for (var i = 0u; i < 4u; i++) {
            let own = citizen_rnd(id, 40u + i);
            let x = -0.345 + 0.23 * f32(i);
            let k = select(1u, 15u + i, i > 0u);
            b[k] = crate_(vec3<f32>(x, 0.405, 0.0) + up, vec3<f32>(0.105, 0.055, 0.145), MAT_BARK, 1.5 + 0.5 * own);
            b[19u + i] = blob(vec3<f32>(x, 0.462, 0.0) + up, 0.105, 0.05, select(MAT_MADDER, MAT_WELD, own < 0.4), 0.4 + 0.5 * own);
        }
    } else {
        // Grain: sacks heaped behind a crate or two.
        b[1] = crate_(vec3<f32>(0.29, 0.44, 0.0) + up, vec3<f32>(0.12, 0.085, 0.13), MAT_BARK, 1.7 + shade);
        b[16] = crate_(vec3<f32>(0.26, 0.58, 0.03) + up, vec3<f32>(0.08, 0.055, 0.085), MAT_BARK, 1.2 - shade);
        for (var i = 0u; i < 7u; i++) {
            let top = i > 4u;
            let own = citizen_rnd(id, 40u + i);
            let x = select(-0.38 + 0.115 * f32(i), -0.27 + 0.17 * (f32(i) - 5.0), top);
            let z = select(select(-0.065, 0.065, (i & 1u) == 1u), 0.03 * (own - 0.5), top);
            b[17u + i] = blob(vec3<f32>(x, select(0.41, 0.51, top), z) + up, 0.088 + 0.012 * own, 0.066, select(MAT_THATCH, MAT_LITTER, own < 0.4), -0.5 + 0.7 * own);
        }
    }
    return b;
}

// Whether a wheel is there: `p` on its face from the hub, `roll` how far it has turned.
fn wheel_solid(p: vec2<f32>, r: f32, roll: f32, dab: f32) -> bool {
    let l = length(p);
    let rim = max(0.028, dab * 0.9);
    if l > r {
        return false;
    }
    if l > r - rim || l < max(0.034, dab * 0.8) {
        return true;
    }
    // Where the gaps would be a dab or two they only flicker: it is a plain disc from there on.
    if dab > 0.036 {
        return true;
    }
    let part = 6.2831853 / WHEEL_SPOKES;
    let a = (fract((atan2(p.y, p.x) + roll) / part) - 0.5) * part;
    return abs(l * sin(a)) < max(0.0095, dab * 0.45);
}

fn wain_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    let d = q - bone.c;
    let along = dot(d, bone.axis);
    switch bone.what {
        case BONE_WHEEL: {
            let l = length(d - bone.axis * along);
            if l > bone.r - max(0.012, dab * 0.45) {
                return Paint(MAT_IRON, 0.3, 0.0); // the tyre
            }
            o.tone -= select(0.0, 1.3, dab > 0.036 && l < bone.r * 0.7);
            return o;
        }
        case BONE_LOG: {
            // Bark, and pale wood where it was sawn.
            if abs(along) > bone.ry * 0.985 {
                return Paint(MAT_THATCH, 0.2, 0.0);
            }
            return o;
        }
        case BONE_BED: {
            // A seam between two boards, and the shade beneath.
            if dab < 0.03 && abs(d.y) < dab * 0.5 && abs(n.y) < 0.5 {
                o.tone -= 0.7;
            }
            o.tone += select(0.0, 0.3, n.y > 0.7);
            o.ao = select(0.0, 0.35, n.y < -0.5);
            return o;
        }
        case BONE_CASK: {
            if dab < 0.03 && abs(abs(along) - bone.ry * 0.75) < max(0.008, dab * 0.5) {
                return Paint(MAT_IRON, 0.4, 0.0); // hoops
            }
            return o;
        }
        default: { return o; }
    }
}
