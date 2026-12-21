// ART DIRECTION: spruce, fir and larch (see art/README.md). Shared by the tree-parts pass,
// which draws their wood, and the forest pass, which draws their needles, so both read the
// same boughs. `seed_rnd` comes from the engine (canopy.wgsl).
//
// One rule, repeated smaller. A conifer grows a leader, and each year a whorl of boughs round
// it: young ones near the top reach up, older ones lie level, the oldest hang and lift their
// tips. A bough is a flat spray widest near its middle, that sheds to both sides like a roof;
// it carries shoots in a herringbone, which carry the needles. Whorls close up towards the
// top with the length left to grow, so the top is the tree again, smaller.
//
// The needles are a density over tree-fixed cells (forest.wgsl `needle_hit`). Each level is
// its parent until it spans a few cells: cone, then whorls, then boughs, then shoots.

const BOUGHS: i32 = 5; // per whorl

struct Conifer {
    r: f32,  // reach of the lowest boughs (m)
    h: f32,  // crown length (m)
    whorls: f32,
    seed: u32,
}

fn conifer_of(r: f32, h: f32, seed: u32) -> Conifer {
    var c: Conifer;
    c.r = r;
    c.h = h;
    c.seed = seed;
    c.whorls = 9.0 + floor(3.0 * seed_rnd(seed, 200u));
    return c;
}

// Whorl number at the share `s` of the crown above it (1 at its foot, 0 at the tip), and back.
fn whorl_at(c: Conifer, s: f32) -> f32 {
    return c.whorls * (1.0 - pow(clamp(s, 0.0, 1.0), 0.75));
}
fn whorl_share(c: Conifer, i: f32) -> f32 {
    return pow(clamp(1.0 - i / c.whorls, 0.0, 1.0), 1.0 / 0.75);
}

// Reach of the crown where a share `s` of it is above.
fn conifer_reach(c: Conifer, s: f32) -> f32 {
    return c.r * pow(clamp(s, 0.0, 1.0), 0.7);
}

// How a bough rises over its length: slope at the trunk, and how much the tip lifts.
fn bough_pitch(s: f32) -> vec2<f32> {
    return vec2<f32>(mix(0.75, -0.5, pow(clamp(s, 0.0, 1.0), 0.6)), 0.3 * s);
}

struct Bough {
    dir: vec2<f32>,  // heading (xz)
    len: f32,
    y0: f32,         // where it leaves the trunk, above the crown's foot (m)
    pitch: vec2<f32>,
}

fn bough_turn(c: Conifer, i: i32) -> f32 {
    return f32(i) * 2.39996 + 6.2831853 * seed_rnd(c.seed, 201u);
}

fn bough_of(c: Conifer, i: i32, k: i32) -> Bough {
    var b: Bough;
    let kk = ((k % BOUGHS) + BOUGHS) % BOUGHS;
    let sb = c.seed ^ (u32(i * BOUGHS + kk) * 0x632BE5ABu + 0x9E37u);
    let s = whorl_share(c, f32(i) + 0.35 * (seed_rnd(sb, 1u) - 0.5));
    let a = bough_turn(c, i) + (f32(kk) + 0.45 * (seed_rnd(sb, 2u) - 0.5)) * 6.2831853 / f32(BOUGHS);
    b.dir = vec2<f32>(cos(a), sin(a));
    b.len = conifer_reach(c, s) * (0.72 + 0.4 * seed_rnd(sb, 3u));
    b.y0 = (1.0 - s) * c.h;
    b.pitch = bough_pitch(s) + vec2<f32>(0.2 * (seed_rnd(sb, 4u) - 0.5), 0.0);
    return b;
}

fn bough_rise(b: Bough, t: f32) -> f32 {
    return t * (b.pitch.x + b.pitch.y * t / b.len);
}

struct Needles {
    dens: f32, // 0..1: chance that a cell here holds needles
    n: vec3<f32>,
    tone: f32,
    shade: f32, // 0..1: how deep in the shade of the boughs
}

// The needles at `p` (m, from the crown's foot on the trunk's axis), seen in cells of `cs` m.
fn needles_at(c: Conifer, p: vec3<f32>, cs: f32) -> Needles {
    var o: Needles;
    o.dens = 0.0;
    let rho = length(p.xz);
    let out = vec3<f32>(p.x, 0.0, p.z) / max(rho, 1e-3);
    let s = 1.0 - p.y / c.h;
    if s < -0.02 || rho > 1.2 * c.r {
        return o;
    }
    let reach = conifer_reach(c, s);
    let e = rho / max(reach, 0.5 * cs);

    // The parent: a plain cone with a frayed edge.
    let gap = c.h * pow(clamp(s, 0.02, 1.0), 0.25) / (0.75 * c.whorls);
    let grown = smoothstep(1.2, 2.6, gap / cs);
    o.dens = smoothstep(1.05, 0.75, e) * step(0.0, p.y) * (1.0 - grown);
    o.n = normalize(out + vec3<f32>(0.0, 0.45, 0.0));
    o.tone = 0.0;
    o.shade = 0.0;
    if grown <= 0.0 {
        return o;
    }

    // Old needles in the dark round the trunk.
    let core = 0.75 * smoothstep(0.42, 0.2, e) * step(0.0, p.y) * grown;
    if core > o.dens {
        o.dens = core;
        // Open to the sky more than to the sun, so it stays readable from the far side.
        o.n = normalize(0.5 * out + vec3<f32>(0.0, 1.0, 0.0));
        o.tone = -0.5;
        o.shade = 1.0;
    }

    // The whorls whose boughs can pass here: follow the pitch back in to the trunk.
    let pitch = bough_pitch(s);
    let back = rho * (pitch.x + pitch.y * min(e, 1.0));
    let w = i32(floor(whorl_at(c, 1.0 - (p.y - back) / c.h)));
    let az = atan2(p.z, p.x);
    for (var i = max(w - 1, 0); i <= min(w + 2, i32(c.whorls) - 1); i++) {
        let k = i32(round((az - bough_turn(c, i)) * f32(BOUGHS) / 6.2831853));
        let b = bough_of(c, i, k);
        let t = dot(p.xz, b.dir);
        let side = p.x * b.dir.y - p.z * b.dir.x;
        let lat = abs(side);
        let x = t / b.len;
        if x <= 0.0 || x >= 1.0 {
            continue;
        }
        let half = 0.34 * b.len * pow(1.0 - x, 0.65) * smoothstep(-0.1, 0.35, x) + 0.3 * cs;
        // The spray sheds to both sides; needles hang below it, less towards the tip.
        let top = b.y0 + bough_rise(b, t) - 0.45 * lat;
        let thick = 0.11 * b.len * (1.0 - 0.6 * x) + 0.6 * cs;
        let under = (top - p.y) / thick;
        if lat > half || under < 0.0 || under > 1.0 {
            continue;
        }
        // Shoots: a herringbone along the bough, leaning towards its tip.
        let step_m = b.len / 6.0;
        let f = abs(fract((t - 0.8 * lat) / step_m) - 0.5) * 2.0;
        let rib = smoothstep(0.12 * b.len, 0.04 * b.len, lat);
        let shoot = max(rib, smoothstep(0.9, 0.55, f + 0.4 * lat / half));
        let shoots = smoothstep(1.5, 3.5, step_m / cs);
        let d = grown * mix(1.0, shoot, shoots) * smoothstep(1.0, 0.7, lat / half) * mix(1.0, 0.45, under * under);
        if d > o.dens {
            o.dens = d;
            let slope = b.pitch.x + 2.0 * b.pitch.y * x;
            // Each bough faces as its own roof: up, out along itself, and down either side.
            let shed = 0.6 * clamp(side / half, -1.0, 1.0);
            let lean = b.dir * (0.45 - slope) + vec2<f32>(b.dir.y, -b.dir.x) * shed;
            o.n = normalize(vec3<f32>(lean.x, 0.75, lean.y));
            // New growth at the tips is light; the inside and the underside lie in shade.
            o.tone = 1.6 * (x - 0.55);
            o.shade = max(smoothstep(0.25, 0.9, under), smoothstep(0.5, 0.15, x));
        }
    }
    return o;
}
