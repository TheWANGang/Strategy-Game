// ART DIRECTION: cattle (see art/README.md). Prepended to the forest shader after citizens.wgsl,
// whose solids they are made of: to the engine one is one more citizen, in `DRESS_COW`,
// `DRESS_BULL` or `DRESS_CALF`. Where they graze is citizens_flock.rs.
//
// Where a sheep is a cloud, a cow is a table: a long straight back, hips that stick out, flat deep
// sides, and a heavy head hung low in front. That outline has to carry it, so the barrel is two
// limbs one over the other and not one round one. At the closest zoom one is some fifty dabs
// long, in a normal view of a village eight, and then its hide is all there is to see: large
// plain patches, never speckle.
//
// Frame as a person's: x ahead, y up, z to the left. One unit is `COW_M` in citizens.rs, about
// the length of a cow from tail to brow.

// The two lowest bits of the id, so that a herd is of a piece (`beast_id` in citizens_flock.rs).
const CATTLE_RED: u32 = 0u;      // red, with white face, belly and socks
const CATTLE_PIED: u32 = 1u;     // black and white in patches
const CATTLE_HIGHLAND: u32 = 2u; // shaggy and tawny, with wide horns
const CATTLE_PARK: u32 = 3u;     // white, with black ears, nose and feet

const BONE_HIDE: u32 = 17u;
const BONE_COW_HEAD: u32 = 18u;
const BONE_COW_LEG: u32 = 19u;
const BONE_COW_NECK: u32 = 20u;
const BONE_BELLY: u32 = 21u; // the lower barrel, the only one whose underside is seen

fn cow_hide(id: u32) -> Paint {
    let own = citizen_rnd(id, 3u);
    let shade = (citizen_rnd(id, 4u) - 0.5) * 0.5;
    switch id & 3u {
        case CATTLE_RED: { return Paint(MAT_CHESTNUT, -0.2 + shade, 0.0); }
        case CATTLE_PIED: { return Paint(MAT_IRON, 0.1 + shade * 0.5, 0.0); }
        case CATTLE_HIGHLAND: {
            // Mostly tawny; some dun, some black.
            if own < 0.62 {
                return Paint(MAT_LITTER, 0.3 + shade, 0.0);
            }
            return Paint(select(MAT_IRON, MAT_THATCH, own < 0.86), select(0.0, 0.2, own < 0.86), 0.0);
        }
        default: { return Paint(MAT_LINEN, -0.45 + shade * 0.6, 0.0); }
    }
}

fn hide(a: vec3<f32>, b: vec3<f32>, ra: f32, rb: f32, p: Paint, what: u32) -> Bone {
    var o = taper(a, b, ra, rb, 1.0, p.mat, p.tone);
    o.what = what;
    return o;
}

fn cow_figure(id: u32, act: u32, dress: u32, stride: f32, pace: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    var b: array<Bone, CITIZEN_BONES>;
    let own = citizen_rnd(id, 11u) * 100.0;
    let fur = cow_hide(id);
    let breed = id & 3u;
    let calf = dress == DRESS_CALF;
    let bull = dress == DRESS_BULL;
    let shaggy = breed == CATTLE_HIGHLAND;
    let turn = stride * 6.2831853;
    let walk = select(0.0, pace, act == ACT_WALK || act == ACT_FRISK);
    let frisk = select(0.0, pace * gambol(id, stride), act == ACT_FRISK);
    let graze = select(0.0, pace, act == ACT_GRAZE);
    let rest = select(0.0, pace, act == ACT_NAP);

    // A calf is narrow and all leg; a bull is heavy in front.
    let girth = select(1.0, 0.74, calf) * select(1.0, 1.1, bull) * (0.96 + 0.08 * citizen_rnd(id, 7u));
    let front = select(1.0, 1.2, bull);
    let breath = 1.0 + 0.015 * sin(t * 1.1 + own);
    let bound = frisk * pow(max(sin(turn), 0.0), 1.5);
    // Lying, the belly is on the ground.
    let lift = -0.225 * rest + 0.006 * cos(turn * 2.0) * walk + 0.09 * bound;
    let kick = 0.07 * frisk * cos(turn);
    let hips = vec3<f32>(-0.25, 0.5 + lift + kick, 0.0);
    let withers = vec3<f32>(0.19, 0.505 + lift - kick, 0.0);
    let r = 0.119 * girth;

    // The straight back, the deep belly slung beneath it, and the shoulder.
    b[0] = hide(hips, withers, r, r * front, fur, BONE_HIDE);
    let deep = select(0.115, 0.085, calf) + select(0.0, 0.03, shaggy && !calf);
    b[1] = hide(hips + vec3<f32>(0.05, -deep * 0.85, 0.0), withers + vec3<f32>(-0.03, -deep * 1.1, 0.0), r * 1.06 * breath, r * 1.1 * front * breath, fur, BONE_BELLY);
    if tall > 9.0 {
        // Hip bones: what makes the back end square.
        let wide = 0.068 * girth;
        b[2] = hide(hips + vec3<f32>(-0.015, 0.045, -wide), hips + vec3<f32>(-0.015, 0.045, wide), 0.052 * girth, 0.052 * girth, fur, BONE_HIDE);
        b[3] = hide(withers + vec3<f32>(0.01, 0.01, 0.0), withers + vec3<f32>(0.03, -deep * 1.2, 0.0), r * 1.08 * front, r * 1.02 * front, fur, BONE_HIDE);
    }

    // The head hangs a little below the back when it stands, and swings down to graze.
    let alert = smoothstep(0.78, 0.86, sin(t * 0.23 + own)) * graze;
    let down = graze * (1.0 - alert);
    let look = 0.7 * clamp(2.0 * sin(t * 0.29 + own) * sin(t * 0.13 + own * 2.0), -1.0, 1.0) * (1.0 - down) * (1.0 - 0.75 * walk);
    // Tongue round a tuft and a pull, along a slow arc from side to side.
    let pull = 0.012 * sin(t * 3.4 + own) * down;
    let sweep = 0.09 * sin(t * 0.42 + own) * down;
    let up = withers + vec3<f32>(0.2 + 0.014 * sin(turn * 2.0) * walk, 0.075 + 0.012 * cos(turn * 2.0) * walk, 0.05 * look);
    let low = vec3<f32>(0.4, 0.21 + pull, sweep);
    let poll = mix(up, low, down);
    let hr = 0.063 * select(1.0, 1.12, bull) * select(1.0, 1.15, calf) * mix(1.25, 1.0, smoothstep(8.0, 22.0, tall));
    let root = withers + vec3<f32>(0.05, -0.025, 0.0);
    b[4] = hide(root, poll, r * 0.92 * front, hr * 1.02, fur, BONE_COW_NECK);
    let face = normalize(mix(vec3<f32>(cos(look), -0.62, sin(look)), vec3<f32>(0.45, -1.0, 0.0), down));
    let side = normalize(vec3<f32>(-face.z, 0.0, face.x));
    let brow = normalize(cross(side, face)) * select(1.0, -1.0, cross(side, face).y < 0.0);
    // Chewing the cud, jaw going round.
    let chew = side * 0.008 * sin(t * 4.2 + own) * (1.0 - down) * (1.0 - walk);
    let nose = poll + face * select(0.165, 0.13, calf);
    b[5] = hide(poll, nose, hr, hr * 0.74, fur, BONE_COW_HEAD);
    if tall > 12.0 {
        b[6] = blob(nose + face * hr * 0.3 + chew, hr * 0.84, hr * 0.7, select(MAT_FAIR, MAT_IRON, breed == CATTLE_PARK), select(0.1, -0.4, breed == CATTLE_PARK));
    }

    // Legs in two pieces: the knee bends forward, the hock back. They go down one at a time.
    if tall > 5.0 {
        for (var i = 0u; i < 4u; i++) {
            let fore = i < 2u;
            let s = select(-1.0, 1.0, (i & 1u) == 1u);
            let ph = turn + f32(i & 1u) * 3.14159265 - select(0.0, 1.5707963, fore);
            let z = s * 0.08 * girth;
            let top = select(hips + vec3<f32>(0.0, -0.09, z), withers + vec3<f32>(0.01, -0.11, z), fore);
            let going = vec3<f32>(0.13 * sin(ph), 0.055 * max(cos(ph), 0.0), 0.0) * walk * (1.0 - min(frisk, 1.0));
            var hoof = vec3<f32>(top.x + select(-0.015, 0.015, fore), 0.02, z) + going;
            hoof += vec3<f32>(select(-0.13, 0.12, fore), 0.09, 0.0) * bound;
            var knee = mix(top, hoof, 0.52) + vec3<f32>(select(-0.03, 0.012, fore) + 0.25 * going.x * select(0.0, 1.0, fore), 0.0, 0.0);
            knee.x += going.y * select(-0.3, 0.9, fore);
            // Folded beneath it, one side showing.
            hoof = mix(hoof, vec3<f32>(top.x + select(0.12, 0.03, fore), 0.03, z * 2.0), rest);
            knee = mix(knee, vec3<f32>(top.x + select(0.0, 0.12, fore), 0.05, z * 2.0), rest);
            if tall > 14.0 {
                b[7u + i] = hide(top, knee, select(0.076, 0.058, fore) * girth, 0.033, fur, BONE_COW_LEG);
                b[11u + i] = hide(knee, hoof, select(0.028, 0.036, shaggy), select(0.026, 0.034, shaggy), fur, BONE_COW_LEG);
            } else {
                b[7u + i] = hide(top, hoof, 0.045 * girth, 0.027, fur, BONE_COW_LEG);
            }
        }
    }

    if tall > 10.0 {
        var points = fur;
        if breed == CATTLE_PARK {
            points = Paint(MAT_IRON, -0.4, 0.0);
        }
        for (var i = 0u; i < 2u; i++) {
            let s = select(-1.0, 1.0, i == 1u);
            let flick = 0.35 * pow(max(sin(t * 0.8 + own + f32(i) * 2.0), 0.0), 10.0) * sin(t * 14.0);
            let at = poll + side * s * hr * 0.75 - face * hr * 0.1;
            b[15u + i] = taper(at, at + side * s * hr * 1.25 + brow * hr * (flick - 0.25), hr * 0.36, hr * 0.24, 1.0, points.mat, points.tone - 0.3);
            if !calf {
                // Out from the poll, then up: short on most, a yard of them on a Highland.
                let long = select(1.0, 2.0, shaggy) * select(1.0, 0.85, bull);
                let h0 = poll + side * s * hr * 0.5 + brow * hr * 0.6 - face * hr * 0.3;
                let h1 = h0 + (side * s * 1.35 + brow * 0.25) * hr * long;
                let h2 = h1 + (side * s * 0.35 + brow * 1.0 + face * 0.45) * hr * long * 0.8;
                b[17u + i * 2u] = taper(h0, h1, hr * 0.32, hr * 0.27, 1.0, MAT_THATCH, 0.9);
                b[18u + i * 2u] = taper(h1, h2, hr * 0.27, hr * 0.12, 1.0, MAT_THATCH, select(1.4, -1.0, breed == CATTLE_PARK));
            }
        }
        // The tail hangs straight and is flung at flies.
        let fling = pow(max(sin(t * 0.7 + own), 0.0), 5.0) * sin(t * 5.5);
        let dock = hips + vec3<f32>(-r * 0.92, r * 0.55, 0.0);
        let tuft = mix(vec3<f32>(dock.x - 0.02 + 0.05 * abs(fling), dock.y - 0.27 + 0.1 * abs(fling), 0.02 * sin(turn) * walk + 0.16 * fling),
            vec3<f32>(dock.x - 0.02, 0.04, 0.12), rest);
        b[21] = taper(dock, tuft, 0.021, 0.014, 1.0, fur.mat, fur.tone - 0.2);
        b[22] = taper(tuft, tuft - vec3<f32>(0.004, 0.05 * (1.0 - rest), -0.05 * rest), 0.022, 0.028, 1.0, select(fur.mat, MAT_LINEN, breed < CATTLE_HIGHLAND), select(fur.tone - 0.8, -0.8, breed < CATTLE_HIGHLAND));
    }
    if shaggy && tall > 9.0 {
        // The fringe over its eyes.
        b[23] = taper(poll + brow * hr * 0.55 - face * hr * 0.3, poll + face * hr * 1.3 + brow * hr * 0.55, hr * 0.8, hr * 0.42, 1.0, fur.mat, fur.tone + 0.5);
    } else if bull {
        // The crest of the neck.
        b[23] = hide(withers + vec3<f32>(0.03, 0.05, 0.0), mix(root, poll, 0.65) + vec3<f32>(0.0, 0.035, 0.0), r * 0.85, hr, fur, BONE_COW_NECK);
    }
    if dress == DRESS_COW && tall > 16.0 && !shaggy {
        b[24] = blob(hips + vec3<f32>(0.05, -0.235, 0.0) + vec3<f32>(0.0, 0.05, 0.0) * rest, 0.062, 0.05, MAT_FAIR, 0.3);
    }
    return b;
}

// Whether the hide is white here: `q` in the beast's frame. Patches are the size of its shoulder.
fn cow_white(q: vec3<f32>, id: u32) -> bool {
    let a = citizen_rnd(id, 8u) * 6.2831853;
    let c = citizen_rnd(id, 9u) * 6.2831853;
    let side = select(0.0, 1.9, q.z > 0.0); // the two sides differ
    let f = sin(q.x * 11.0 + a + side) + 0.8 * sin(q.y * 13.0 + c - side) + 0.6 * sin((q.x - q.y) * 17.0 + a * 2.0 + c);
    return f > 0.35 - 0.5 * citizen_rnd(id, 10u);
}

fn cow_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dress: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    let breed = id & 3u;
    let white = Paint(MAT_LINEN, -0.5, 0.0);
    let along = dot(q - bone.c, bone.axis) / max(bone.ry, 1e-3);
    if bone.what == BONE_PLAIN {
        return o;
    }
    if bone.what == BONE_COW_LEG {
        if q.y < max(0.035, dab * 0.8) {
            return Paint(MAT_IRON, -0.8, 0.0); // hooves
        }
        if (breed == CATTLE_RED && q.y < 0.15) || (breed == CATTLE_PIED && q.y < 0.26) {
            o = white;
        } else if breed == CATTLE_PARK && q.y < 0.1 {
            return Paint(MAT_IRON, -0.2, 0.0);
        }
        o.tone -= 0.25;
        return o;
    }
    if bone.what == BONE_COW_HEAD {
        let across = dot(n, normalize(vec3<f32>(-bone.axis.z, 0.0, bone.axis.x)));
        let blaze = breed == CATTLE_PIED && abs(across) < 0.4 && n.y > 0.0;
        if dab < 0.035 && abs(along + 0.45) < 0.24 && abs(across) > 0.62 && n.y > -0.1 {
            return Paint(MAT_IRON, -1.0, 0.0); // the eye
        }
        if breed == CATTLE_RED || blaze {
            o = white;
        }
        o.tone += select(0.0, 0.3, n.y > 0.5) - select(0.0, 0.6, n.y < -0.3);
        return o;
    }
    if breed == CATTLE_PIED && cow_white(q, id) {
        o = white;
    } else if breed == CATTLE_RED {
        // White beneath, and up the throat to the face.
        if (bone.what == BONE_BELLY && n.y < -0.3) || (bone.what == BONE_COW_NECK && (n.y < -0.35 || along > 0.7)) {
            o = white;
        }
    } else if breed == CATTLE_HIGHLAND && dab < 0.06 {
        // Hair hangs in hanks, longer towards the belly.
        // (Parted along the back, so there are none on top.)
        let hank = fract((q.x + 0.022 * sin(q.y * 23.0 + q.x * 31.0)) * 10.0 + citizen_rnd(id, 12u));
        o.tone += select(0.0, -0.8, hank < 0.3 && n.y < 0.62);
    }
    // Lit along the back, dull below: two steps, as wool is, so that it stands as a solid.
    o.tone += select(0.0, 0.4, n.y > 0.7) - select(0.0, 0.7, n.y < -0.25 && bone.what != BONE_HIDE);
    o.ao = 0.25 * smoothstep(0.0, -0.8, n.y);
    return o;
}
