// ART DIRECTION: birds, and the small things the air carries (see art/README.md). Where they fly
// is birds.rs; how a part is hit is bird_fields.wgsl.
//
// A bird is a few dabs of dark or light that beats, so what tells one from another is, in this
// order: how it moves, the shape of its wings, one or two flat patches of colour. Nothing is
// drawn on it that needs more than a dab.
//
// Frame: x ahead, y up, z to its left. One unit is the span of its wings (of a swan its length).

// Keep in step with `Kind` in birds.rs.
const BIRD_ROOK: u32 = 0u;
const BIRD_GULL: u32 = 1u;
const BIRD_KITE: u32 = 2u;
const BIRD_EAGLE: u32 = 3u;
const BIRD_GOOSE: u32 = 4u;
const BIRD_SWALLOW: u32 = 5u;
const BIRD_DOVE: u32 = 6u;
const BIRD_STARLING: u32 = 7u;
const BIRD_STORK: u32 = 8u;
const BIRD_SWAN: u32 = 9u;
const BIRD_BUTTERFLY: u32 = 10u;
const BIRD_LEAF: u32 = 11u;
const BIRD_PETAL: u32 = 12u;
const BIRD_DOWN: u32 = 13u;

// BIRD_PARTS in birds.rs.
const BIRD_PARTS: u32 = 10u;
const BP_BODY: u32 = 0u;
const BP_HEAD: u32 = 1u;
const BP_BEAK: u32 = 2u;
const BP_TAIL: u32 = 3u;  // and 4: its two halves
const BP_ARM: u32 = 5u;   // and 6: the wing from shoulder to wrist
const BP_HAND: u32 = 7u;  // and 8: from the wrist to the tip
const BP_MORE: u32 = 9u;  // neck or legs

// A round part from `a` to `b` of radius `ra`, `rb`; or a flat one, whose front edge runs from
// `a` to `b` and which reaches `ra`, `rb` back from it. `ra` 0: not there.
struct BirdPart {
    a: vec3<f32>,
    ra: f32,
    b: vec3<f32>,
    rb: f32,
    flat: bool,
}

struct BirdShape {
    body: vec3<f32>,  // length, radius, where its middle is ahead of the wings
    head: vec2<f32>,  // radius, length of neck
    beak: f32,
    arm: vec2<f32>,   // length, how far the wrist is ahead of the shoulder
    hand: vec2<f32>,  // length, how far the tip is behind the wrist
    chord: vec3<f32>, // depth of the wing at shoulder, wrist and tip
    rise: vec2<f32>,  // how far arm and hand are held up when it glides
    tail: vec3<f32>,  // length in the middle, at the edge, half its width
}

fn bird_shape(kind: u32) -> BirdShape {
    switch kind {
        // Broad fingered wings, a wedge of a tail.
        case BIRD_ROOK: { return BirdShape(vec3<f32>(0.36, 0.062, 0.02), vec2<f32>(0.05, 0.05), 0.085, vec2<f32>(0.2, 0.05), vec2<f32>(0.27, 0.08), vec3<f32>(0.2, 0.2, 0.12), vec2<f32>(0.08, 0.06), vec3<f32>(0.18, 0.14, 0.075)); }
        // Long, narrow, crooked at the wrist.
        case BIRD_GULL: { return BirdShape(vec3<f32>(0.33, 0.055, 0.0), vec2<f32>(0.044, 0.045), 0.05, vec2<f32>(0.19, 0.07), vec2<f32>(0.29, 0.15), vec3<f32>(0.14, 0.125, 0.025), vec2<f32>(0.3, -0.08), vec3<f32>(0.1, 0.1, 0.055)); }
        // Long wings bent back, and the forked tail that steers it.
        case BIRD_KITE: { return BirdShape(vec3<f32>(0.3, 0.045, 0.0), vec2<f32>(0.036, 0.03), 0.03, vec2<f32>(0.21, 0.07), vec2<f32>(0.28, 0.1), vec3<f32>(0.17, 0.17, 0.1), vec2<f32>(0.14, 0.02), vec3<f32>(0.15, 0.25, 0.085)); }
        // Planks.
        case BIRD_EAGLE: { return BirdShape(vec3<f32>(0.32, 0.05, 0.01), vec2<f32>(0.04, 0.04), 0.045, vec2<f32>(0.22, 0.04), vec2<f32>(0.27, 0.05), vec3<f32>(0.2, 0.22, 0.16), vec2<f32>(0.16, 0.2), vec3<f32>(0.15, 0.13, 0.08)); }
        case BIRD_GOOSE: { return BirdShape(vec3<f32>(0.36, 0.066, -0.03), vec2<f32>(0.034, 0.2), 0.04, vec2<f32>(0.2, 0.05), vec2<f32>(0.28, 0.11), vec3<f32>(0.16, 0.14, 0.05), vec2<f32>(0.08, 0.02), vec3<f32>(0.08, 0.07, 0.06)); }
        // A sickle with streamers.
        case BIRD_SWALLOW: { return BirdShape(vec3<f32>(0.34, 0.058, 0.03), vec2<f32>(0.052, 0.03), 0.02, vec2<f32>(0.16, 0.05), vec2<f32>(0.32, 0.22), vec3<f32>(0.15, 0.13, 0.03), vec2<f32>(0.05, -0.05), vec3<f32>(0.12, 0.32, 0.07)); }
        case BIRD_DOVE: { return BirdShape(vec3<f32>(0.4, 0.075, 0.02), vec2<f32>(0.052, 0.04), 0.03, vec2<f32>(0.18, 0.06), vec2<f32>(0.29, 0.14), vec3<f32>(0.2, 0.18, 0.05), vec2<f32>(0.22, 0.2), vec3<f32>(0.2, 0.18, 0.1)); }
        // A dart: short tail, triangles for wings.
        case BIRD_STARLING: { return BirdShape(vec3<f32>(0.42, 0.08, 0.03), vec2<f32>(0.06, 0.03), 0.07, vec2<f32>(0.18, 0.04), vec2<f32>(0.28, 0.14), vec3<f32>(0.22, 0.17, 0.04), vec2<f32>(0.05, 0.0), vec3<f32>(0.12, 0.12, 0.06)); }
        case BIRD_STORK: { return BirdShape(vec3<f32>(0.28, 0.052, -0.02), vec2<f32>(0.03, 0.15), 0.12, vec2<f32>(0.22, 0.04), vec2<f32>(0.27, 0.05), vec3<f32>(0.18, 0.19, 0.13), vec2<f32>(0.04, 0.08), vec3<f32>(0.08, 0.07, 0.06)); }
        default: { return BirdShape(vec3<f32>(0.3, 0.05, 0.0), vec2<f32>(0.04, 0.03), 0.0, vec2<f32>(0.2, 0.05), vec2<f32>(0.28, 0.1), vec3<f32>(0.18, 0.16, 0.06), vec2<f32>(0.1, 0.0), vec3<f32>(0.1, 0.1, 0.06)); }
    }
}

const NO_BIRD_PART: BirdPart = BirdPart(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0, false);

// Part `k` of a bird. `beat`: where the wings are in their beat, 0..1; `effort`: how hard they
// beat, 0 (gliding) .. 1; `px`: a dab, in its units.
fn bird_part(kind: u32, k: u32, beat: f32, effort: f32, px: f32) -> BirdPart {
    if kind == BIRD_SWAN {
        return swan_part(k, beat, px);
    }
    let turn = beat * 6.2831853;
    if kind >= BIRD_BUTTERFLY {
        return mote_part(kind, k, turn, px);
    }
    let s = bird_shape(kind);
    // The body goes down as the wings go up.
    let heave = -0.03 * effort * sin(turn);
    let back = vec3<f32>(s.body.z - s.body.x * 0.5, heave, 0.0);
    let front = vec3<f32>(s.body.z + s.body.x * 0.5 - s.body.y, heave, 0.0);
    let head = front + vec3<f32>(s.head.y, 0.012, 0.0);
    // Below a few dabs of body, a head and a beak are only noise.
    let fine = px < s.head.x * 1.6;
    switch k {
        case BP_BODY: { return BirdPart(back + vec3<f32>(s.body.y * 0.4, 0.0, 0.0), s.body.y * 0.55, front, s.body.y, false); }
        case BP_HEAD: {
            if !fine {
                return NO_BIRD_PART;
            }
            return BirdPart(head, s.head.x, head + vec3<f32>(s.head.x * 0.4, 0.0, 0.0), s.head.x * 0.9, false);
        }
        case BP_BEAK: {
            if px > 0.03 || s.beak <= 0.0 {
                return NO_BIRD_PART;
            }
            return BirdPart(head + vec3<f32>(s.head.x, -0.005, 0.0), s.head.x * 0.42, head + vec3<f32>(s.head.x + s.beak, -0.012, 0.0), s.head.x * 0.16, false);
        }
        case 3u, 4u: {
            if px > 0.16 {
                return NO_BIRD_PART;
            }
            let side = select(-1.0, 1.0, k == 4u);
            let root = back + vec3<f32>(0.03, 0.004, 0.0);
            return BirdPart(root, s.tail.x, root + vec3<f32>(0.0, 0.0, side * s.tail.z), s.tail.y, true);
        }
        case 5u, 6u, 7u, 8u: {
            let side = select(-1.0, 1.0, (k & 1u) == 0u);
            // The hand follows the arm, and is drawn in on the way up.
            let up = max(cos(turn), 0.0) * effort;
            let a1 = s.rise.x + effort * (0.08 + 0.62 * sin(turn));
            let a2 = s.rise.y + effort * (0.05 + 0.95 * sin(turn - 0.9));
            let shoulder = vec3<f32>(s.chord.x * 0.5 + s.body.z, heave + s.body.y * 0.45, side * s.body.y * 0.5);
            let wrist = shoulder + vec3<f32>(s.arm.y, sin(a1) * s.arm.x, side * cos(a1) * s.arm.x);
            if k < 7u {
                return BirdPart(shoulder, s.chord.x, wrist, s.chord.y, true);
            }
            let long = s.hand.x * (1.0 - 0.28 * up);
            let tip = wrist + vec3<f32>(-s.hand.y - 0.1 * up, sin(a2) * long, side * cos(a2) * long);
            return BirdPart(wrist, s.chord.y, tip, s.chord.z, true);
        }
        default: {
            if !fine || px > 0.05 {
                return NO_BIRD_PART;
            }
            if kind == BIRD_GOOSE || kind == BIRD_STORK {
                return BirdPart(front, s.body.y * 0.6, head, s.head.x * 0.8, false);
            }
            return NO_BIRD_PART;
        }
    }
}

// A swan on the water: a boat of feathers with a bent neck. `beat` is its slow bob.
fn swan_part(k: u32, beat: f32, px: f32) -> BirdPart {
    let bob = 0.012 * sin(beat * 6.2831853);
    let neck = vec3<f32>(0.3 + bob, 0.36, 0.0);
    switch k {
        case BP_BODY: { return BirdPart(vec3<f32>(-0.2, 0.06, 0.0), 0.13, vec3<f32>(0.16, 0.05, 0.0), 0.15, false); }
        case BP_HEAD: { return BirdPart(neck + vec3<f32>(0.0, 0.06, 0.0), 0.05, neck + vec3<f32>(0.07, 0.045, 0.0), 0.04, false); }
        case BP_BEAK: {
            if px > 0.07 {
                return NO_BIRD_PART;
            }
            return BirdPart(neck + vec3<f32>(0.1, 0.035, 0.0), 0.026, neck + vec3<f32>(0.17, 0.01, 0.0), 0.02, false);
        }
        case BP_TAIL: { return BirdPart(vec3<f32>(-0.28, 0.09, 0.0), 0.08, vec3<f32>(-0.45, 0.17, 0.0), 0.02, false); }
        case 5u, 6u: {
            let side = select(-1.0, 1.0, k == 6u);
            return BirdPart(vec3<f32>(0.12, 0.13, side * 0.075), 0.085, vec3<f32>(-0.33, 0.19, side * 0.03), 0.035, false);
        }
        case BP_HAND: { return BirdPart(vec3<f32>(0.25, 0.09, 0.0), 0.07, vec3<f32>(0.22, 0.23, 0.0), 0.045, false); }
        case BP_MORE: { return BirdPart(vec3<f32>(0.22, 0.23, 0.0), 0.045, neck + vec3<f32>(0.0, 0.05, 0.0), 0.04, false); }
        default: { return NO_BIRD_PART; }
    }
}

// Butterflies, falling leaves, petals and thistledown: one or two flat scraps.
fn mote_part(kind: u32, k: u32, turn: f32, px: f32) -> BirdPart {
    if kind == BIRD_BUTTERFLY {
        if k == 5u || k == 6u {
            let side = select(-1.0, 1.0, k == 6u);
            let a = 0.45 + 0.95 * sin(turn);
            return BirdPart(vec3<f32>(0.26, 0.0, 0.0), 0.44, vec3<f32>(0.4, sin(a) * 0.5, side * cos(a) * 0.5), 0.72, true);
        }
        if k == BP_BODY && px < 0.3 {
            return BirdPart(vec3<f32>(-0.25, 0.0, 0.0), 0.05, vec3<f32>(0.25, 0.0, 0.0), 0.05, false);
        }
        return NO_BIRD_PART;
    }
    if k == 5u {
        let wide = select(0.6, 0.9, kind == BIRD_PETAL);
        return BirdPart(vec3<f32>(0.5, 0.0, -0.5 * wide), 1.0, vec3<f32>(0.5, 0.0, 0.5 * wide), 1.0, true);
    }
    return NO_BIRD_PART;
}

// Whether a flat part is there at a place on it. `s`: 0 at its root .. 1; `back`: 0 at the front
// edge .. 1 at the rear.
fn bird_covers(kind: u32, k: u32, s: f32, back: f32, px: f32) -> bool {
    if kind >= BIRD_LEAF {
        // A lens: pointed for a leaf, round for a petal; down is a few threads.
        let x = back * 2.0 - 1.0;
        let z = abs(s * 2.0 - 1.0);
        if kind == BIRD_DOWN {
            return x * x + z * z < 0.75;
        }
        return z < 1.0 - x * x;
    }
    if kind == BIRD_BUTTERFLY {
        // Two pairs of wings, nipped in between.
        return s < 0.98 - 0.35 * smoothstep(0.18, 0.0, abs(back - 0.55)) - 0.3 * max(back - 0.8, 0.0);
    }
    if k == 3u || k == 4u {
        return s < 0.45 + 0.55 * back; // spread
    }
    if k == 7u || k == 8u {
        let fingers = kind == BIRD_ROOK || kind == BIRD_KITE || kind == BIRD_EAGLE || kind == BIRD_STORK;
        if fingers {
            // Four feathers stand apart at the end of the hand.
            let slot = abs(fract(back * 4.0) - 0.5) > 0.5 - 0.2 * smoothstep(0.55, 1.0, s);
            return !(px < 0.022 && s > 0.6 && slot) && s < 1.0 - 0.22 * abs(back - 0.35);
        }
    }
    return true;
}

// The paint of a hit. `s`, `back` as above on flat parts, `above`: its upper side shows.
fn bird_paint(kind: u32, k: u32, id: u32, s: f32, back: f32, above: bool, px: f32) -> Paint {
    let own = citizen_rnd(id, 3u);
    let shade = (own - 0.5) * 0.4;
    let arm = k == 5u || k == 6u;
    let hand = k == 7u || k == 8u;
    let tail = k == 3u || k == 4u;
    switch kind {
        case BIRD_ROOK: {
            if k == BP_BEAK {
                return Paint(MAT_STEEL, -0.4, 0.0); // the bare grey bill
            }
            // Gloss, on the arm only.
            return Paint(MAT_IRON, select(-0.5, 0.2, arm && above && back < 0.45) + shade, 0.0);
        }
        case BIRD_STARLING: { return Paint(MAT_IRON, -0.3 + shade, 0.0); }
        case BIRD_GULL: {
            if k == BP_BEAK {
                return Paint(MAT_WELD, 0.0, 0.0);
            }
            if hand && s > 0.72 {
                return Paint(MAT_IRON, 0.0, 0.0);
            }
            if (arm || hand) && above {
                // A pearl grey back with a white hem.
                return Paint(select(MAT_HAZE, MAT_LINEN, back > 0.78), select(0.3, 0.7, back > 0.78), 0.0);
            }
            return Paint(MAT_LINEN, 0.8, 0.0);
        }
        case BIRD_KITE: {
            if k == BP_HEAD {
                return Paint(MAT_LINEN, -0.7, 0.0);
            }
            if k == BP_BEAK {
                return Paint(MAT_WELD, 0.0, 0.0);
            }
            if tail || k == BP_BODY {
                return Paint(MAT_TILE, select(0.0, 0.5, tail) + shade, 0.0);
            }
            if hand {
                if s > 0.62 {
                    return Paint(MAT_IRON, -0.2, 0.0);
                }
                // The pale window under the wing.
                return Paint(select(MAT_LINEN, MAT_UMBER, above), select(-0.3, -0.9, above), 0.0);
            }
            // From above a pale bar runs slantwise over each arm.
            if above && back > 0.3 && back < 0.68 {
                return Paint(MAT_THATCH, 0.9, 0.0);
            }
            return Paint(select(MAT_UMBER, MAT_TILE, back < 0.35), select(-1.0, 0.2, back < 0.35), 0.0);
        }
        case BIRD_EAGLE: {
            if k == BP_HEAD {
                return Paint(MAT_WELD, 0.2, 0.0);
            }
            if k == BP_BEAK {
                return Paint(MAT_WELD, 0.3, 0.0);
            }
            if tail && back > 0.7 {
                return Paint(MAT_UMBER, -1.0, 0.0);
            }
            // Lighter along the top of the arm.
            if arm && above && back > 0.15 && back < 0.5 {
                return Paint(MAT_LITTER, 0.5, 0.0);
            }
            return Paint(select(MAT_UMBER, MAT_IRON, hand), select(-0.9, 0.0, hand) + shade * 0.5, 0.0);
        }
        case BIRD_GOOSE: {
            if k == BP_BEAK {
                return Paint(MAT_EMBER, 0.0, 0.0);
            }
            if tail {
                return Paint(select(MAT_LINEN, MAT_IRON, back > 0.35 && back < 0.75), 0.2, 0.0);
            }
            // Far off they are a line of pale strokes, or the woods below would swallow them.
            if (arm || hand) && above && (back < 0.45 || px > 0.08) {
                return Paint(select(MAT_HAZE, MAT_LINEN, px > 0.08), 0.4, 0.0);
            }
            return Paint(select(MAT_RUSSET, MAT_UMBER, arm || hand || k == BP_MORE), -0.2 + shade, 0.0);
        }
        case BIRD_SWALLOW: { return Paint(select(MAT_LINEN, MAT_WOAD, above || k == BP_HEAD), select(0.0, -1.0, above || k == BP_HEAD), 0.0); }
        case BIRD_DOVE: {
            // A loft's birds: mostly white, some blue-grey with barred wings.
            let grey = own > 0.7;
            if grey && arm && back > 0.62 {
                return Paint(MAT_IRON, 0.0, 0.0);
            }
            return Paint(select(MAT_LINEN, MAT_HAZE, grey), select(0.7, 0.0, grey), 0.0);
        }
        case BIRD_STORK: {
            if k == BP_BEAK {
                return Paint(MAT_MADDER, 0.6, 0.0);
            }
            // White, with everything behind the elbow black.
            if hand || (arm && back > 0.5) {
                return Paint(MAT_IRON, -0.1, 0.0);
            }
            return Paint(MAT_LINEN, 0.6, 0.0);
        }
        case BIRD_SWAN: {
            if k == BP_BEAK {
                return Paint(MAT_EMBER, 0.0, 0.0);
            }
            return Paint(MAT_LINEN, 0.5, 0.0);
        }
        case BIRD_BUTTERFLY: {
            if k == BP_BODY {
                return Paint(MAT_IRON, 0.0, 0.0);
            }
            var wings = array<u32, 4>(MAT_LINEN, MAT_WELD, MAT_WOAD, MAT_MADDER);
            let mat = wings[u32(own * 3.99)];
            if mat != MAT_LINEN && s > 0.78 {
                return Paint(MAT_IRON, 0.0, 0.0);
            }
            return Paint(mat, 0.8, 0.0);
        }
        case BIRD_LEAF: { return Paint(select(MAT_AUTUMN, MAT_LITTER, own > 0.75), shade * 2.0 + 0.3, 0.0); }
        case BIRD_PETAL: { return Paint(select(MAT_LINEN, MAT_BLOOM, own > 0.6), 0.9, 0.0); }
        default: { return Paint(MAT_LINEN, 0.9, 0.0); }
    }
}

// How much of the sun's modelling a bird takes: enough that a flock flashes as it wheels, not so
// much that each breaks up.
const BIRD_ROUND: f32 = 0.5;

// The normal the light pass gets. It has the light level that `n` calls for, softened, but always
// leans as steeply, so that snow does not settle on birds (`snow_covers`).
fn bird_facing(n: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    let want = sun.y + clamp((dot(n, sun) - sun.y) * BIRD_ROUND, -0.28, 0.2);
    let flat = max(length(sun.xz), 1e-4);
    let to = sun.xz / flat;
    let c = clamp((want - 0.5 * sun.y) / (0.866 * flat), -1.0, 1.0);
    let s = sqrt(1.0 - c * c);
    return vec3<f32>((to.x * c - to.y * s) * 0.866, 0.5, (to.y * c + to.x * s) * 0.866);
}
