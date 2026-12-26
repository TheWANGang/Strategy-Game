// ART DIRECTION: people (see art/README.md). Prepended to the forest shader
// (src/cdlod/shaders.rs).
//
// One look for a person wherever they turn up. `citizen_look` says who somebody is: face
// and build from their id, clothes from what they are (`DRESS_*`); `citizen_figure` how they
// hold themselves. Whoever moves them (citizens.rs: a village, a railway) only says who, where and doing what, so the same person looks the same
// in the street, on a platform and through a carriage window (`citizen_bust`).
//
// A figure is some two dozen tapered limbs, bells and spheroids in its own frame: x ahead, y up
// from the soles, z to its left, one unit tall. It is about six heads tall, broad at the
// shoulder and narrow at the waist, shallower than it is wide, with real hands and boots, so
// it reads as a person by its outline. From afar the head grows a little and the small parts
// go: in a normal view of a village somebody is 10 dabs tall, at the closest zoom up to 75. From
// about 42 on (`FINE_DAB`) they have a face, and their clothes seams, buttons and patches.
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
const ACT_WARM: u32 = 7u; // feeding a fire, then warming their hands at it
const ACT_NAP: u32 = 8u; // the last three are cats' (cats.wgsl)
const ACT_GROOM: u32 = 9u;
const ACT_HUNT: u32 = 10u;
const ACT_GRAZE: u32 = 11u; // what sheep and cattle do; they also nap
const ACT_FRISK: u32 = 12u; // a lamb's, a calf's
const ACT_HOWL: u32 = 13u; // wolves' (wolves.wgsl), who also stalk (ACT_HUNT), sit and nap
const ACT_RUN: u32 = 14u;
const ACT_SNARL: u32 = 15u; // at bay, snapping
const LOAD_NONE: u32 = 0u;
const LOAD_BUCKET: u32 = 1u;
const LOAD_BASKET: u32 = 2u;
const LOAD_SACK: u32 = 3u;
const LOAD_CASE: u32 = 4u;
const LOAD_HOE: u32 = 5u;
const LOAD_PACK: u32 = 6u;
const LOAD_STAFF: u32 = 7u;
const LOAD_WOOD: u32 = 8u; // a log in both arms
const DRESS_VILLAGE: u32 = 0u;
const DRESS_TRAVEL: u32 = 1u; // the railway age: dark coats, hats
const DRESS_FARMER: u32 = 2u; // straw hat, pale smock, earthy below
const DRESS_BUILDER: u32 = 3u; // rolled sleeves, leather apron, cap
const DRESS_TRADER: u32 = 4u; // good red or blue cloth, white apron
const DRESS_PEDLAR: u32 = 5u; // russet coat, wide hat
const DRESS_WAYFARER: u32 = 6u; // hooded cloak to the calf
const DRESS_RAILWAY: u32 = 7u; // navy, peaked cap with a brass band
const DRESS_CHILD: u32 = 8u; // one bright smock, bare head
const DRESS_CAT: u32 = 9u; // not a person at all (cats.wgsl)
const DRESS_PARSON: u32 = 10u; // the village's Parson Puss
const DRESS_SHEEP: u32 = 11u; // nor these (sheep.wgsl)
const DRESS_RAM: u32 = 12u;
const DRESS_LAMB: u32 = 13u;
const DRESS_COW: u32 = 14u; // nor these (cattle.wgsl)
const DRESS_BULL: u32 = 15u;
const DRESS_CALF: u32 = 16u;
const DRESS_WOLF: u32 = 17u; // nor these (wolves.wgsl)
const DRESS_ALPHA: u32 = 18u; // the leader of a pack
const DRESS_WAGON: u32 = 19u; // nor alive (wagons.wgsl)

const HAT_NONE: u32 = 0u;
const HAT_STRAW: u32 = 1u;
const HAT_SCARF: u32 = 2u;
const HAT_CAP: u32 = 3u;
const HAT_TALL: u32 = 4u;
const HAT_BONNET: u32 = 5u;
const HAT_HOOD: u32 = 6u;
const HAT_PEAK: u32 = 7u;

const HAIR_SHORT: u32 = 0u;
const HAIR_LONG: u32 = 1u;
const HAIR_BUN: u32 = 2u;

struct CitizenLook {
    skin: u32,
    hair: u32,
    top: u32,    // waistcoat, bodice, smock or coat
    sleeve: u32,
    rolled: bool, // sleeves up to the elbow
    boots: u32,
    hair_cut: u32, // HAIR_*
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
    var o = citizen_clothes(id, dress);
    // Most wear a shirt under what they have on; coats, cloaks and smocks are whole.
    let whole = o.coat || o.cloak || dress == DRESS_FARMER || dress == DRESS_CHILD;
    if o.hat == HAT_SCARF {
        var scarves = array<u32, 4>(MAT_LINEN, MAT_LINEN, MAT_MADDER, MAT_WOAD);
        o.hat_mat = scarves[u32(citizen_rnd(id, 20u) * 3.999)];
    }
    o.sleeve = select(MAT_LINEN, o.top, whole || (dress == DRESS_VILLAGE && citizen_rnd(id, 13u) < 0.25));
    o.rolled = dress == DRESS_BUILDER || (!o.coat && !o.cloak && citizen_rnd(id, 14u) < 0.45);
    o.boots = select(MAT_BARK, MAT_IRON, o.coat || citizen_rnd(id, 15u) < 0.3);
    let cut = citizen_rnd(id, 16u);
    o.hair_cut = select(HAIR_SHORT, select(HAIR_LONG, HAIR_BUN, cut < 0.5), o.skirt);
    return o;
}

fn citizen_clothes(id: u32, dress: u32) -> CitizenLook {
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
    o.stout = 0.92 + 0.26 * citizen_rnd(id, 7u) * citizen_rnd(id, 17u);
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
            o.skirt = false;
            o.top = select(MAT_RUSSET, MAT_LINEN, citizen_rnd(id, 9u) < 0.5);
            o.lower = MAT_BARK;
            o.hat = HAT_HOOD;
            o.hat_mat = cloaks[u32(pick * 3.999)]; // and the cloak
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
    r: f32,       // at the start of the axis; 0: not there
    axis: vec3<f32>,
    ry: f32,
    kind: u32,    // PART_* (forest_common.wgsl), or one of those below
    mat: u32,
    tone: f32,
    what: u32,    // BONE_*
    r2: f32,      // at the end of the axis
    flat: f32,    // how deep it is (x) for its width
}
const PART_TAPER: u32 = 14u; // a limb thicker at one end, both ends round
// A wagon's (wagons.wgsl): a box, `r` its half width and `r2` its half height; a spoked wheel on
// its axle, `flat` how far it has turned.
const PART_BOX: u32 = 12u;
const PART_WHEEL: u32 = 13u;
const PART_BELL: u32 = 15u;  // the same, cut off flat at its start: a skirt, a coat, a cloak

const BONE_PLAIN: u32 = 0u;
const BONE_HEAD: u32 = 1u;
const BONE_BODY: u32 = 2u;
const BONE_SKIRT: u32 = 3u;
const BONE_SHIN: u32 = 4u;
const BONE_NECK: u32 = 5u;
const BONE_CLOAK: u32 = 6u;
const BONE_FOREARM: u32 = 7u;
const BONE_BRIM: u32 = 8u;
const BONE_CROWN: u32 = 9u;
const BONE_SCARF: u32 = 10u;
const BONE_LOAD: u32 = 11u;

const CITIZEN_BONES: u32 = 25u;
const LEG: f32 = 0.225; // thigh, and shin: a double step is 0.86 of the height (STRIDE in citizens.rs)
const HIP_TO_NECK: f32 = 0.33;
const HEAD_R: f32 = 0.078;

fn taper(a: vec3<f32>, b: vec3<f32>, ra: f32, rb: f32, flat: f32, mat: u32, tone: f32) -> Bone {
    let d = b - a;
    let l = max(length(d), 1e-4);
    return Bone((a + b) * 0.5, ra, d / l, l * 0.5, PART_TAPER, mat, tone, BONE_PLAIN, rb, flat);
}

fn rod(a: vec3<f32>, b: vec3<f32>, r: f32, mat: u32, tone: f32) -> Bone {
    return taper(a, b, r, r, 1.0, mat, tone);
}

fn blob(c: vec3<f32>, r: f32, ry: f32, mat: u32, tone: f32) -> Bone {
    return Bone(c, r, vec3<f32>(0.0, 1.0, 0.0), ry, PART_SPHEROID, mat, tone, BONE_PLAIN, r, 1.0);
}

// Cloth hanging from `top` down to a hem at `foot`.
fn bell(foot: vec3<f32>, top: vec3<f32>, r_foot: f32, r_top: f32, flat: f32, mat: u32, tone: f32) -> Bone {
    var o = taper(foot, top, r_foot, r_top, flat, mat, tone);
    o.kind = PART_BELL;
    o.what = BONE_SKIRT;
    return o;
}

// How high one at play springs at this stride (0: it only runs). Strides are counted to 64 for
// `ACT_FRISK`, so that each can differ.
fn gambol(id: u32, stride: f32) -> f32 {
    let n = u32(max(stride, 0.0));
    let a = citizen_rnd(id, 64u + n % 64u);
    let b = citizen_rnd(id, 64u + (n + 1u) % 64u);
    let spring = select(vec2<f32>(0.0), 0.35 + (vec2<f32>(a, b) - 0.45) * 1.7, vec2<f32>(a, b) > vec2<f32>(0.45));
    return mix(spring.x, spring.y, smoothstep(0.55, 1.0, fract(stride)));
}

// `tall`: the figure's height in dabs, which decides how much of it is drawn. `stride` counts
// double steps, `pace` how far it is into what it does (0: just standing, 1: in full stride or
// hard at work), so nobody snaps from one pose to another; `t` is the clock.
fn citizen_figure(id: u32, act: u32, load: u32, dress: u32, stride: f32, pace: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    if dress == DRESS_WAGON {
        return wagon_figure(id, load, stride, pace, t, tall);
    }
    if dress >= DRESS_WOLF {
        return wolf_figure(id, act, dress, stride, pace, t, tall);
    }
    if dress >= DRESS_COW {
        return cow_figure(id, act, dress, stride, pace, t, tall);
    }
    if dress >= DRESS_SHEEP {
        return sheep_figure(id, act, dress, stride, pace, t, tall);
    }
    if dress >= DRESS_CAT {
        return cat_figure(id, act, dress, stride, pace, t, tall);
    }
    var b: array<Bone, CITIZEN_BONES>;
    let k = citizen_look(id, dress);
    let own = citizen_rnd(id, 11u) * 100.0;
    let turn = stride * 6.2831853;
    let sit = act == ACT_SIT;
    let labour = act == ACT_HOE || act == ACT_DRAW || act == ACT_BUILD || act == ACT_WARM;
    // Three poses, mixed: walking, standing about, and at work or seated. They sum to 1.
    let walk = select(0.0, pace, act == ACT_WALK);
    let busy = select(0.0, pace, labour || sit);
    let still = 1.0 - walk - busy;
    let talk = select(0.0, pace, act == ACT_TALK);
    let near = tall > 14.0;
    let rest = select(-1.0, 1.0, citizen_rnd(id, 18u) < 0.5);
    // Standing, the weight goes over from one leg to the other now and then.
    let shift = clamp(2.6 * sin(t * (0.3 + 0.25 * citizen_rnd(id, 21u)) + own), -1.0, 1.0);
    // How freely somebody swings along.
    let swagger = 0.75 + 0.5 * citizen_rnd(id, 22u);

    // Legs. The hips ride on whichever foot reaches lowest, so nobody sinks or floats.
    var foot: array<vec3<f32>, 2>;
    var knee: array<vec3<f32>, 2>;
    var shin: array<f32, 2>;
    var low = 1.0;
    for (var s = 0u; s < 2u; s++) {
        let ph = turn + f32(s) * 3.14159265;
        let side = select(-1.0, 1.0, s == 0u);
        // Thigh forward, knee bent, foot out to the side.
        let going = vec3<f32>(sin(ph) * 0.5 + 0.03, 0.07 + 0.95 * pow(max(cos(ph + 0.2), 0.0), 1.3), 0.0);
        let free = 0.5 - 0.5 * side * shift;
        let standing = vec3<f32>(mix(-0.03, 0.2, free), 0.28 * free, mix(0.004, 0.024, free));
        var working = vec3<f32>(select(-0.28, 0.34, s == 0u), 0.2, 0.02);
        if act == ACT_WARM {
            working = standing;
        } else if sit {
            working = vec3<f32>(1.42, 1.3 + 0.12 * side * rest + 0.05 * sin(t * 0.7 + own + side), 0.012);
        }
        let g = going * walk + standing * still + working * busy;
        let z = side * 0.046;
        knee[s] = vec3<f32>(sin(g.x) * LEG, -cos(g.x) * LEG, z + side * g.z * 0.6);
        shin[s] = g.x - g.y;
        foot[s] = knee[s] + vec3<f32>(sin(shin[s]) * LEG, -cos(shin[s]) * LEG, side * g.z * 0.4);
        low = min(low, foot[s].y);
    }
    // Over whichever foot bears the weight.
    let over = shift * 0.024 * still + 0.016 * cos(turn) * walk;
    let hip = vec3<f32>(0.0, 0.032 - low, over);

    // The trunk leans into a walk and over a hoe; it breathes when it stands.
    let chop = fract(t * select(0.55, 1.3, act == ACT_BUILD) + own);
    let swing = select(1.0 - smoothstep(0.0, 0.62, chop), smoothstep(0.62, 0.8, chop), chop > 0.62); // 1: struck
    let haul = 0.5 + 0.5 * sin(t * 2.6 + own);
    var stoop = 0.0;
    if act == ACT_HOE {
        stoop = 0.22 + 0.3 * swing;
    } else if act == ACT_DRAW {
        stoop = 0.3 + 0.12 * haul;
    } else if act == ACT_BUILD {
        stoop = 0.02 + 0.14 * swing;
    } else if act == ACT_WARM {
        stoop = select(0.1 + 0.03 * sin(t * 0.6 + own), 0.3, load == LOAD_WOOD);
    } else if sit {
        stoop = 0.12 + 0.03 * sin(t * 0.5 + own);
    }
    let breath = sin(t * 1.5 + own);
    var lean = stoop * busy + (0.08 + 0.025 * cos(turn * 2.0)) * walk + (0.006 * breath + 0.05 * talk * sin(t * 0.9 + own)) * still;
    if load == LOAD_SACK || load == LOAD_PACK {
        lean += 0.09;
    }
    // The shoulders tilt and turn against the hips.
    let look = 0.85 * clamp(2.0 * sin(t * 0.4 + own) * sin(t * 0.17 + own * 2.0), -1.0, 1.0) * (1.0 - 0.7 * walk) * (1.0 - select(0.0, busy, labour));
    let twist = 0.3 * swagger * sin(turn) * walk + 0.22 * look * still + 0.25 * (swing - 0.5) * busy * f32(act == ACT_BUILD);
    let spine = vec3<f32>(sin(lean), cos(lean), -2.2 * over);
    let tilt = 0.012 * shift * still;
    let neck = hip + spine * HIP_TO_NECK;
    let waist = hip + spine * 0.085;
    let cloth = k.tone;
    let broad = k.stout * select(1.0, 0.88, k.skirt);

    // Everything below a few dabs is left out, so what is drawn is always whole dabs.
    if tall > 6.5 {
        for (var s = 0u; s < 2u; s++) {
            // Seated, a skirt lies over the lap.
            let lap = k.skirt && sit;
            let leg = k.lower;
            let top = hip + vec3<f32>(0.0, 0.0, select(-1.0, 1.0, s == 0u) * 0.042);
            let kn = hip + knee[s];
            let an = hip + foot[s];
            let calf = select(leg, k.boots, k.skirt);
            if k.skirt && !sit && !k.cloak {
                // Only what shows below the hem.
                b[s * 3u + 1u] = taper(an + vec3<f32>(0.0, 0.05, 0.0), an, 0.03, 0.028, 1.0, calf, cloth * 0.4 - 0.2);
            } else if tall > 12.0 {
                b[s * 3u] = taper(top, kn, select(0.056, 0.066, lap) * k.stout, select(0.041, 0.062, lap), 1.0, leg, cloth * 0.4);
                b[s * 3u + 1u] = taper(kn, an + vec3<f32>(0.0, 0.012, 0.0), 0.041, 0.029, 1.0, calf, cloth * 0.4 - 0.2);
                b[s * 3u + 1u].what = BONE_SHIN;
            } else {
                b[s * 3u] = taper(top, an, 0.055, 0.036, 1.0, leg, cloth * 0.4 - 0.1);
                b[s * 3u].what = BONE_SHIN;
            }
            if tall > 18.0 {
                // The toe follows the shin, so it lifts and pushes off.
                let toe = vec3<f32>(cos(shin[s] * 0.7), sin(shin[s] * 0.7), select(-0.22, 0.22, s == 0u) * (1.0 - walk));
                b[s * 3u + 2u] = taper(an - toe * 0.012, an + toe * 0.066, 0.031, 0.026, 1.0, k.boots, -0.4);
            }
        }
    }

    // The trunk: wide at the shoulders, narrow at the waist, and shallow.
    let chest = neck - spine * 0.075;
    b[6] = taper(waist - spine * 0.03, chest, 0.076 * k.stout, 0.094 * broad, 0.72, k.top, cloth);
    b[6].what = BONE_BODY;
    if tall > 9.0 {
        let half = 0.074 * broad;
        let yoke = neck - spine * 0.046;
        let span = vec3<f32>(half * sin(twist), tilt, half * cos(twist));
        b[7] = rod(yoke - span, yoke + span, 0.043, k.top, cloth + 0.1);
        b[7].what = BONE_BODY;
    }

    // What hangs from it.
    let drag = (0.05 + 0.02 * cos(turn * 2.0)) * walk;
    let swish = 0.026 * walk * sin(turn - 0.6) + over * 0.4;
    if k.skirt && !k.cloak {
        if sit {
            // Over the knees and down.
            let front = hip + (knee[0] + knee[1]) * 0.5;
            b[8] = bell(vec3<f32>(front.x + 0.015, 0.05, 0.0), front, 0.115, 0.07, 0.75, k.lower, cloth - 0.05);
            b[9] = blob(hip + vec3<f32>(0.0, 0.02, 0.0), 0.095 * k.stout, 0.08, k.lower, cloth - 0.05);
        } else {
            b[8] = bell(vec3<f32>(-drag * 0.5, 0.03, swish), waist - spine * 0.05, 0.142, 0.088 * k.stout, mix(0.86, 1.4, walk), k.lower, cloth - 0.05); // the stride fills it
            b[9] = blob(waist - spine * 0.045, 0.094 * k.stout, 0.062, k.lower, cloth);
        }
    } else {
        // The skirts of a tunic, a coat to the knee, or just the seat of the breeches.
        let long = select(0.1, 0.19, k.coat) + select(0.0, 0.05, dress == DRESS_FARMER || dress == DRESS_CHILD);
        if sit {
            b[8] = blob(hip + vec3<f32>(0.01, 0.01, 0.0), 0.088 * k.stout, 0.075, k.top, cloth - 0.1);
        } else {
            let hem = hip + vec3<f32>(-drag * 0.3, -long, swish * 0.5);
            b[8] = bell(hem, waist, 0.103 * k.stout, 0.078 * k.stout, 0.84, k.top, cloth - 0.1);
        }
    }
    if k.cloak {
        // Open in front, over one shoulder and down to the calf.
        let hem_y = select(0.2, 0.06, sit);
        b[9] = bell(vec3<f32>(-0.045 - drag, hem_y, swish), neck - spine * 0.05 - vec3<f32>(0.02, 0.0, 0.0), 0.158, 0.112 * broad, 0.86, k.hat_mat, cloth - 0.1);
        b[9].what = BONE_CLOAK;
    }

    // The head turns to look about when standing, nods in talk. It is drawn larger from afar,
    // and on a child.
    let nod = 0.012 * talk * sin(t * 3.1 + own) * step(0.0, sin(t * 0.7 + own));
    let hr = HEAD_R * mix(1.28, 1.0, smoothstep(9.0, 24.0, tall)) * select(1.0, 1.22, dress == DRESS_CHILD);
    let face = vec3<f32>(cos(look), 0.0, sin(look));
    // (It keeps level while the back sways.)
    let head = neck + mix(spine, vec3<f32>(0.0, 1.0, 0.0), 0.5) * (hr * 1.1 + 0.03) + face * (0.014 + nod);
    if near {
        b[10] = taper(neck - spine * 0.03, head, 0.036, 0.034, 1.0, k.skin, 0.0);
        b[10].what = BONE_NECK;
    }
    // From the skull down and forward to the chin.
    b[11] = taper(head + vec3<f32>(0.0, hr * 0.14, 0.0) - face * hr * 0.1, head - vec3<f32>(0.0, hr * 0.42, 0.0) + face * hr * 0.16, hr * 0.92, hr * 0.62, 1.0, k.skin, 0.2);
    b[11].what = BONE_HEAD;
    if tall > 5.0 {
        // Hair, or a beard.
        let nape = head - face * hr * 0.55;
        if k.hat != HAT_HOOD && near {
            if k.hair_cut == HAIR_LONG {
                b[12] = taper(nape + vec3<f32>(0.0, hr * 0.2, 0.0), nape - face * 0.022 - vec3<f32>(0.0, hr * 1.9, 0.0), hr * 0.72, hr * 0.34, 1.0, k.hair, 0.0);
            } else if k.hair_cut == HAIR_BUN && k.hat != HAT_SCARF {
                b[12] = blob(nape - face * hr * 0.62 + vec3<f32>(0.0, hr * 0.3, 0.0), hr * 0.5, hr * 0.46, k.hair, 0.15);
            } else if !k.skirt && dress != DRESS_CHILD && citizen_rnd(id, 12u) < 0.4 {
                let chin = head + face * hr * 0.42 - vec3<f32>(0.0, hr * 0.62, 0.0);
                b[12] = taper(chin, chin - vec3<f32>(0.0, hr * 0.42, 0.0), hr * 0.5, hr * 0.26, 1.0, k.hair, 0.0);
            }
        }
        if tall > 26.0 {
            b[13] = blob(head + face * hr * 0.92 - vec3<f32>(0.0, hr * 0.12, 0.0), hr * 0.17, hr * 0.24, k.skin, 0.55);
        }
        let crown = head + vec3<f32>(0.0, hr * 0.5, 0.0) - face * hr * 0.1;
        let up = vec3<f32>(0.0, hr, 0.0);
        switch k.hat {
            case HAT_HOOD: {
                b[14] = taper(head - face * hr * 0.3 + up * 0.22, head - face * hr * 0.75 - up * 0.5, hr * 1.12, hr * 0.8, 1.0, k.hat_mat, cloth + 0.1);
                b[15] = taper(neck - vec3<f32>(0.02, 0.012, 0.05), neck - vec3<f32>(0.02, 0.012, -0.05), 0.062, 0.062, 1.0, k.hat_mat, cloth + 0.2);
            }
            case HAT_PEAK: {
                b[14] = blob(crown + face * hr * 0.62 - up * 0.1, hr * 0.7, hr * 0.12, MAT_IRON, 0.4);
                b[15] = bell(crown - up * 0.08, crown + up * 0.42, hr * 0.95, hr * 1.06, 1.0, k.hat_mat, -0.6);
                b[15].what = BONE_PLAIN;
            }
            case HAT_STRAW: {
                // The brim dips a little in front.
                b[14] = blob(crown, hr * 1.95, hr * 0.2, k.hat_mat, 0.3);
                b[14].what = BONE_BRIM;
                b[15] = bell(crown, crown + up * 0.3, hr * 1.0, hr * 0.95, 1.0, k.hat_mat, 0.1);
                b[15].what = BONE_CROWN;
            }
            case HAT_BONNET: {
                // A frill round the face, and the gathered crown behind it.
                b[14] = blob(crown - face * hr * 0.12, hr * 1.3, hr * 0.2, k.hat_mat, 0.5);
                b[15] = blob(crown - face * hr * 0.3 + up * 0.2, hr * 0.98, hr * 0.62, k.hat_mat, 0.0);
            }
            case HAT_TALL: {
                b[14] = blob(crown, hr * 1.4, hr * 0.16, k.hat_mat, 0.5);
                b[15] = bell(crown, crown + up * 0.85, hr * 0.92, hr * 0.8, 1.0, k.hat_mat, 0.1);
                b[15].what = BONE_PLAIN;
            }
            case HAT_SCARF: {
                b[14] = taper(head - face * hr * 0.16 + up * 0.2, head - face * hr * 0.7 - up * 0.35, hr * 1.02, hr * 0.62, 1.0, k.hat_mat, 0.0);
                b[14].what = BONE_SCARF;
            }
            case HAT_CAP: {
                // Soft, and pulled to one side.
                b[14] = taper(crown + vec3<f32>(0.0, hr * 0.08, 0.0), crown - face * hr * 0.3 + vec3<f32>(0.0, hr * 0.2, rest * hr * 0.4), hr * 0.98, hr * 0.7, 1.0, k.hat_mat, 0.1);
            }
            default: {}
        }
    }

    // Arms, and what they carry.
    if tall > 8.0 {
        let stance = citizen_rnd(id, 19u);
        for (var s = 0u; s < 2u; s++) {
            let side = select(-1.0, 1.0, s == 0u);
            let half = 0.074 * broad + 0.03;
            let at = neck - spine * 0.05 + side * vec3<f32>(half * sin(twist), tilt, half * cos(twist));
            // x: the upper arm forward, y: the elbow bent, z: how far the elbow stands off, w: how
            // far the hand comes back in.
            let ph = turn + f32(s) * 3.14159265 - 0.25;
            let fore = -sin(ph);
            var going = vec4<f32>(fore * 0.48 * swagger + 0.02, 0.32 + 0.3 * max(fore, 0.0) * swagger, 0.03, 0.02 + 0.03 * max(fore, 0.0));
            var standing = vec4<f32>(0.03 + 0.03 * sin(t * 0.8 + own + side), 0.26 + 0.05 * breath, 0.034, 0.01);
            if stance < 0.3 && side != rest {
                standing = vec4<f32>(-0.35, 0.95, 0.1, 0.085); // a hand on the hip
            } else if stance > 0.72 {
                standing = vec4<f32>(0.15, select(1.15, 1.6, stance > 0.86) + 0.03 * breath, 0.03, 0.1); // clasped, or folded
            }
            // Talking with their hands, one and then the other.
            let say = smoothstep(0.0, 0.7, sin(t * 0.8 + own + f32(s) * 2.2)) * talk;
            standing = mix(standing, vec4<f32>(0.32 + 0.12 * sin(t * 2.3 + own), 1.35 + 0.35 * sin(t * 4.3 + own), 0.05, 0.0), say);
            var carrying = vec4<f32>(-1.0);
            if load == LOAD_BASKET || load == LOAD_WOOD {
                carrying = vec4<f32>(0.2, 1.25, 0.03, 0.045);
            } else if s == 0u {
                if load == LOAD_SACK || load == LOAD_HOE {
                    carrying = vec4<f32>(0.35, 2.3, 0.03, 0.03);
                } else if load == LOAD_STAFF {
                    carrying = vec4<f32>(0.5 + 0.2 * sin(turn) * walk, 0.8, 0.03, 0.008);
                } else if load == LOAD_BUCKET || load == LOAD_CASE {
                    carrying = vec4<f32>(going.x * 0.25 * walk, 0.05, 0.03, 0.008);
                }
            }
            if carrying.y > 0.0 {
                going = carrying;
                standing = carrying;
            }
            var working = vec4<f32>(0.4, 0.75, 0.03, 0.045); // hands in the lap
            if act == ACT_HOE {
                working = vec4<f32>(1.3 - 0.75 * swing, 0.45, 0.03, 0.09);
            } else if act == ACT_BUILD {
                // One hand steadies the work, the other knocks.
                working = select(vec4<f32>(1.0, 0.35, 0.03, 0.05), vec4<f32>(1.75 - 0.8 * swing, 1.0 - 0.6 * swing, 0.03, 0.05), s == 0u);
            } else if act == ACT_WARM {
                // Palms to the flames; now and then they rub them together.
                let rub = smoothstep(0.55, 0.85, sin(t * 0.55 + own));
                working = vec4<f32>(0.75 + 0.05 * sin(t * 0.9 + own + side), 0.62, 0.02, 0.0);
                working = mix(working, vec4<f32>(0.5 + 0.07 * side * sin(t * 11.0), 1.0, 0.03, 0.095), rub);
                if load == LOAD_WOOD {
                    working = vec4<f32>(0.7, 0.8, 0.03, 0.03);
                }
            } else if act == ACT_DRAW {
                working = vec4<f32>(0.7 + 0.5 * select(haul, 1.0 - haul, s == 0u), 0.5, 0.03, 0.07);
            }
            let arm = going * walk + standing * still + working * busy;
            let a = arm.x;
            let fold = arm.y;
            let out = arm.z;
            let in_ = arm.w;
            let elbow = at + vec3<f32>(sin(a) * 0.15, -cos(a) * 0.15, side * out);
            let hand = elbow + vec3<f32>(sin(a + fold) * 0.135, -cos(a + fold) * 0.135, -side * in_);
            // One arm in three bones, or in one from afar.
            let i = 16u + s * 3u;
            if near {
                b[i] = taper(at, elbow, 0.04, 0.032, 1.0, k.sleeve, cloth * 0.5 + 0.1);
                b[i + 1u] = taper(elbow, hand, select(0.032, 0.027, k.rolled), 0.021, 1.0, select(k.sleeve, k.skin, k.rolled), select(cloth * 0.5, 0.1, k.rolled));
                b[i + 1u].what = BONE_FOREARM;
                let reach = normalize(hand - elbow);
                b[i + 2u] = taper(hand, hand + reach * 0.026, 0.024, 0.02, 1.0, k.skin, 0.25);
            } else {
                b[i] = taper(at, hand, 0.038, 0.028, 1.0, k.sleeve, cloth * 0.5 + 0.1);
            }
            if s == 0u {
                let carried = select(load, LOAD_HOE, act == ACT_HOE);
                b[22] = citizen_load(carried, act, hand, neck, swing);
                b[22].what = BONE_LOAD;
                if near {
                    b[23] = citizen_load_more(carried, act, hand, neck, swing);
                }
            }
        }
    }
    // Homespun, not bleached: white cloth would be the brightest thing in the village.
    for (var i = 0u; i < CITIZEN_BONES; i++) {
        b[i].tone -= select(0.0, 0.55, b[i].mat == MAT_LINEN);
    }
    return b;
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
        case LOAD_WOOD: { return rod(vec3<f32>(hand.x + 0.02, hand.y + 0.035, -0.17), vec3<f32>(hand.x + 0.02, hand.y + 0.035, 0.17), 0.042, MAT_BARK, 1.0); }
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

// The second part of a load: a blade, a haft, a flap.
fn citizen_load_more(load: u32, act: u32, hand: vec3<f32>, neck: vec3<f32>, swing: f32) -> Bone {
    if act == ACT_BUILD {
        return rod(hand, hand + mix(vec3<f32>(-0.02, 0.1, 0.0), vec3<f32>(0.1, 0.02, 0.0), swing), 0.013, MAT_BARK, 0.6);
    }
    switch load {
        case LOAD_BUCKET: { return rod(hand - vec3<f32>(0.0, 0.07, 0.0), hand - vec3<f32>(0.0, 0.066, 0.0), 0.056, MAT_WOAD, 0.6); }
        case LOAD_BASKET: { return blob(vec3<f32>(hand.x + 0.03, hand.y + 0.05, 0.0), 0.09, 0.045, MAT_MADDER, 0.4); }
        case LOAD_PACK: { return rod(neck + vec3<f32>(-0.14, 0.055, -0.1), neck + vec3<f32>(-0.14, 0.055, 0.1), 0.045, MAT_WOAD, 0.2); }
        case LOAD_HOE: {
            if act == ACT_HOE {
                let tip = mix(vec3<f32>(0.42, 0.95, 0.0), vec3<f32>(0.5, 0.03, 0.0), swing);
                return rod(tip, tip - vec3<f32>(0.06, 0.0, 0.0), 0.024, MAT_IRON, 1.0);
            }
            let tip = neck + vec3<f32>(-0.42, 0.2, 0.11);
            return rod(tip, tip - vec3<f32>(0.0, 0.06, 0.0), 0.024, MAT_IRON, 1.0);
        }
        default: {}
    }
    var none: Bone;
    return none;
}

// The way a hit faces the light, world frame. People are lit in two flat tones, sunlit and
// turned away, each a small step from what the ground gets: rounded shading in five or six made
// them glossy pegs stood on a painting.
const PERSON_LIT: f32 = 0.2;    // how far (radians) from level towards the sun
const PERSON_SHADED: f32 = 0.5; // and away from it
fn citizen_facing(n: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    let to_sun = normalize(sun.xz + vec2<f32>(1e-5, 0.0));
    let turned = select(-PERSON_SHADED, PERSON_LIT, dot(n.xz, to_sun) + max(n.y - 0.5, 0.0) > -0.05);
    return vec3<f32>(to_sun.x * sin(turned), cos(turned), to_sun.y * sin(turned));
}

// Dabs under this (heights) show what only a close look does.
const FINE_DAB: f32 = 0.024;

// A face from close by. `across` and `up` are from its middle, in head radii.
fn citizen_face(k: CitizenLook, across: f32, up: f32, id: u32, dress: u32, dab: f32, shaded: f32) -> Paint {
    let px = dab / (HEAD_R * 0.92); // a dab
    let a = abs(across);
    // They blink, each in their own time.
    let blink = fract(u.focus.w * (0.16 + 0.1 * citizen_rnd(id, 30u)) + citizen_rnd(id, 31u)) < 0.03;
    if abs(up - 0.2) < max(0.13, px * 0.6) && abs(a - 0.4) < 0.22 {
        if blink {
            return Paint(k.skin, -1.0, shaded);
        }
        // The white shows on the outside of each eye.
        if a > 0.46 {
            return Paint(MAT_LINEN, 0.6, shaded);
        }
        return Paint(MAT_IRON, -1.5, 0.0);
    }
    if abs(up - 0.52) < px * 0.5 && abs(a - 0.42) < 0.24 {
        return Paint(k.hair, -0.4, shaded);
    }
    let man = !k.skirt && dress != DRESS_CHILD;
    if man && citizen_rnd(id, 32u) < 0.35 && abs(up + 0.27) < px * 0.55 && a < 0.42 {
        return Paint(k.hair, 0.0, shaded);
    }
    if abs(up + 0.5) < px * 0.5 && a < 0.24 {
        return Paint(select(MAT_MADDER, k.skin, man), select(-0.6, -1.3, man), shaded);
    }
    // Colour in the cheeks.
    let ruddy = k.skin == MAT_FAIR && abs(up + 0.12) < 0.16 && abs(a - 0.58) < 0.14;
    return Paint(k.skin, select(0.2, -0.45, ruddy), shaded);
}

// Seams, cuffs, buttons, weave and patches. `o` is the hit as it is painted from further off.
fn citizen_stitching(o: Paint, bone: Bone, q: vec3<f32>, n: vec3<f32>, k: CitizenLook, id: u32, dress: u32, dab: f32) -> Paint {
    var p = o;
    let d = q - bone.c;
    let along = dot(d, bone.axis) / bone.ry; // -1 to 1
    let round = atan2(n.z, n.x);
    switch bone.what {
        case BONE_FOREARM: {
            if k.rolled && along < -0.62 {
                return Paint(k.sleeve, 0.3 - select(0.0, 0.55, k.sleeve == MAT_LINEN), o.ao);
            }
            p.tone += select(0.0, 0.6, !k.rolled && along > 0.7);
        }
        case BONE_BRIM: {
            // Plaited round and round.
            p.tone += select(-0.25, 0.3, fract(length(d.xz) / max(0.03, dab * 2.0)) < 0.5);
        }
        case BONE_CROWN: {
            if along < 0.1 {
                var bands = array<u32, 4>(MAT_MADDER, MAT_WOAD, MAT_BARK, MAT_LINEN);
                return Paint(bands[u32(citizen_rnd(id, 33u) * 3.999)], -0.2, o.ao);
            }
        }
        case BONE_SCARF: {
            // Spotted, or with a border.
            let spot = fract(vec2<f32>(round * 1.6, d.y / 0.045)) - 0.5;
            if citizen_rnd(id, 34u) < 0.6 && max(abs(spot.x), abs(spot.y)) < 0.22 {
                return Paint(select(MAT_LINEN, MAT_MADDER, k.hat_mat == MAT_LINEN), 0.0, o.ao);
            }
        }
        case BONE_LOAD: {
            if bone.mat == MAT_WELD {
                // Wicker.
                let over = fract(d.y / 0.04) < 0.5;
                p.tone += select(-0.5, 0.3, (fract(round * 2.2) < 0.5) == over);
            }
        }
        case BONE_SHIN: {
            // The turned-down top of a boot.
            let top = select(0.05, 0.62, bone.ry > 0.15);
            p.tone += select(0.0, 0.8, !k.skirt && along > top && along < top + 0.14);
        }
        case BONE_SKIRT: {
            let y = 0.565 + q.y - (bone.c.y + bone.ry * bone.axis.y);
            if o.mat == k.apron && k.apron != 0u {
                p.tone += select(0.0, -0.7, abs(q.z) < 0.045 && abs(y - 0.43) < dab * 0.5); // its pocket
                return p;
            }
            if k.skirt && citizen_rnd(id, 35u) < 0.55 && along < -0.78 && along > -0.88 {
                return Paint(select(MAT_WELD, MAT_LINEN, citizen_rnd(id, 36u) < 0.5), -0.5, o.ao);
            }
            // Mended, once, with whatever there was.
            let at = vec2<f32>(citizen_rnd(id, 37u) * 2.4 - 1.2, 0.5 - 0.7 * citizen_rnd(id, 38u));
            if dress != DRESS_TRAVEL && dress != DRESS_RAILWAY && citizen_rnd(id, 39u) < 0.5 && abs(round - at.x) < 0.27 && abs(along - at.y) * bone.ry < 0.026 {
                return Paint(select(MAT_RUSSET, MAT_LITTER, o.mat == MAT_RUSSET), 0.3, o.ao);
            }
        }
        case BONE_BODY: {
            if n.x < 0.4 || o.mat != k.top || abs(bone.axis.z) > 0.7 {
                return p;
            }
            if dress == DRESS_VILLAGE && !k.skirt && citizen_rnd(id, 40u) < 0.4 {
                p.tone += select(0.0, -1.0, abs(abs(q.z) - 0.042) < max(0.008, dab * 0.5)); // braces
            } else if abs(q.z) < dab * 0.5 {
                // Buttoned, or laced.
                if fract(along * bone.ry / max(0.036, dab * 2.0)) < 0.5 {
                    return Paint(select(MAT_BARK, MAT_LINEN, k.skirt), 0.2, o.ao);
                }
            }
        }
        default: {}
    }
    return p;
}

fn citizen_buckle(q: vec3<f32>, n: vec3<f32>, dab: f32) -> bool {
    return n.x > 0.5 && abs(q.z) < max(0.013, dab);
}

// The skin of a hit: `n` in the figure's frame, `dab` the height of a dab in figure heights.
fn citizen_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dress: u32, dab: f32) -> Paint {
    if dress == DRESS_WAGON {
        return wain_paint(bone, q, n, id, dab);
    }
    if dress >= DRESS_WOLF {
        return wolf_paint(bone, q, n, id, dress, dab);
    }
    if dress >= DRESS_COW {
        return cow_paint(bone, q, n, id, dress, dab);
    }
    if dress >= DRESS_SHEEP {
        return sheep_paint(bone, q, n, id, dress, dab);
    }
    if dress >= DRESS_CAT {
        return cat_paint(bone, q, n, id, dress, dab);
    }
    let k = citizen_look(id, dress);
    let o = citizen_cloth(bone, q, n, k, id, dress, dab);
    if dab < FINE_DAB {
        return citizen_stitching(o, bone, q, n, k, id, dress, dab);
    }
    return o;
}

fn citizen_cloth(bone: Bone, q: vec3<f32>, n: vec3<f32>, k: CitizenLook, id: u32, dress: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    if bone.what == BONE_HEAD {
        // The bone runs from the back of the skull to the chin, so ahead is where it leans.
        let face = normalize(vec3<f32>(bone.axis.x, 0.0, bone.axis.z));
        let ahead = dot(n, face);
        let across = dot(n, vec3<f32>(-face.z, 0.0, face.x));
        let up = (q.y - bone.c.y) / bone.r; // from the middle of the face
        // Hair over the top and back, with a parting at the temples.
        if up > 0.72 || ahead < 0.05 - 0.45 * up || (abs(across) > 0.8 && up > -0.15) {
            return Paint(k.hair, 0.15 + 0.35 * f32(up > 1.0), 0.0);
        }
        if dab < 0.034 && dab >= FINE_DAB && ahead > 0.35 && abs(abs(across) - 0.42) < 0.18 && abs(up - 0.24) < max(0.14, dab * 6.0) {
            return Paint(MAT_BARK, -0.9, 0.0);
        }
        // A brim shades the brow.
        let brim = k.hat == HAT_STRAW || k.hat == HAT_TALL || k.hat == HAT_PEAK || k.hat == HAT_HOOD;
        o.ao = select(0.0, 0.3, brim && up > 0.05);
        if dab < FINE_DAB && ahead > 0.1 {
            return citizen_face(k, across, up, id, dress, dab, o.ao);
        }
        return o;
    }
    if bone.what == BONE_NECK {
        o.ao = 0.35;
        return o;
    }
    if bone.what == BONE_SHIN {
        // Boots to the calf.
        let down = dot(q - bone.c, bone.axis) / bone.ry;
        if !k.skirt && down > select(0.05, 0.62, bone.ry > 0.15) {
            return Paint(k.boots, -0.1, 0.0);
        }
        return o;
    }
    if bone.what == BONE_CLOAK {
        if dab < 0.06 {
            o.tone += select(0.0, -0.4, sin(atan2(n.z, n.x) * 9.0 + f32(id & 7u)) > 0.5);
        }
        return o;
    }
    if bone.what == BONE_SKIRT || bone.what == BONE_BODY {
        // How high up the body this is, as if it stood: the figure may be sitting or bent.
        var y = 0.565 + q.y - (bone.c.y + bone.ry * bone.axis.y);
        if bone.what == BONE_BODY {
            y = select(0.635 + dot(q - bone.c, bone.axis), 0.764 + q.y - bone.c.y, abs(bone.axis.z) > 0.7);
        }
        // An apron: a bib for a trade, from the waist down for the house.
        if k.apron != 0u && n.x > select(0.55, 0.72, bone.what == BONE_BODY) && abs(q.z) < 0.075 && y < select(0.57, 0.72, k.apron == MAT_LITTER || !k.skirt) {
            return Paint(k.apron, -0.3, 0.0);
        }
        // Where the waistcoat or coat opens over the shirt.
        if dab < 0.05 && bone.what == BONE_BODY && k.sleeve != k.top && n.x > 0.5 && abs(q.z) < 0.014 + max(y - 0.68, 0.0) * 0.35 {
            return Paint(k.sleeve, 0.2, 0.0);
        }
        if dress == DRESS_RAILWAY && dab < 0.06 && n.x > 0.5 && abs(q.z) < max(0.012, dab * 0.5) && fract(y * 14.0) < 0.5 {
            return Paint(MAT_WELD, 0.8, 0.0); // brass buttons
        }
        if dress == DRESS_TRAVEL && !k.skirt && dab < 0.05 && bone.what == BONE_BODY && n.x > 0.5 && abs(q.z) < max(y - 0.68, 0.0) * 0.5 {
            return Paint(MAT_LINEN, 0.3, 0.0); // a shirt front
        }
        if dab < 0.07 && !k.cloak && abs(y - 0.565) < max(0.014, dab * 0.5) && dress != DRESS_TRAVEL {
            if dab < FINE_DAB && !k.skirt && citizen_buckle(q, n, dab) {
                return Paint(MAT_WELD, 0.6, 0.0);
            }
            return Paint(select(MAT_BARK, MAT_RUSSET, k.top == MAT_BARK), select(-0.2, 0.3, k.skirt), 0.0); // a belt or a sash
        }
        if bone.what == BONE_SKIRT {
            // Folds, once they span dabs, and a darker hem.
            if dab < 0.05 {
                o.tone += select(0.0, -0.45, sin(atan2(n.z, n.x) * 8.0 + f32(id & 7u)) > 0.45);
            }
            o.ao = 0.14 * (1.0 - smoothstep(0.08, 0.4, y));
        } else {
            // Under the arms.
            o.ao = 0.2 * smoothstep(0.75, 0.95, abs(n.z));
        }
    }
    return o;
}

const BUST_R: f32 = 0.1; // larger than life, to be seen at all

// Somebody seen through a window: `p` from the middle of their face, in heights (x across, y
// up). A material of 0 is nobody there.
fn citizen_bust(p: vec2<f32>, id: u32, dress: u32) -> Paint {
    let k = citizen_look(id, dress);
    if k.hat != HAT_NONE && p.y > BUST_R * 0.55 && p.y < BUST_R * 1.5 && abs(p.x) < BUST_R * 1.05 {
        return Paint(k.hat_mat, 0.3, 0.1);
    }
    if length(p * vec2<f32>(1.0, 0.9)) < HEAD_R {
        return Paint(select(k.skin, k.hair, p.y > BUST_R * 0.5), 0.2, 0.1);
    }
    if p.y < -BUST_R && abs(p.x) < 0.14 * k.stout {
        return Paint(k.top, k.tone, 0.15);
    }
    return Paint(0u, 0.0, 0.0);
}
