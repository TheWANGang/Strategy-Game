// ART DIRECTION: people (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// One look for a person wherever they turn up. `citizen_look` says who somebody is: face
// and build from their id, clothes from what they are (`DRESS_*`); `citizen_figure` how they hold themselves. Whoever moves them (citizens.rs: a
// village, a railway) only says who, where and doing what, so the same person looks the same
// in the street, on a platform and through a carriage window (`citizen_bust`).
//
// A figure is a handful of capsules, cones and spheroids in its own frame: x ahead, y up from
// the soles, z to its left, one unit tall. Bold shapes and one strong colour each: at the
// closest zoom a person is some 35 dabs tall, in a normal view of a village about 10.
//
// The engine (citizen_fields.wgsl) places the figure, draws its box and hits these solids.

// Keep in step with `Act`, `Load` and `Dress` in citizens.rs.
const ACT_WALK: u32 = 0u;
const ACT_STAND: u32 = 1u;
const ACT_TALK: u32 = 2u;
const ACT_HOE: u32 = 3u;
const ACT_SIT: u32 = 4u;
const ACT_DRAW: u32 = 5u; // hauling water up a well
const ACT_BUILD: u32 = 6u; // knocking with a mallet
const LOAD_NONE: u32 = 0u;
const LOAD_BUCKET: u32 = 1u;
const LOAD_BASKET: u32 = 2u;
const LOAD_SACK: u32 = 3u;
const LOAD_CASE: u32 = 4u;
const LOAD_HOE: u32 = 5u;
const LOAD_PACK: u32 = 6u;
const LOAD_STAFF: u32 = 7u;
const DRESS_VILLAGE: u32 = 0u;
const DRESS_TRAVEL: u32 = 1u; // the railway age: dark coats, hats
const DRESS_FARMER: u32 = 2u; // straw hat, pale smock, earthy below
const DRESS_BUILDER: u32 = 3u; // rolled sleeves, leather apron, cap
const DRESS_TRADER: u32 = 4u; // good red or blue cloth, white apron
const DRESS_PEDLAR: u32 = 5u; // russet coat, wide hat
const DRESS_WAYFARER: u32 = 6u; // hooded cloak to the calf
const DRESS_RAILWAY: u32 = 7u; // navy, peaked cap with a brass band
const DRESS_CHILD: u32 = 8u; // one bright smock, bare head

const HAT_NONE: u32 = 0u;
const HAT_STRAW: u32 = 1u;
const HAT_SCARF: u32 = 2u;
const HAT_CAP: u32 = 3u;
const HAT_TALL: u32 = 4u;
const HAT_BONNET: u32 = 5u;
const HAT_HOOD: u32 = 6u;
const HAT_PEAK: u32 = 7u;

struct CitizenLook {
    skin: u32,
    hair: u32,
    top: u32,    // shirt, bodice or coat
    lower: u32,  // breeches or skirt
    hat: u32,
    hat_mat: u32,
    skirt: bool,
    apron: u32,   // its material, 0 for none
    coat: bool,   // long sleeves and a skirt to the coat
    cloak: bool,
    stout: f32,
    tone: f32,
}

// The n-th random value (0..1) of a person.
fn citizen_rnd(id: u32, n: u32) -> f32 {
    return hash2(vec2<i32>(i32(id & 0xffffu), i32(id >> 16u)), 700u + n);
}

fn citizen_look(id: u32, dress: u32) -> CitizenLook {
    var o: CitizenLook;
    var skins = array<u32, 4>(MAT_FAIR, MAT_FAIR, MAT_OLIVE, MAT_UMBER);
    var hairs = array<u32, 5>(MAT_BARK, MAT_IRON, MAT_LITTER, MAT_THATCH, MAT_SMOKE);
    var dyes = array<u32, 7>(MAT_MADDER, MAT_WOAD, MAT_WELD, MAT_LINEN, MAT_MADDER, MAT_WOAD, MAT_RUSSET);
    var greys = array<u32, 5>(MAT_IRON, MAT_ENGINE, MAT_RUSSET, MAT_CRIMSON, MAT_WOAD);
    var plain = array<u32, 4>(MAT_RUSSET, MAT_BARK, MAT_RUSSET, MAT_WOAD);
    let pick = citizen_rnd(id, 3u);
    let hat = citizen_rnd(id, 5u);
    o.skin = skins[u32(citizen_rnd(id, 1u) * 3.999)];
    o.hair = hairs[u32(citizen_rnd(id, 2u) * 4.999)];
    o.skirt = citizen_rnd(id, 4u) < 0.5;
    o.apron = select(0u, MAT_LINEN, o.skirt && dress == DRESS_VILLAGE && citizen_rnd(id, 6u) < 0.55);
    o.coat = dress == DRESS_TRAVEL || dress == DRESS_PEDLAR || dress == DRESS_RAILWAY;
    o.cloak = dress == DRESS_WAYFARER;
    o.stout = 0.9 + 0.28 * citizen_rnd(id, 7u);
    o.tone = (citizen_rnd(id, 8u) - 0.5) * 0.7;
    o.hat = HAT_NONE;
    o.hat_mat = MAT_THATCH;
    if dress == DRESS_TRAVEL {
        o.top = greys[u32(pick * 4.999)];
        o.lower = select(MAT_IRON, o.top, o.skirt);
        if hat < 0.8 {
            o.hat = select(select(HAT_CAP, HAT_TALL, hat < 0.35), HAT_BONNET, o.skirt);
            o.hat_mat = select(MAT_IRON, select(MAT_LINEN, MAT_THATCH, hat < 0.4), o.skirt);
        }
        return o;
    }
    switch dress {
        case DRESS_FARMER: {
            o.top = select(MAT_LINEN, MAT_WELD, pick < 0.25);
            o.tone -= 0.35;
            o.lower = select(MAT_BARK, MAT_RUSSET, pick < 0.6);
            o.hat = HAT_STRAW;
            return o;
        }
        case DRESS_BUILDER: {
            o.top = select(MAT_LINEN, MAT_WOAD, pick < 0.35);
            o.lower = select(MAT_BARK, MAT_IRON, pick < 0.4);
            o.apron = MAT_LITTER;
            o.hat = select(HAT_CAP, HAT_SCARF, o.skirt);
            o.hat_mat = select(MAT_RUSSET, MAT_LINEN, o.skirt);
            return o;
        }
        case DRESS_TRADER: {
            o.top = select(MAT_MADDER, MAT_WOAD, pick < 0.45);
            o.tone += 0.3;
            o.lower = select(MAT_IRON, o.top, o.skirt);
            o.apron = MAT_LINEN;
            o.hat = select(HAT_CAP, HAT_BONNET, o.skirt);
            o.hat_mat = select(o.top, MAT_LINEN, o.skirt);
            return o;
        }
        case DRESS_PEDLAR: {
            o.top = MAT_RUSSET;
            o.lower = select(MAT_BARK, MAT_WELD, pick < 0.3);
            o.hat = HAT_STRAW; // its shape, in felt
            o.hat_mat = MAT_BARK;
            return o;
        }
        case DRESS_WAYFARER: {
            var cloaks = array<u32, 4>(MAT_WOAD, MAT_MOSS, MAT_IRON, MAT_MADDER);
            o.top = cloaks[u32(pick * 3.999)];
            o.lower = o.top;
            o.hat = HAT_HOOD;
            o.hat_mat = o.top;
            return o;
        }
        case DRESS_RAILWAY: {
            o.skirt = false;
            o.top = MAT_WOAD;
            o.tone = -1.3;
            o.lower = MAT_IRON;
            o.hat = HAT_PEAK;
            o.hat_mat = MAT_WOAD;
            return o;
        }
        case DRESS_CHILD: {
            o.top = dyes[u32(pick * 6.999)];
            o.tone += 0.4;
            o.lower = o.top;
            return o;
        }
        default: {}
    }
    o.top = dyes[u32(pick * 6.999)];
    // A skirt of the same cloth or of plain stuff; breeches are always plain.
    o.lower = select(plain[u32(citizen_rnd(id, 9u) * 3.999)], o.top, o.skirt && pick < 0.6);
    if hat < 0.34 {
        o.hat = HAT_STRAW;
    } else if hat < 0.66 {
        o.hat = select(HAT_CAP, HAT_SCARF, o.skirt);
        o.hat_mat = select(MAT_RUSSET, MAT_LINEN, o.skirt);
    }
    return o;
}

struct Bone {
    c: vec3<f32>,
    r: f32,       // 0: not there
    axis: vec3<f32>,
    ry: f32,
    kind: u32,    // PART_* (forest_common.wgsl)
    mat: u32,
    tone: f32,
    what: u32,    // BONE_*
}
const BONE_PLAIN: u32 = 0u;
const BONE_HEAD: u32 = 1u;
const BONE_BODY: u32 = 2u;
const BONE_SKIRT: u32 = 3u;

const CITIZEN_BONES: u32 = 16u;
const SHOULDER_Y: f32 = 0.74;
const LEG: f32 = 0.225; // thigh, and shin: a double step is 0.86 of the height (STRIDE in citizens.rs)
const HEAD_R: f32 = 0.105;

fn rod(a: vec3<f32>, b: vec3<f32>, r: f32, mat: u32, tone: f32) -> Bone {
    let d = b - a;
    let l = max(length(d), 1e-4);
    return Bone((a + b) * 0.5, r, d / l, l * 0.5, PART_LIMB, mat, tone, BONE_PLAIN);
}

fn blob(c: vec3<f32>, r: f32, ry: f32, mat: u32, tone: f32) -> Bone {
    return Bone(c, r, vec3<f32>(0.0, 1.0, 0.0), ry, PART_SPHEROID, mat, tone, BONE_PLAIN);
}

fn flare(foot: vec3<f32>, r: f32, high: f32, mat: u32, tone: f32) -> Bone {
    return Bone(foot + vec3<f32>(0.0, high * 0.5, 0.0), r, vec3<f32>(0.0, 1.0, 0.0), high * 0.5, PART_CONE, mat, tone, BONE_SKIRT);
}

// `tall`: the figure's height in dabs, which decides how much of it is drawn. `stride` counts
// double steps, `pace` how fully it strides (0..1), `t` is the clock.
fn citizen_figure(id: u32, act: u32, load: u32, dress: u32, stride: f32, pace: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    var b: array<Bone, CITIZEN_BONES>;
    let k = citizen_look(id, dress);
    let own = citizen_rnd(id, 11u) * 100.0;
    let turn = stride * 6.2831853;
    let walk = select(0.0, pace, act == ACT_WALK);
    let sit = act == ACT_SIT;
    let hem = vec3<f32>(0.0, 0.1, 0.0);

    // Legs. The hips ride on whichever foot reaches lowest, so nobody sinks or floats.
    var foot: array<vec3<f32>, 2>;
    var knee: array<vec3<f32>, 2>;
    var low = 1.0;
    for (var s = 0u; s < 2u; s++) {
        let ph = turn + f32(s) * 3.14159265;
        let side = select(-1.0, 1.0, s == 0u) * 0.055;
        var a = sin(ph) * 0.5 * walk;
        var bend = max(cos(ph), 0.0) * 0.95 * walk;
        if act == ACT_HOE || act == ACT_DRAW || act == ACT_BUILD {
            a = select(-0.28, 0.34, s == 0u);
            bend = 0.16;
        }
        if sit {
            a = 1.45;
            bend = 1.35;
        }
        knee[s] = vec3<f32>(sin(a), -cos(a), 0.0) * LEG + vec3<f32>(0.0, 0.0, side);
        foot[s] = knee[s] + vec3<f32>(sin(a - bend), -cos(a - bend), 0.0) * LEG;
        low = min(low, foot[s].y);
    }
    let hip = vec3<f32>(0.0, 0.035 - low, 0.0);

    // The trunk leans into a walk and over a hoe; it breathes when it stands.
    let chop = fract(t * select(0.55, 1.3, act == ACT_BUILD) + own);
    let swing = select(1.0 - smoothstep(0.0, 0.62, chop), smoothstep(0.62, 0.8, chop), chop > 0.62); // 1: struck
    let haul = 0.5 + 0.5 * sin(t * 2.6 + own);
    var lean = 0.05 * walk;
    if act == ACT_HOE {
        lean = 0.22 + 0.3 * swing;
    } else if act == ACT_DRAW {
        lean = 0.3 + 0.12 * haul;
    } else if act == ACT_BUILD {
        lean = 0.02 + 0.14 * swing;
    }
    let sway = select(0.0, 0.012 * sin(t * 0.9 + own), walk == 0.0);
    let spine = vec3<f32>(sin(lean), cos(lean), sway);
    let neck = hip + spine * (SHOULDER_Y - 0.45);
    let cloth = k.tone;

    // Everything below a few dabs is left out, so what is drawn is always whole dabs.
    let limbs = tall > 6.5;
    if limbs {
        for (var s = 0u; s < 2u; s++) {
            let thin = select(0.046, 0.036, k.skirt);
            let leg = select(k.lower, k.skin, k.skirt);
            if tall > 12.0 {
                b[s * 2u] = rod(hip + vec3<f32>(0.0, 0.0, knee[s].z), hip + knee[s], thin * 1.1, leg, cloth * 0.5);
                b[s * 2u + 1u] = rod(hip + knee[s], hip + foot[s], thin, leg, cloth * 0.5 - 0.3);
            } else {
                b[s * 2u] = rod(hip + vec3<f32>(0.0, 0.0, knee[s].z), hip + foot[s], thin * 1.15, leg, cloth * 0.5 - 0.15);
            }
            if tall > 18.0 {
                let f = hip + foot[s];
                b[11u + s] = rod(f, f + vec3<f32>(0.055, 0.0, 0.0), 0.034, MAT_BARK, -0.6);
            }
        }
    }

    let trunk = rod(hip + spine * 0.05, neck - spine * 0.05, 0.088 * k.stout, k.top, cloth);
    b[4] = trunk;
    b[4].what = BONE_BODY;
    if k.cloak {
        // From the shoulders to the calf, over everything.
        let lag = vec3<f32>(-0.05 * walk, 0.0, 0.02 * walk * sin(turn));
        b[5] = flare(vec3<f32>(0.0, 0.16, 0.0) + lag, 0.17 * k.stout, 0.72 - select(0.0, 0.3, sit), k.lower, cloth - 0.1);
    } else if k.skirt {
        // To the ankle, swinging a little behind the stride.
        let foot_y = select(0.1, 0.04, sit);
        let lag = vec3<f32>(-0.03 * walk * cos(turn * 2.0) + sit_forward(sit), 0.0, 0.02 * walk * sin(turn));
        b[5] = flare(vec3<f32>(0.0, foot_y, 0.0) + lag, 0.155 * k.stout, 0.78 - select(0.0, 0.3, sit), k.lower, cloth - 0.1);
    } else {
        // A tunic or coat to the thigh.
        b[5] = flare(hip + vec3<f32>(0.0, select(-0.1, -0.02, sit), 0.0), select(0.118, 0.13, k.coat || dress == DRESS_FARMER) * k.stout, 0.5, k.top, cloth - 0.12);
    }

    // The head turns to look about when standing, nods in talk.
    let look = select(0.0, sin(t * 0.35 + own) * sin(t * 0.13 + own * 2.0), walk == 0.0 && act != ACT_HOE && act != ACT_BUILD);
    let nod = select(0.0, 0.012 * sin(t * 3.1 + own), act == ACT_TALK);
    let head = neck + spine * (HEAD_R + 0.055) + vec3<f32>(0.012 + nod, 0.0, 0.0);
    b[6] = blob(head, HEAD_R * 0.92, HEAD_R * 1.08, k.skin, 0.25);
    b[6].what = BONE_HEAD;
    b[6].axis = vec3<f32>(cos(look), 0.0, sin(look)); // where the face is
    if tall > 5.0 {
        let crown = head + vec3<f32>(-0.004, HEAD_R * 0.62, 0.0);
        if k.hat == HAT_HOOD {
            // Up over the head and down to the shoulders.
            b[7] = blob(head + vec3<f32>(-0.035, 0.02, 0.0), HEAD_R * 1.12, HEAD_R * 1.25, k.hat_mat, cloth + 0.1);
            b[8] = blob(neck + vec3<f32>(-0.01, 0.0, 0.0), 0.125, 0.07, k.hat_mat, cloth);
        } else if k.hat == HAT_PEAK {
            b[7] = blob(crown + vec3<f32>(0.03, -0.012, 0.0), HEAD_R * 1.12, 0.026, MAT_WELD, 0.6);
            b[8] = blob(crown + vec3<f32>(0.0, 0.035, 0.0), HEAD_R * 1.05, 0.045, k.hat_mat, -1.0);
        } else if k.hat == HAT_STRAW || k.hat == HAT_BONNET {
            b[7] = blob(crown, HEAD_R * select(1.35, 1.85, k.hat == HAT_STRAW), 0.024, k.hat_mat, 0.35);
            b[8] = blob(crown + vec3<f32>(0.0, 0.03, 0.0), HEAD_R * 0.92, 0.065, k.hat_mat, 0.1);
        } else if k.hat == HAT_TALL {
            b[7] = blob(crown, HEAD_R * 1.4, 0.02, k.hat_mat, 0.6);
            b[8] = rod(crown, crown + vec3<f32>(0.0, 0.09, 0.0), HEAD_R * 0.78, k.hat_mat, 0.2);
        } else if k.hat == HAT_SCARF {
            b[7] = blob(head + vec3<f32>(-0.028, 0.026, 0.0), HEAD_R * 1.02, HEAD_R * 1.12, k.hat_mat, 0.0);
        } else if k.hat == HAT_CAP {
            b[7] = blob(crown + vec3<f32>(0.012, 0.012, 0.0), HEAD_R * 1.06, 0.06, k.hat_mat, 0.2);
        }
    }

    // Arms, and what they carry.
    if tall > 8.0 {
        for (var s = 0u; s < 2u; s++) {
            let side = select(-1.0, 1.0, s == 0u);
            let at = neck + vec3<f32>(0.0, -0.035, side * 0.1 * k.stout);
            let ph = turn + f32(s) * 3.14159265;
            var a = -sin(ph) * 0.55 * walk + 0.04;
            var fold = 0.25 + 0.3 * walk;
            var out = side * 0.035;
            if act == ACT_TALK && s == u32(own) % 2u {
                let g = max(sin(t * 0.8 + own), 0.0);
                a = 0.25 * g;
                fold = 0.4 + (1.2 + 0.25 * sin(t * 5.0 + own)) * g;
            } else if act == ACT_HOE {
                a = 1.35 - 0.75 * swing;
                fold = 0.45;
                out = -side * 0.05;
            } else if act == ACT_BUILD {
                // One hand steadies the work, the other knocks.
                a = select(1.0, 1.75 - 0.8 * swing, s == 0u);
                fold = select(0.35, 1.0 - 0.6 * swing, s == 0u);
                out = -side * 0.03;
            } else if act == ACT_DRAW {
                a = 0.7 + 0.5 * select(haul, 1.0 - haul, s == 0u);
                fold = 0.5;
                out = -side * 0.04;
            } else if sit {
                a = 0.55;
                fold = 0.7;
                out = -side * 0.02;
            } else if load == LOAD_BASKET {
                a = 0.35;
                fold = 1.15;
                out = -side * 0.02;
            } else if (load == LOAD_SACK || load == LOAD_HOE) && s == 0u {
                a = 0.4;
                fold = 2.3;
            } else if load == LOAD_STAFF && s == 0u {
                a = 0.55 + 0.2 * sin(turn) * walk;
                fold = 0.8;
            } else if (load == LOAD_BUCKET || load == LOAD_CASE) && s == 0u {
                a = a * 0.2;
                fold = 0.05;
            }
            let elbow = at + vec3<f32>(sin(a), -cos(a), 0.0) * 0.165 + vec3<f32>(0.0, 0.0, out);
            let hand = elbow + vec3<f32>(sin(a + fold), -cos(a + fold), 0.0) * 0.155;
            // One arm in two bones, or in one from afar.
            if tall > 14.0 {
                b[9u + s] = rod(at, elbow, 0.036, k.top, cloth + 0.15);
                b[13u + s] = rod(elbow, hand, 0.03, select(k.skin, k.top, k.coat || k.cloak), 0.1);
            } else {
                b[9u + s] = rod(at, hand, 0.034, k.top, cloth + 0.15);
            }
            if s == 0u {
                b[15] = citizen_load(select(load, LOAD_HOE, act == ACT_HOE), act, hand, neck, swing);
            }
        }
    }
    return b;
}

fn sit_forward(sit: bool) -> f32 {
    return select(0.0, 0.08, sit);
}

fn citizen_load(load: u32, act: u32, hand: vec3<f32>, neck: vec3<f32>, swing: f32) -> Bone {
    if act == ACT_BUILD {
        // The mallet's head, at the end of a haft too thin to draw.
        let c = hand + mix(vec3<f32>(-0.02, 0.1, 0.0), vec3<f32>(0.1, 0.02, 0.0), swing);
        return rod(c - vec3<f32>(0.035, 0.0, 0.0), c + vec3<f32>(0.035, 0.0, 0.0), 0.042, MAT_BARK, 1.3);
    }
    switch load {
        case LOAD_BUCKET: {
            let c = hand - vec3<f32>(0.0, 0.1, 0.0);
            return rod(c - vec3<f32>(0.0, 0.028, 0.0), c + vec3<f32>(0.0, 0.028, 0.0), 0.06, MAT_BARK, 1.1);
        }
        case LOAD_BASKET: { return blob(vec3<f32>(hand.x + 0.03, hand.y + 0.0, 0.0), 0.12, 0.075, MAT_WELD, -0.4); }
        case LOAD_SACK: { return blob(neck + vec3<f32>(-0.1, -0.02, 0.05), 0.105, 0.14, MAT_LINEN, -0.7); }
        case LOAD_PACK: { return rod(neck + vec3<f32>(-0.17, -0.2, 0.0), neck + vec3<f32>(-0.15, 0.03, 0.0), 0.105, MAT_LITTER, 0.3); }
        case LOAD_STAFF: { return rod(hand + vec3<f32>(0.03, 0.26, 0.0), vec3<f32>(hand.x + 0.02, 0.03, hand.z), 0.018, MAT_BARK, 1.2); }
        case LOAD_CASE: {
            let c = hand - vec3<f32>(0.0, 0.09, 0.0);
            return rod(c - vec3<f32>(0.06, 0.0, 0.0), c + vec3<f32>(0.06, 0.0, 0.0), 0.06, MAT_LITTER, 0.0);
        }
        case LOAD_HOE: {
            if act == ACT_HOE {
                // From the hands down to where it bites.
                let tip = mix(vec3<f32>(0.42, 0.95, 0.0), vec3<f32>(0.5, 0.03, 0.0), swing);
                return rod(mix(hand, tip, -0.25), tip, 0.02, MAT_BARK, 1.2);
            }
            return rod(neck + vec3<f32>(0.2, -0.12, 0.11), neck + vec3<f32>(-0.42, 0.2, 0.11), 0.02, MAT_BARK, 1.2);
        }
        default: {}
    }
    var none: Bone;
    return none;
}

// The skin of a hit: `n` in the figure's frame, `dab` the height of a dab in figure heights.
fn citizen_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dress: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    let k = citizen_look(id, dress);
    if bone.what == BONE_HEAD {
        let ahead = dot(n, bone.axis);
        let across = dot(n, vec3<f32>(-bone.axis.z, 0.0, bone.axis.x));
        // Hair over the top and back, cut lower behind.
        if n.y > 0.52 || ahead < 0.12 - 0.3 * n.y {
            return Paint(k.hair, 0.2, 0.0);
        }
        if dab < 0.042 && ahead > 0.4 && abs(abs(across) - 0.42) < 0.17 && abs(n.y - 0.08) < 0.17 {
            return Paint(MAT_BARK, -0.8, 0.0);
        }
        // A beard on some.
        if !k.skirt && citizen_rnd(id, 12u) < 0.4 && n.y < -0.18 {
            return Paint(k.hair, 0.0, 0.0);
        }
        return o;
    }
    if bone.what == BONE_SKIRT || bone.what == BONE_BODY {
        if k.apron != 0u && n.x > 0.62 && q.y < 0.66 {
            return Paint(k.apron, 0.0, 0.0);
        }
        if dab < 0.07 && !k.skirt && abs(q.y - 0.47) < max(0.016, dab * 0.5) && !k.coat && !k.cloak {
            return Paint(MAT_BARK, 0.0, 0.0); // a belt
        }
        // Brass buttons down a uniform.
        if dress == DRESS_RAILWAY && dab < 0.06 && n.x > 0.9 && fract(q.y * 11.0) < 0.45 {
            return Paint(MAT_WELD, 0.8, 0.0);
        }
        // Folds, once they span dabs.
        if dab < 0.05 && bone.what == BONE_SKIRT {
            o.tone += select(0.0, -0.45, sin(atan2(n.z, n.x) * 7.0 + f32(id & 7u)) > 0.45);
        }
        o.ao = 0.12 * (1.0 - smoothstep(0.1, 0.45, q.y));
    }
    return o;
}

// Somebody seen through a window: `p` from the middle of their face, in heights (x across, y
// up). A material of 0 is nobody there.
fn citizen_bust(p: vec2<f32>, id: u32, dress: u32) -> Paint {
    let k = citizen_look(id, dress);
    if k.hat != HAT_NONE && p.y > HEAD_R * 0.55 && p.y < HEAD_R * 1.5 && abs(p.x) < HEAD_R * 1.05 {
        return Paint(k.hat_mat, 0.3, 0.1);
    }
    if length(p * vec2<f32>(1.0, 0.9)) < HEAD_R {
        return Paint(select(k.skin, k.hair, p.y > HEAD_R * 0.5), 0.2, 0.1);
    }
    if p.y < -HEAD_R && abs(p.x) < 0.14 * k.stout {
        return Paint(k.top, k.tone, 0.15);
    }
    return Paint(0u, 0.0, 0.0);
}
