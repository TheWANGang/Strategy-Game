// ART DIRECTION: sheep (see art/README.md). Prepended to the forest shader after citizens.wgsl,
// whose solids they are made of: like the cats, a sheep is one more citizen to the engine, in
// `DRESS_SHEEP`, `DRESS_RAM` or `DRESS_LAMB`. Where they graze is citizens_flock.rs.
//
// At the closest zoom one is some thirty dabs long, in a normal view of a village five. So it is
// a cloud on four pegs with a face hung on the front: the fleece is one pale mass with a lumpy
// outline, lit from above and dull below, and face and legs are what tells one breed from
// another. A whole flock is of one breed and wears its owner's mark, a dab of dye on the rump.
//
// Frame as a person's: x ahead, y up, z to the left. One unit is `SHEEP_M` in citizens.rs, about
// the length of a ewe.

// Bits of the id, so that a flock is of a piece. Keep in step with `beast_id` in citizens_flock.rs.
const BREED_BLACKFACE: u32 = 0u; // cream, with coal face and legs
const BREED_WHITEFACE: u32 = 1u; // cream all over
const BREED_GREY: u32 = 2u;      // slate fleece, hoar-frosted face: a hill sheep
const BREED_MOORIT: u32 = 3u;    // small old breeds: brown, fawn and grey in one flock

const BONE_FLEECE: u32 = 13u;
const BONE_SHEEP_HEAD: u32 = 14u;
const BONE_SHEEP_LEG: u32 = 15u;
const BONE_RUMP: u32 = 16u; // fleece that carries the mark

struct SheepLook {
    fleece: Paint,
    skin: Paint, // face and legs
    mark: u32,   // the dye, 0 for none
}

fn sheep_look(id: u32, dress: u32) -> SheepLook {
    var o: SheepLook;
    let own = citizen_rnd(id, 3u);
    let shade = (citizen_rnd(id, 4u) - 0.5) * 0.5;
    let breed = id & 3u;
    o.fleece = Paint(MAT_LINEN, -0.35 + shade, 0.0);
    o.skin = Paint(MAT_LINEN, -0.6, 0.0);
    switch breed {
        case BREED_BLACKFACE: { o.skin = Paint(MAT_IRON, -0.7, 0.0); }
        case BREED_GREY: {
            o.fleece = Paint(MAT_STEEL, -0.7 + shade, 0.0);
            o.skin = Paint(MAT_LINEN, -0.2, 0.0);
        }
        case BREED_MOORIT: {
            if own < 0.45 {
                o.fleece = Paint(MAT_UMBER, 0.1 + shade, 0.0);
                o.skin = Paint(MAT_UMBER, -1.1, 0.0);
            } else if own < 0.75 {
                o.fleece = Paint(MAT_LITTER, 0.8 + shade, 0.0);
                o.skin = Paint(MAT_BARK, -0.3, 0.0);
            } else {
                o.fleece = Paint(MAT_LINEN, -0.9 + shade, 0.0);
                o.skin = Paint(MAT_BARK, 0.0, 0.0);
            }
        }
        default: {}
    }
    // The black sheep.
    if breed < BREED_GREY && own < 0.05 {
        o.fleece = Paint(MAT_IRON, 0.4, 0.0);
        o.skin = Paint(MAT_IRON, -0.9, 0.0);
    }
    var dyes = array<u32, 4>(MAT_MADDER, MAT_WOAD, MAT_CRIMSON, MAT_WOAD);
    o.mark = select(dyes[(id >> 2u) & 3u], 0u, dress == DRESS_LAMB);
    if dress == DRESS_LAMB {
        o.fleece.tone += 0.35;
    }
    return o;
}

fn fleece(c: vec3<f32>, r: f32, ry: f32, paint: Paint) -> Bone {
    var o = blob(c, r, ry, paint.mat, paint.tone);
    o.what = BONE_FLEECE;
    return o;
}

fn sheep_figure(id: u32, act: u32, dress: u32, stride: f32, pace: f32, t: f32, tall: f32) -> array<Bone, CITIZEN_BONES> {
    var b: array<Bone, CITIZEN_BONES>;
    let own = citizen_rnd(id, 11u) * 100.0;
    let k = sheep_look(id, dress);
    let lamb = dress == DRESS_LAMB;
    let turn = stride * 6.2831853;
    let walk = select(0.0, pace, act == ACT_WALK || act == ACT_FRISK);
    let graze = select(0.0, pace, act == ACT_GRAZE);
    let rest = select(0.0, pace, act == ACT_NAP);
    let frisk = select(0.0, pace * gambol(id, stride), act == ACT_FRISK);

    // A lamb is all leg, a ewe all wool.
    let wool = select(1.0, 0.72, lamb) * (0.95 + 0.12 * citizen_rnd(id, 7u));
    let leg = select(0.27, 0.36, lamb);
    // Down on folded legs to rest; a lamb's bound takes all four feet off the ground.
    let bound = frisk * pow(max(sin(turn), 0.0), 1.5);
    let breath = 1.0 + 0.02 * sin(t * 1.4 + own);
    let mid = leg + 0.13 * wool - rest * (leg - 0.05) + 0.012 * abs(sin(turn)) * walk + 0.2 * bound;
    let pitch = frisk * 0.12 * cos(turn);
    let rump = vec3<f32>(-0.2, mid - pitch, 0.0);
    let chest = vec3<f32>(0.18, mid + pitch, 0.0);

    // The barrel, and the lumps of wool that break its outline.
    let r = 0.2 * wool * breath;
    b[0] = taper(rump, chest, r * 1.04, r * 0.94, 1.0, k.fleece.mat, k.fleece.tone);
    b[0].what = BONE_RUMP;
    if tall > 7.0 && !lamb {
        for (var i = 0u; i < 5u; i++) {
            let f = f32(i);
            let at = mix(rump, chest, f * 0.25) + vec3<f32>(0.0, r * 0.42, r * select(-0.34, 0.34, (i & 1u) == 1u));
            let size = r * (0.68 + 0.16 * citizen_rnd(id, 30u + i));
            b[1u + i] = fleece(at, size, size * 0.92, k.fleece);
        }
    }

    // The neck goes down to graze, and comes up now and then to look round while it chews.
    let alert = smoothstep(0.72, 0.8, sin(t * 0.31 + own)) * graze;
    let down = graze * (1.0 - alert);
    let look = 0.8 * clamp(2.0 * sin(t * 0.37 + own) * sin(t * 0.19 + own * 2.0), -1.0, 1.0) * (1.0 - down) * (1.0 - 0.7 * walk);
    // Tearing at the grass, a step to one side and then the other.
    let tear = 0.014 * sin(t * 5.2 + own) * down;
    let sweep = 0.1 * sin(t * 0.6 + own) * down;
    let up = vec3<f32>(0.4, mid + 0.17, 0.0) + vec3<f32>(0.012 * sin(turn * 2.0) * walk, 0.0, 0.0);
    let low = vec3<f32>(0.42, 0.19 + tear, sweep);
    let hr = select(0.092, 0.096, lamb) * mix(1.25, 1.0, smoothstep(6.0, 18.0, tall));
    let head = mix(up, low, down);
    // Wool to half way down the neck, thick at the shoulder; the rest is face.
    b[6] = taper(chest + vec3<f32>(0.05, 0.03, 0.0), mix(chest + vec3<f32>(0.05, 0.03, 0.0), head, 0.62), r * 0.7, hr * 1.12, 1.0, k.fleece.mat, k.fleece.tone);
    b[6].what = BONE_FLEECE;
    // The face runs from the poll down to the muzzle: ahead when it looks about, to the ground
    // when it grazes.
    let face = normalize(mix(vec3<f32>(cos(look), -0.5, sin(look)), vec3<f32>(0.42, -1.0, 0.0), down));
    let side = normalize(vec3<f32>(-face.z, 0.0, face.x));
    let chew = 0.006 * sin(t * 7.0 + own) * (1.0 - down) * (1.0 - walk);
    let muzzle = head + face * hr * 1.6 + vec3<f32>(0.0, chew, 0.0);
    b[7] = taper(head, muzzle, hr * 0.92, hr * 0.56, 1.0, k.skin.mat, k.skin.tone);
    b[7].what = BONE_SHEEP_HEAD;

    if tall > 4.5 {
        for (var i = 0u; i < 4u; i++) {
            let front = i < 2u;
            let z = select(-1.0, 1.0, (i & 1u) == 1u) * 0.095 * wool;
            // Diagonal pairs, as a sheep trots.
            let ph = turn + select(0.0, 3.14159265, (i == 0u) || (i == 3u));
            let hip = select(rump + vec3<f32>(0.03, 0.0, 0.0), chest - vec3<f32>(0.02, 0.0, 0.0), front);
            let gait = vec3<f32>(0.12 * sin(ph), 0.05 * max(cos(ph), 0.0), 0.0) * walk * (1.0 - min(frisk, 1.0));
            let fling = vec3<f32>(select(-0.14, 0.14, front), 0.0, 0.0) * bound;
            var hoof = vec3<f32>(hip.x, 0.02, z) + gait + fling;
            hoof.y += 0.2 * bound;
            // Tucked under when it lies.
            hoof = mix(hoof, vec3<f32>(hip.x + select(-0.06, 0.12, front), 0.03, z * 1.5), rest);
            b[8u + i] = taper(vec3<f32>(hip.x, mid - r * 0.45, z), hoof, 0.036, 0.027, 1.0, k.skin.mat, k.skin.tone - 0.2);
            b[8u + i].what = BONE_SHEEP_LEG;
        }
    }
    if tall > 8.0 {
        // Ears, held out level: what makes it a sheep and not a dog.
        for (var i = 0u; i < 2u; i++) {
            let s = select(-1.0, 1.0, i == 1u);
            let root = head + side * s * hr * 0.6 + vec3<f32>(0.0, hr * 0.3, 0.0);
            let flick = 0.3 * pow(max(sin(t * 0.9 + own + f32(i)), 0.0), 12.0) * sin(t * 16.0);
            b[12u + i] = taper(root, root + side * s * hr * 1.05 - face * hr * 0.25 + vec3<f32>(0.0, hr * (flick - 0.15), 0.0), hr * 0.34, hr * 0.2, 1.0, k.skin.mat, k.skin.tone + 0.35);
        }
        // Wool over the poll; a lamb has none yet. Its tail never keeps still, a ewe's hangs.
        if !lamb {
            b[14] = fleece(head - face * hr * 0.35 + vec3<f32>(0.0, hr * 0.5, 0.0), hr * 0.78, hr * 0.62, k.fleece);
        }
        let wag = select(0.012 * sin(t * 1.1 + own), 0.05 * sin(t * 13.0 + own) * step(0.0, sin(t * 0.8 + own)), lamb);
        let dock = rump - vec3<f32>(r * 0.92, -r * 0.2, 0.0);
        b[15] = taper(dock, dock + vec3<f32>(-0.035, -0.12, wag), 0.034, 0.024, 1.0, k.fleece.mat, k.fleece.tone - 0.3);
    }
    if dress == DRESS_RAM && tall > 6.0 {
        // Horns: back from the brow, down and forward again, three pieces a side.
        for (var i = 0u; i < 2u; i++) {
            let s = select(-1.0, 1.0, i == 1u);
            let out = side * s * hr;
            let p0 = head + out * 0.35 + vec3<f32>(0.0, hr * 0.75, 0.0);
            let p1 = head + out * 1.25 - face * hr * 1.1 + vec3<f32>(0.0, hr * 0.65, 0.0);
            let p2 = head + out * 1.6 - face * hr * 0.75 - vec3<f32>(0.0, hr * 0.55, 0.0);
            let p3 = head + out * 1.75 + face * hr * 0.35 - vec3<f32>(0.0, hr * 0.4, 0.0);
            b[16u + i * 3u] = taper(p0, p1, hr * 0.44, hr * 0.4, 1.0, MAT_THATCH, 0.3);
            b[17u + i * 3u] = taper(p1, p2, hr * 0.4, hr * 0.32, 1.0, MAT_THATCH, 0.0);
            b[18u + i * 3u] = taper(p2, p3, hr * 0.32, hr * 0.16, 1.0, MAT_THATCH, 0.5);
        }
    }
    return b;
}

fn sheep_paint(bone: Bone, q: vec3<f32>, n: vec3<f32>, id: u32, dress: u32, dab: f32) -> Paint {
    var o = Paint(bone.mat, bone.tone, 0.0);
    if bone.what == BONE_FLEECE || bone.what == BONE_RUMP {
        // Wool takes the light on its back and is grubby beneath. Two steps, not a gradient.
        o.tone += select(0.0, 0.45, n.y > 0.55) - select(0.0, 0.8, n.y < -0.1);
        o.ao = 0.25 * smoothstep(0.1, -0.7, n.y);
        // Locks: clumps a few dabs across, staggered row by row, dark where they part.
        if dab < 0.07 && dress != DRESS_LAMB {
            let row = floor((q.y + abs(q.z) * 0.6) / 0.075);
            let lock = fract(q.x / 0.11 + 0.5 * row + citizen_rnd(id, 40u + (u32(i32(row) + 8) & 7u)) * 0.3);
            o.tone -= select(0.0, 0.5, lock < 0.28);
        }
        // The owner's mark.
        let mark = sheep_look(id, dress).mark;
        // (Off the middle, on the side the owner stood.)
        let side = select(-0.07, 0.07, (id & 4u) == 0u);
        if mark != 0u && n.y > 0.1 && length(vec2<f32>(q.x + 0.21, q.z - side)) < max(0.075, dab * 0.9) {
            return Paint(mark, 0.1, 0.0);
        }
        return o;
    }
    if bone.what == BONE_SHEEP_HEAD {
        let along = dot(q - bone.c, bone.axis) / bone.ry;
        let across = dot(n, normalize(vec3<f32>(-bone.axis.z, 0.0, bone.axis.x)));
        let pale = bone.mat == MAT_LINEN;
        if dab < 0.045 && abs(along + 0.35) < 0.3 && abs(across) > 0.6 && n.y > -0.2 {
            return Paint(select(MAT_WELD, MAT_IRON, pale), select(-0.9, -0.8, pale), 0.0); // the eye
        }
        if dab < 0.07 && along > 0.95 {
            o.tone += select(0.9, -1.4, pale); // the nose
        }
        return o;
    }
    if bone.what == BONE_SHEEP_LEG && dab < 0.05 && q.y < 0.05 {
        return Paint(MAT_IRON, -0.9, 0.0);
    }
    return o;
}
