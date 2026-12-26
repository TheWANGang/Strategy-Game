// ART DIRECTION: what stands on a farm (see art/README.md): fruit trees, vines, hops, stooks,
// haycocks, fences, beehives and scarecrows. Prepended to the forest shader; the ground under
// it is art/farms.wgsl.
//
// Each is a small distance field in its own frame, traced as buildings are (house_fields.wgsl):
// x along its length, y up, z across; `dims` is its width, the height of what carries it (a
// trunk, a stake) and the height of what is on top. `age` (sixteenths) is the variety, the same
// for the whole farm. Leaves are laid in cells of at least a pixel, as a hedge's are.

// Keep in step with `Grown` in settlement.rs (packed where a building has its roof and walls).
const GROWN_FRUIT: u32 = 0u;
const GROWN_VINE: u32 = 1u;
const GROWN_STOOK: u32 = 2u;
const GROWN_HAY: u32 = 3u;
const GROWN_HOP: u32 = 4u;
const GROWN_SCARECROW: u32 = 5u;
const GROWN_FENCE: u32 = 6u;
const GROWN_HIVE: u32 = 7u;

const PART_LEAF: u32 = 20u;
const PART_STEM: u32 = 21u;
const PART_COAT: u32 = 22u;
const PART_HAT: u32 = 23u;

const FRUIT_CELL_M: f32 = 0.6;

fn grown_sort(st: HouseStyle) -> u32 {
    return st.roof | (st.wall << 2u);
}

// How big it is: it grows as it is built, and dwindles when nobody tends it.
fn grown_size(st: HouseStyle) -> f32 {
    return mix(1.0, 0.25, st.undone) * (1.0 - 0.6 * st.ruin);
}

fn leaf_cell(q: vec3<f32>, cs: f32, salt: u32) -> f32 {
    let c = vec3<i32>(floor(q / cs));
    return hash2(vec2<i32>(c.x ^ (c.z * 7919), c.y), salt);
}

// The middle and half size of a fruit tree's crown.
fn crown_of(h: HouseF, k: f32) -> array<vec3<f32>, 2> {
    let r = vec3<f32>(h.pos_yaw.w * 0.5, h.dims.z * 0.5, h.dims.x * 0.5) * k;
    return array<vec3<f32>, 2>(vec3<f32>(0.0, h.dims.y * k + r.y * 0.85, 0.0), r);
}

fn sd_ball(p: vec3<f32>, r: vec3<f32>) -> f32 {
    return (length(p / r) - 1.0) * min(r.x, min(r.y, r.z));
}

// x: distance, y: part.
fn grown_sdf(q: vec3<f32>, h: HouseF, st: HouseStyle, px: f32) -> vec2<f32> {
    let k = grown_size(st);
    let len = h.pos_yaw.w;
    let wid = h.dims.x * k;
    let stem = h.dims.y * k;
    let top = h.dims.z * k;
    let salt = 350u + (h.seed.x & 1023u);
    let thin = max(0.12, px * 0.4);
    switch grown_sort(st) {
        case GROWN_FRUIT: {
            // A short trunk and a round head in three clumps.
            let c = crown_of(h, k);
            let cs = max(FRUIT_CELL_M, px);
            var crown = 1e3;
            for (var i = 0; i < 3; i++) {
                let a = (f32(i) + house_rnd(h, 3u)) * 2.0944;
                let at = c[0] + vec3<f32>(cos(a), 0.25 * f32(i) - 0.25, sin(a)) * c[1] * 0.34;
                crown = min(crown, sd_ball(q - at, c[1] * 0.74));
            }
            let leaf = (leaf_cell(q, cs, salt) - 0.55) * min(cs, 0.9);
            let trunk = max(length(q.xz) - max(0.32 * k, px * 0.4), max(q.y - stem - top * 0.3, -1.0 - q.y));
            // In winter only twigs are left, with light between them.
            let gone = season() == 2 && leaf_cell(q, cs, salt + 5u) > 0.34;
            let d = select(crown - leaf * 0.7, max(crown, 0.0) + 0.3, gone);
            return select(vec2<f32>(trunk, f32(PART_STEM)), vec2<f32>(d * 0.75, f32(PART_LEAF)), d < trunk);
        }
        case GROWN_VINE: {
            // Leaves along two wires, thicker at each stock, on stakes.
            let cs = max(0.45, px);
            let stock = cos(q.x * 6.2832 / 2.25);
            let half = vec3<f32>(len * 0.5, top * 0.5, max(wid * 0.5 * (0.8 + 0.25 * stock), px * 0.5));
            let leaf = (leaf_cell(q, cs, salt) - 0.6) * 0.6;
            let gone = season() == 2 && leaf_cell(q, cs, salt + 5u) > 0.3;
            let wall = select(0.0, 0.3, gone) + (sd_box(q - vec3<f32>(0.0, stem + top * 0.5, 0.0), half * 0.8) - half.z * 0.25 - leaf) * 0.7;
            let to_stake = abs(fract(q.x / 4.5) - 0.5) * 4.5;
            let stake = max(max(2.25 - thin - to_stake, abs(q.z) - thin), max(q.y - stem - top - 0.4, max(-1.0 - q.y, abs(q.x) - len * 0.5)));
            return select(vec2<f32>(wall, f32(PART_LEAF)), vec2<f32>(stake * 0.9, f32(PART_STEM)), stake < wall && px < 0.7);
        }
        case GROWN_STOOK: {
            // Sheaves leaning together: wide foot, pinched band, ears spread above it.
            let y = clamp(q.y / top, 0.0, 1.0);
            let a = atan2(q.z, q.x);
            let waist = mix(1.0, 0.42, smoothstep(0.0, 0.68, y)) + 0.35 * smoothstep(0.68, 1.0, y);
            let lobes = 1.0 + 0.13 * cos(a * 6.0 + house_rnd(h, 4u) * 6.0) * smoothstep(1.2, 0.5, px);
            let d = max(length(q.xz) - wid * 0.5 * waist * lobes, max(q.y - top, -1.0 - q.y));
            return vec2<f32>(d * 0.65, f32(PART_LEAF));
        }
        case GROWN_HAY: {
            let bump = (leaf_cell(q, max(0.7, px), salt) - 0.5) * 0.35;
            let d = sd_ball(q, vec3<f32>(wid * 0.5, top, wid * 0.46)) - bump;
            // The pole it is built round stands out of the top.
            let pole = max(length(q.xz) - thin, max(q.y - top * 1.25, -q.y));
            return select(vec2<f32>(d * 0.7, f32(PART_LEAF)), vec2<f32>(pole, f32(PART_STEM)), pole < d && px < 0.6);
        }
        case GROWN_HOP: {
            // The bine winds up its pole and hangs over at the top.
            let y = clamp(q.y / top, 0.0, 1.0);
            let a = q.y * 1.4 + house_rnd(h, 3u) * 6.3;
            let off = vec2<f32>(cos(a), sin(a)) * 0.18 * wid;
            let r = wid * 0.5 * (0.55 + 0.45 * smoothstep(0.35, 0.95, y));
            let leaf = (leaf_cell(q, max(0.5, px), salt) - 0.55) * 0.6;
            let bine = max(length(q.xz - off) - max(r, px * 0.5) - leaf, max(q.y - top * 0.97, 0.5 - q.y)) * 0.65;
            let pole = max(length(q.xz) - thin, max(q.y - top * 1.06, -1.0 - q.y));
            return select(vec2<f32>(bine, f32(PART_LEAF)), vec2<f32>(pole, f32(PART_STEM)), pole < bine);
        }
        case GROWN_SCARECROW: {
            let pole = max(length(q.xz) - thin, max(q.y - top * 0.85, -1.0 - q.y));
            let arms = max(max(abs(q.y - top * 0.62) - thin, abs(q.z) - thin), abs(q.x) - wid * 0.55);
            // A coat over the crosspiece, its tails and sleeves hanging.
            let sleeve = top * (0.52 + 0.1 * smoothstep(0.2, 0.5, abs(q.x) / wid));
            let hem = select(top * 0.27, sleeve, abs(q.x) > wid * 0.2);
            let coat = max(max(abs(q.z) - max(0.3, px * 0.5), abs(q.x) - wid * 0.46), max(q.y - top * 0.68, hem - q.y));
            let head = length(q - vec3<f32>(0.0, top * 0.79, 0.0)) - top * 0.1;
            let up = q.y - top * 0.87;
            let hat = max(length(q.xz) - top * mix(0.2, 0.09, step(0.09, up)), max(up - top * 0.12, -up));
            var o = vec2<f32>(min(pole, arms), f32(PART_STEM));
            if coat < o.x { o = vec2<f32>(coat, f32(PART_COAT)); }
            if head < o.x { o = vec2<f32>(head, f32(PART_LEAF)); }
            if hat < o.x { o = vec2<f32>(hat, f32(PART_HAT)); }
            return vec2<f32>(o.x * 0.8, o.y);
        }
        case GROWN_FENCE: {
            let gap = len / max(round(len / 4.4), 1.0);
            let to_post = abs(fract((q.x + len * 0.5) / gap + 0.5) - 0.5) * gap;
            let post = max(max(to_post, abs(q.z)) - thin * 1.3, max(q.y - stem, -1.0 - q.y));
            // Two rails; from further off, one.
            let two = min(abs(q.y - stem * 0.82), abs(q.y - stem * 0.42));
            let rail = max(max(select(abs(q.y - stem * 0.7), two, px < 0.5) - thin, abs(q.z) - thin), abs(q.x) - len * 0.5);
            return vec2<f32>(min(post, rail) * 0.9, f32(PART_STEM));
        }
        default: {
            // A straw hive on its stool.
            let skep = max(sd_ball(q - vec3<f32>(0.0, stem, 0.0), vec3<f32>(wid * 0.5, top, wid * 0.5)), stem - q.y);
            let stool = sd_box(q - vec3<f32>(0.0, stem * 0.5, 0.0), vec3<f32>(wid * 0.6, stem * 0.5, wid * 0.6));
            return select(vec2<f32>(stool, f32(PART_STEM)), vec2<f32>(skep * 0.8, f32(PART_LEAF)), skep < stool);
        }
    }
}

// Leafy and heaped things are lit as the rounded whole and not leaf by leaf.
fn grown_normal(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, st: HouseStyle, px: f32) -> vec3<f32> {
    if part != PART_LEAF {
        return n;
    }
    let k = grown_size(st);
    switch grown_sort(st) {
        case GROWN_FRUIT: {
            let c = crown_of(h, k);
            return normalize((q - c[0]) / c[1] + n * 0.35 + vec3<f32>(0.0, 0.25, 0.0));
        }
        case GROWN_VINE: {
            let up = (q.y - h.dims.y * k) / max(h.dims.z * k, 0.1);
            return normalize(vec3<f32>(0.0, clamp(up, 0.2, 1.0), 1.1 * q.z / max(h.dims.x * k * 0.5, px)));
        }
        case GROWN_HAY: { return normalize(vec3<f32>(q.x, q.y * 0.9 + 0.5, q.z)); }
        case GROWN_HOP: { return normalize(vec3<f32>(q.x, 0.5 * h.dims.x, q.z)); }
        default: { return n; }
    }
}

fn grown_paint(q: vec3<f32>, n: vec3<f32>, part: u32, h: HouseF, st: HouseStyle, px: f32) -> Paint {
    let k = grown_size(st);
    let salt = 370u + (h.seed.x & 1023u);
    let sort = grown_sort(st);
    let variety = u32(round(st.age * 15.0));
    let own = leaf_cell(q, max(0.5, px), salt);
    let wood = Paint(MAT_BARK, 0.6 + (own - 0.5) * 0.7, 0.0);
    if part == PART_STEM {
        // Split oak goes silver in the weather.
        return select_paint(wood, Paint(MAT_LITTER, 0.5 + (own - 0.5) * 0.6, 0.0), sort == GROWN_FENCE);
    }
    if part == PART_COAT {
        var dyes = array<u32, 4>(MAT_RUSSET, MAT_WOAD, MAT_MADDER, MAT_LINEN);
        return Paint(dyes[u32(house_rnd(h, 5u) * 3.99)], (own - 0.5) * 0.7, 0.0);
    }
    if part == PART_HAT {
        return Paint(MAT_THATCH, 0.4, 0.0);
    }
    switch sort {
        case GROWN_FRUIT: {
            let c = crown_of(h, k);
            let low = clamp(0.5 - 0.5 * (q.y - c[0].y) / c[1].y, 0.0, 1.0);
            var o = Paint(MAT_BEECH, (own - 0.5) * 1.3 + (house_rnd(h, 7u) - 0.5) * 0.5, 0.2 * low * low);
            // Apples, pears, plums, cherries: a leaf and a fruit to each.
            let sorts = variety & 3u;
            var leaf = array<u32, 4>(MAT_BEECH, MAT_BIRCH, MAT_OAK, MAT_BROADLEAF);
            var fruit = array<u32, 4>(MAT_MADDER, MAT_WELD, MAT_LAVENDER, MAT_CRIMSON);
            o.mat = leaf[sorts];
            let s = season();
            let dot_ = leaf_cell(q, max(0.42, px), salt + 3u);
            if s == 3 && season_third() > 0 && own > 0.3 {
                o.mat = select(MAT_LINEN, MAT_FAIR, sorts == 0u && own > 0.75); // in blossom
                o.tone = 0.1 + (own - 0.6) * 1.2;
            } else if s == 2 {
                o.mat = MAT_BARK;
                o.tone += 0.5;
            } else if s == 1 && own > 0.45 {
                o.mat = MAT_AUTUMN;
            } else if s < 2 && dot_ > 0.87 && st.undone < 0.1 && px < 1.1 {
                o.mat = fruit[sorts];
                o.tone = select(0.5, -0.7, sorts == 2u);
            }
            return o;
        }
        case GROWN_VINE: {
            var o = Paint(select(MAT_BROADLEAF, MAT_BIRCH, (variety & 1u) == 1u), (own - 0.5) * 1.3 + 0.1, 0.0);
            if season() == 1 && own > 0.35 {
                o.mat = select(MAT_AUTUMN, MAT_CRIMSON, (variety & 1u) == 0u);
            }
            if season() == 2 {
                return Paint(MAT_BARK, o.tone + 0.4, 0.0);
            }
            let low = q.y < (h.dims.y + h.dims.z * 0.45) * k;
            if low {
                o.ao = 0.12;
                if own > 0.86 && px < 0.4 && season() < 2 {
                    o = Paint(select(MAT_LAVENDER, MAT_WELD, (variety & 1u) == 1u), -0.4, 0.0); // grapes
                }
            }
            return o;
        }
        case GROWN_STOOK: {
            let y = q.y / (h.dims.z * k);
            // Straw below, a twist round it, ears above.
            let a = atan2(q.z, q.x);
            let straw = hash2(vec2<i32>(i32(floor(a * 5.0)), 2), salt);
            if abs(y - 0.66) < 0.07 && px < 0.5 {
                return Paint(MAT_THATCH, -0.6, 0.1);
            }
            return Paint(select(MAT_BARLEY, MAT_WHEAT, y > 0.6), (straw - 0.5) * 1.1 + 0.2, 0.16 * (1.0 - smoothstep(0.0, 0.4, y)));
        }
        case GROWN_HAY: {
            let y = q.y / (h.dims.z * k);
            let mat = select(MAT_BARLEY, MAT_TURF, own > 0.7);
            return Paint(mat, (own - 0.5) * 0.9 - 0.1, 0.18 * (1.0 - smoothstep(0.0, 0.35, y)));
        }
        case GROWN_HOP: {
            let cones = own > 0.72 && q.y > h.dims.z * k * 0.4;
            return Paint(select(MAT_BROADLEAF, MAT_SPROUT, cones || own < 0.25), (own - 0.5) * 1.2, 0.0);
        }
        case GROWN_SCARECROW: { return Paint(MAT_LINEN, 0.0, 0.0); }
        default: {
            // Coils of straw, and the way in.
            let coil = fract(q.y / max(0.36, px * 2.0)) < 0.5;
            if q.z > 0.0 && abs(q.x) < 0.22 && q.y < h.dims.y * k + 0.35 && px < 0.3 {
                return Paint(MAT_BARK, -1.0, 0.3);
            }
            return Paint(MAT_THATCH, select(-0.2, 0.55, coil), 0.0);
        }
    }
}
