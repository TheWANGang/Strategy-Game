// ART DIRECTION: wolves (see art/README.md). Prepended to the forest shader after citizens.wgsl,
// whose solids they are made of: to the engine a wolf is one more citizen, in `DRESS_WOLF` or
// `DRESS_ALPHA`. Where a pack goes and what it is about is citizens_wolves.rs.
//
// An enemy, so it has to be told from a sheep, a cat or a dog at a glance and from afar. What does it:
// the outline. High in the shoulder and low behind, deep in the chest and tucked up at the
// loin, on long legs; a heavy ruff, and a wedge of a head carried level with the back, not
// above it. Dark along the top and pale beneath, the other way about from a sheep. The leader is
// the biggest and near black, hoar-frosted about the neck: the one to watch.
//
// What a pack is about to do also shows in the outline: heads level and tails low on the trail,
// flat to the ground when stalking, long and stretched at the run, hunched with hackles up and
// teeth bare at bay, muzzle to the sky to howl.
//
// Frame as a person's: x ahead, y up, z to the left. One unit is `WOLF_M` in citizens.rs, about
// a wolf's length from nose to rump.

const COAT_TIMBER: u32 = 0u; // grey, dark saddle
const COAT_TAWNY: u32 = 1u;
const COAT_PALE: u32 = 2u;
const COAT_DARK: u32 = 3u;
const COAT_ALPHA: u32 = 4u;

const BONE_WOLF: u32 = 17u;
const BONE_WOLF_TRUNK: u32 = 18u;
const BONE_WOLF_SKULL: u32 = 19u;
const BONE_WOLF_MUZZLE: u32 = 20u;
const BONE_WOLF_JAW: u32 = 21u;
const BONE_WOLF_FOOT: u32 = 22u;
const BONE_WOLF_TAIL: u32 = 23u;
const BONE_WOLF_RUFF: u32 = 24u;

struct WolfCoat {
    flank: Paint,
    back: Paint,  // saddle, tail tip, ears
    under: Paint, // belly, cheeks, inside of the legs
    ruff: Paint,
}

fn wolf_coat(id: u32, dress: u32) -> WolfCoat {
    let shade = (citizen_rnd(id, 4u) - 0.5) * 0.4;
    let pick = citizen_rnd(id, 3u);
    var coat = COAT_TIMBER;
    if dress == DRESS_ALPHA {
        coat = COAT_ALPHA;
    } else if pick > 0.88 {
        coat = COAT_PALE;
    } else if pick > 0.74 {
        coat = COAT_DARK;
    } else if pick > 0.6 {
        coat = COAT_TAWNY;
    }
    switch coat {
        case COAT_TAWNY: {
            return WolfCoat(Paint(MAT_THATCH, -0.8 + shade, 0.0), Paint(MAT_BARK, -0.5, 0.0), Paint(MAT_THATCH, 0.9, 0.0), Paint(MAT_THATCH, -0.1 + shade, 0.0));
        }
        case COAT_PALE: {
            return WolfCoat(Paint(MAT_BIRCHBARK, -0.5 + shade, 0.0), Paint(MAT_STEEL, -0.9, 0.0), Paint(MAT_LINEN, 0.0, 0.0), Paint(MAT_BIRCHBARK, -0.1 + shade, 0.0));
        }
        case COAT_DARK: {
            return WolfCoat(Paint(MAT_IRON, 0.7 + shade, 0.0), Paint(MAT_IRON, -0.6, 0.0), Paint(MAT_THATCH, -0.7, 0.0), Paint(MAT_IRON, 1.1 + shade, 0.0));
        }
        case COAT_ALPHA: {
            return WolfCoat(Paint(MAT_IRON, 0.0, 0.0), Paint(MAT_IRON, -1.0, 0.0), Paint(MAT_STEEL, -0.7, 0.0), Paint(MAT_STEEL, -0.3, 0.0));
        }
        default: {
            return WolfCoat(Paint(MAT_STEEL, -0.9 + shade, 0.0), Paint(MAT_IRON, 0.0, 0.0), Paint(MAT_STEEL, 0.6, 0.0), Paint(MAT_STEEL, -0.2 + shade, 0.0));
        }
    }
}

// Where the joints are.
struct WolfPose {
    rump: vec3<f32>,
    chest: vec3<f32>,
    head: vec3<f32>,
    face: vec3<f32>, // the way the muzzle points
    fore: vec3<f32>, // a fore paw, from below the shoulder
    hind: vec3<f32>,
    splay: f32,      // paws apart
    tail: vec3<f32>, // to its tip
    jaw: f32,        // how far it opens
    ears: f32,       // 1: pricked, 0: flat back
}

fn wolf_pose(act: u32) -> WolfPose {
    switch act {
        case ACT_NAP: { // down, head on its paws
            return WolfPose(vec3<f32>(-0.26, 0.15, 0.0), vec3<f32>(0.14, 0.17, 0.0), vec3<f32>(0.36, 0.13, 0.05), vec3<f32>(0.95, -0.12, 0.25),
                vec3<f32>(0.24, 0.0, 0.0), vec3<f32>(0.14, 0.0, 0.0), 1.35, vec3<f32>(-0.2, -0.08, 0.26), 0.0, 0.6);
        }
        case ACT_SIT: {
            return WolfPose(vec3<f32>(-0.2, 0.17, 0.0), vec3<f32>(0.08, 0.47, 0.0), vec3<f32>(0.24, 0.72, 0.0), vec3<f32>(0.97, -0.2, 0.0),
                vec3<f32>(0.05, 0.0, 0.0), vec3<f32>(0.18, 0.0, 0.0), 1.1, vec3<f32>(-0.3, -0.12, 0.12), 0.0, 1.0);
        }
        case ACT_HOWL: { // braced, throat to the sky
            return WolfPose(vec3<f32>(-0.27, 0.47, 0.0), vec3<f32>(0.14, 0.54, 0.0), vec3<f32>(0.3, 0.82, 0.0), vec3<f32>(0.42, 0.9, 0.0),
                vec3<f32>(0.03, 0.0, 0.0), vec3<f32>(-0.05, 0.0, 0.0), 1.1, vec3<f32>(-0.13, -0.3, 0.0), 0.75, 0.1);
        }
        case ACT_HUNT: { // stalking: belly low, shoulders above the back, head out in front
            return WolfPose(vec3<f32>(-0.29, 0.36, 0.0), vec3<f32>(0.15, 0.36, 0.0), vec3<f32>(0.43, 0.39, 0.0), vec3<f32>(0.99, -0.12, 0.0),
                vec3<f32>(0.02, 0.0, 0.0), vec3<f32>(-0.02, 0.0, 0.0), 1.15, vec3<f32>(-0.27, -0.12, 0.0), 0.0, 0.35);
        }
        case ACT_RUN: {
            return WolfPose(vec3<f32>(-0.29, 0.5, 0.0), vec3<f32>(0.16, 0.48, 0.0), vec3<f32>(0.46, 0.61, 0.0), vec3<f32>(0.98, -0.18, 0.0),
                vec3<f32>(0.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 0.0), 0.8, vec3<f32>(-0.36, 0.0, 0.0), 0.3, 0.15);
        }
        case ACT_SNARL: { // head below the hackles, weight back, forelegs braced wide
            return WolfPose(vec3<f32>(-0.28, 0.48, 0.0), vec3<f32>(0.12, 0.44, 0.0), vec3<f32>(0.39, 0.48, 0.0), vec3<f32>(0.98, -0.16, 0.0),
                vec3<f32>(0.08, 0.0, 0.0), vec3<f32>(-0.07, 0.0, 0.0), 1.5, vec3<f32>(-0.33, 0.1, 0.0), 0.55, 0.0);
        }
        default: { // standing, and on the trail
            return WolfPose(vec3<f32>(-0.28, 0.5, 0.0), vec3<f32>(0.15, 0.52, 0.0), vec3<f32>(0.4, 0.7, 0.0), vec3<f32>(0.97, -0.24, 0.0),
                vec3<f32>(0.0, 0.0, 0.0), vec3<f32>(-0.03, 0.0, 0.0), 1.0, vec3<f32>(-0.17, -0.3, 0.0), 0.0, 1.0);
        }
    }
}

// Two bones from `top` to `foot`, the joint pushed out along x.
fn wolf_joint(top: vec3<f32>, foot: vec3<f32>, at: f32, reach: f32, out: f32) -> vec3<f32> {
    let d = length(foot - top);
    let bend = 0.5 * sqrt(max(reach * reach - d * d, 0.0004));
    return mix(top, foot, at) + vec3<f32>(out * min(bend, 0.13), 0.0, 0.0);
}

fn wolf_figure(id: u32, act: u32, dress: u32, stride: f32, pace: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    var b: array<Bone, CITIZEN_BONES>;
    let own = citizen_rnd(id, 11u) * 100.0;
    let coat = wolf_coat(id, dress);
    let alpha = dress == DRESS_ALPHA;
    let turn = stride * 6.2831853;

    // From standing into whatever it does.
    var j = wolf_pose(ACT_STAND);
    if act != ACT_WALK && act != ACT_STAND {
        let to = wolf_pose(act);
        let p = clamp(pace, 0.0, 1.0);
        j.rump = mix(j.rump, to.rump, p);
        j.chest = mix(j.chest, to.chest, p);
        j.head = mix(j.head, to.head, p);
        j.face = mix(j.face, to.face, p);
        j.fore = mix(j.fore, to.fore, p);
        j.hind = mix(j.hind, to.hind, p);
        j.splay = mix(j.splay, to.splay, p);
        j.tail = mix(j.tail, to.tail, p);
        j.jaw = mix(j.jaw, to.jaw, p);
        j.ears = mix(j.ears, to.ears, p);
    }
    let trot = select(0.0, pace, act == ACT_WALK);
    let creep = select(0.0, pace, act == ACT_HUNT);
    let run = select(0.0, pace, act == ACT_RUN);
    let snarl = select(0.0, pace, act == ACT_SNARL);
    let howl = select(0.0, pace, act == ACT_HOWL);
    let rest = select(0.0, pace, act == ACT_NAP);
    let still = 1.0 - max(max(trot, creep), run);

    // A trot is level: the back hardly stirs, the head nods.
    j.chest.y += 0.012 * cos(turn * 2.0) * trot;
    j.rump.y -= 0.012 * cos(turn * 2.0) * trot;
    j.head += vec3<f32>(0.0, 0.014 * sin(turn * 2.0), 0.0) * trot;
    // Stalking, one shoulder rises and then the other.
    j.chest.z += 0.02 * sin(turn) * creep;
    // At the run the whole back folds and opens: folded as the hind feet come under it.
    let fold = sin(turn);
    j.rump += vec3<f32>(0.05 * fold, 0.035 * fold, 0.0) * run;
    j.chest += vec3<f32>(-0.02 * fold, -0.045 * fold, 0.0) * run;
    j.head += vec3<f32>(-0.02 * fold, -0.03 * fold, 0.0) * run;
    let leap = 0.07 * max(-fold, 0.0) * run;
    // At bay it rocks, and now and then snaps at whatever is before it.
    let beat = fract(t * (0.21 + 0.08 * citizen_rnd(id, 12u)) + own);
    let snap = smoothstep(0.72, 0.77, beat) * (1.0 - smoothstep(0.8, 0.93, beat)) * snarl;
    let sway = 0.012 * sin(t * 1.7 + own) * snarl;
    j.chest += vec3<f32>(0.13 * snap, 0.05 * snap, sway);
    j.rump += vec3<f32>(0.07 * snap, 0.0, sway);
    j.head += vec3<f32>(0.21 * snap, 0.1 * snap, sway * 2.0);
    let shut = smoothstep(0.785, 0.8, beat) * (1.0 - smoothstep(0.8, 0.9, beat)) * snarl;
    j.jaw = max(j.jaw + 0.5 * snap - 1.2 * shut, 0.0);
    // The note is held, and falls away.
    let note = fract(t * 0.16 + own);
    let sung = smoothstep(0.0, 0.12, note) * (1.0 - smoothstep(0.7, 0.86, note));
    j.head -= vec3<f32>(-0.05, 0.09, 0.0) * howl * (1.0 - sung);
    j.face.y -= 0.7 * howl * (1.0 - sung);
    j.jaw *= mix(1.0, sung, howl);

    let breath = 1.0 + 0.025 * sin(t * mix(1.6, 5.0, snarl) + own);
    let look = 0.75 * clamp(2.2 * sin(t * 0.41 + own) * sin(t * 0.23 + own * 2.0), -1.0, 1.0) * still * (1.0 - snarl) * (1.0 - howl) * (1.0 - rest);
    let f0 = normalize(j.face);
    let face = vec3<f32>(f0.x * cos(look) - f0.z * sin(look), f0.y, f0.x * sin(look) + f0.z * cos(look));
    let side = normalize(vec3<f32>(-face.z, 0.0, face.x));
    let crown = cross(side, face); // out of the top of the head

    // The trunk: a deep keel of a chest, and a loin half as thick.
    j.chest.y += leap;
    j.rump.y += leap;
    j.head.y += leap;
    let deep = select(1.0, 1.08, alpha);
    b[0] = taper(j.chest + vec3<f32>(0.0, -0.035, 0.0), mix(j.chest, j.rump, 0.62), 0.142 * breath * deep, 0.092, 1.0, coat.flank.mat, coat.flank.tone);
    b[1] = taper(mix(j.chest, j.rump, 0.55), j.rump, 0.093, 0.108, 1.0, coat.flank.mat, coat.flank.tone);
    b[0].what = BONE_WOLF_TRUNK;
    b[1].what = BONE_WOLF_TRUNK;

    // The ruff stands out all round the neck; hackles are the same hair on end.
    let hr = 0.1 * mix(1.3, 1.0, smoothstep(5.0, 16.0, tall));
    let raised = max(snarl, 0.4 * creep);
    let nape = j.chest + vec3<f32>(0.035, 0.07 + 0.03 * raised, 0.0);
    b[2] = taper(nape, mix(nape, j.head, 0.72), 0.135 * deep, hr * 1.2, 1.0, coat.ruff.mat, coat.ruff.tone);
    b[2].what = BONE_WOLF_RUFF;
    b[3] = blob(j.head, hr, hr * 0.92, coat.flank.mat, coat.flank.tone);
    b[3].axis = face;
    b[3].kind = PART_TAPER;
    b[3].ry = hr * 0.28;
    b[3].r2 = hr * 0.78;
    b[3].what = BONE_WOLF_SKULL;
    // Muzzle: long, and lifted off the jaw as that opens.
    let brow = j.head + face * hr * 0.85 - crown * hr * 0.2;
    let nose = brow + face * hr * 1.45 + crown * hr * 0.12 * j.jaw;
    b[4] = taper(brow, nose, hr * 0.58, hr * 0.38, 1.0, coat.flank.mat, coat.flank.tone + 0.3);
    b[4].what = BONE_WOLF_MUZZLE;
    if tall > 9.0 {
        let drop = 0.75 * j.jaw;
        let along = normalize(face - crown * drop);
        let hinge = brow - crown * hr * 0.3;
        b[5] = taper(hinge, hinge + along * hr * 1.5, hr * 0.36, hr * 0.22, 1.0, coat.under.mat, coat.under.tone);
        b[5].what = BONE_WOLF_JAW;
    }
    if tall > 5.0 {
        for (var i = 0u; i < 2u; i++) {
            let s = select(-1.0, 1.0, i == 1u);
            let flick = 0.25 * pow(max(sin(t * 0.8 + own + f32(i) * 2.0), 0.0), 14.0) * sin(t * 15.0) * j.ears;
            let root = j.head + side * s * hr * 0.6 + crown * hr * 0.55 - face * hr * 0.15;
            let tip = root + crown * hr * mix(0.35, 1.25, j.ears) - face * hr * mix(1.0, 0.1, j.ears) + side * s * hr * (0.2 + flick);
            b[6u + i] = taper(root, tip, hr * 0.44, hr * 0.12, 1.0, coat.back.mat, coat.back.tone);
            b[6u + i].what = BONE_WOLF;
        }
    }

    // The brush: thickest half way, dark at the tip.
    let dock = j.rump + vec3<f32>(-0.08, 0.035, 0.0);
    let swing = vec3<f32>(0.0, 0.0, 0.035 * sin(turn) * (trot + creep) + 0.02 * sin(t * 1.1 + own) * still * (1.0 - snarl));
    let wave = vec3<f32>(0.0, 0.05 * cos(turn - 0.8) * run, 0.0);
    let lift = select(vec3<f32>(0.0), vec3<f32>(0.02, 0.13, 0.0) * (1.0 - rest) * (1.0 - creep), alpha); // the leader carries it high
    let bend = dock + (j.tail + lift) * vec3<f32>(0.62, 0.4, 0.5) + swing * 0.5 + wave * 0.5;
    let tip = dock + j.tail + lift + swing + wave;
    b[8] = taper(dock, bend, 0.05, 0.072, 1.0, coat.flank.mat, coat.flank.tone);
    b[9] = taper(bend, tip, 0.07, 0.03, 1.0, coat.flank.mat, coat.flank.tone - 0.2);
    b[8].what = BONE_WOLF_TAIL;
    b[9].what = BONE_WOLF_TAIL;

    // Legs: long and close together, the hind ones with a hock that shows.
    if tall > 3.6 {
        for (var i = 0u; i < 4u; i++) {
            let front = i < 2u;
            let s = select(-1.0, 1.0, (i & 1u) == 1u);
            let z = s * select(0.066, 0.058, front);
            let hip = select(j.rump, j.chest, front);
            // Trot and stalk: opposite corners together. Run: the hind pair, then the fore pair,
            // each a touch after its fellow.
            let corner = turn + select(0.0, 3.14159265, (i == 0u) || (i == 3u));
            let bound = turn + select(1.5707963, -1.5707963, front) + 0.55 * f32(i & 1u);
            let ph = mix(corner, bound, step(0.001, run));
            let reach = 0.16 * trot + 0.13 * creep + 0.3 * run;
            let high = 0.075 * trot + 0.06 * creep + 0.13 * run;
            var paw = vec3<f32>(select(-0.29, 0.15, front), 0.022, z * j.splay) + select(j.hind, j.fore, front);
            paw += vec3<f32>(reach * sin(ph), high * max(cos(ph), 0.0) + leap * 1.4, 0.0);
            paw.x += 0.07 * snap * select(0.0, 1.0, front);
            paw.y += 0.05 * snap * select(0.0, 1.0, front);
            let top = hip + vec3<f32>(select(-0.01, 0.0, front), -0.03, z);
            let ankle = paw + vec3<f32>(0.0, 0.0, 0.0);
            let long = select(0.56, 0.52, front);
            let knee = wolf_joint(top, ankle, select(0.6, 0.48, front), long, select(-1.0, -0.45, front));
            b[10u + i * 2u] = taper(top, knee, select(0.082, 0.062, front), 0.033, 1.0, coat.flank.mat, coat.flank.tone - 0.1);
            b[11u + i * 2u] = taper(knee, ankle, 0.031, 0.026, 1.0, coat.under.mat, coat.under.tone - 0.2);
            b[10u + i * 2u].what = BONE_WOLF;
            b[11u + i * 2u].what = BONE_WOLF_FOOT;
            if tall > 14.0 {
                b[18u + i] = taper(paw, paw + vec3<f32>(0.04, -0.002, 0.0), 0.03, 0.026, 1.0, coat.under.mat, coat.under.tone - 0.3);
                b[18u + i].what = BONE_WOLF_FOOT;
            }
        }
    }
    if tall > 9.0 {
        // Hackles: a crest from the nape to the loin, flat until it means it.
        let up = 0.02 + 0.055 * raised;
        b[22] = taper(nape + vec3<f32>(0.03, 0.06 + up, 0.0), mix(j.chest, j.rump, 0.55) + vec3<f32>(0.0, 0.055 + up * 0.6, 0.0), 0.055, 0.04, 1.0, coat.back.mat, coat.back.tone);
        b[22].what = BONE_WOLF;
        // Cheeks: the ruff comes forward under the ears.
        for (var i = 0u; i < 2u; i++) {
            let s = select(-1.0, 1.0, i == 1u);
            let at = j.head + side * s * hr * 0.62 - crown * hr * 0.35 - face * hr * 0.2;
            b[23u + i] = taper(at, at - face * hr * 0.75 - crown * hr * 0.45 + side * s * hr * 0.2, hr * 0.5, hr * 0.26, 1.0, coat.under.mat, coat.under.tone + 0.1);
            b[23u + i].what = BONE_WOLF;
        }
    }
    return b;
}

// `act` is not known here, so what depends on it (bare teeth, burning eyes) goes by the jaw: only a
// wolf at bay or giving tongue has it open, and one that howls has its eyes shut to the sky.
fn wolf_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dress: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    let coat = wolf_coat(id, dress);
    let along = dot(q - bone.c, bone.axis) / max(bone.ry, 1e-3);
    if bone.what == BONE_WOLF_TRUNK {
        // Three flat bands: the saddle, the flank, the belly. Ragged where they meet.
        let ragged = 0.16 * (hash2(vec2<i32>(floor(q.xz * vec2<f32>(22.0, 9.0))), 31u) - 0.5);
        if n.y > 0.5 + ragged {
            return coat.back;
        }
        if n.y < -0.42 + ragged {
            return Paint(coat.under.mat, coat.under.tone - 0.5, 0.2);
        }
        // Guard hairs, lying back along the flank.
        if dab < 0.05 && fract(q.x * 9.0 + q.y * 5.0 + citizen_rnd(id, 5u)) < 0.3 {
            o.tone -= 0.45;
        }
        return o;
    }
    if bone.what == BONE_WOLF_RUFF {
        if n.y > 0.72 {
            return coat.back;
        }
        if n.y < -0.35 {
            return coat.under;
        }
        if dab < 0.06 && fract(along * 2.2 + n.z * 0.8 + n.y * 0.6) < 0.32 {
            o.tone -= 0.6; // locks
        }
        return o;
    }
    let side = normalize(vec3<f32>(-bone.axis.z, 0.0, bone.axis.x));
    let crown = cross(side, bone.axis);
    let across = dot(n, side);
    let up = dot(n, crown);
    if bone.what == BONE_WOLF_SKULL {
        // Amber eyes under a dark brow: two dabs, and all the face it needs.
        let ahead = dot(n, bone.axis);
        if dab < 0.05 && ahead > 0.15 && abs(abs(across) - 0.55) < max(0.2, dab * 5.0) && abs(up - 0.3) < max(0.17, dab * 4.0) {
            return Paint(MAT_WELD, 0.9, 0.0);
        }
        if up > 0.42 {
            return Paint(coat.back.mat, coat.back.tone + 0.3, 0.0);
        }
        if up < -0.15 {
            return coat.under;
        }
        return o;
    }
    if bone.what == BONE_WOLF_MUZZLE {
        if dab < 0.075 && along > 1.05 {
            return Paint(MAT_IRON, -1.2, 0.0); // the nose
        }
        if up < -0.5 {
            // The upper teeth, seen when the lip is up.
            let tooth = dab < 0.035 && fract(along * 2.5) < 0.6;
            return Paint(select(MAT_CRIMSON, MAT_LINEN, tooth), select(-0.6, 0.7, tooth), 0.0);
        }
        if up < 0.25 {
            return coat.under;
        }
        return o;
    }
    if bone.what == BONE_WOLF_JAW && up > 0.45 {
        let tooth = dab < 0.035 && abs(across) > 0.35 && fract(along * 2.5) < 0.55;
        return Paint(select(MAT_CRIMSON, MAT_LINEN, tooth), select(-0.4, 0.7, tooth), 0.0);
    }
    if bone.what == BONE_WOLF_TAIL {
        if n.y > 0.55 || (bone.r2 < 0.045 && along > 0.45) {
            return coat.back;
        }
        return o;
    }
    return o;
}
