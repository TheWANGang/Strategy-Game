//! Render diagnostic maps of a generated world as PPM images.
//!
//! ```text
//! cargo run --release --example atlas -- <out_dir> [preset] [seed] [size]
//! ```
//!
//! Writes `relief.ppm`, `rock.ppm`, `soil.ppm`, `climate.ppm`, `habitat.ppm` and
//! `landform.ppm`, each shaded with the same hillshade so they line up.

use std::fs;
use std::io::Write;
use std::path::Path;

use worldgen::generate_world;
use worldgen::grid::WorldGrid;
use worldgen::landscape::{Habitat, Landform};
use worldgen::types::{WorldParams, WorldPreset};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().cloned().unwrap_or_else(|| "atlas".into());
    let preset = args
        .get(1)
        .and_then(|p| WorldPreset::parse(p))
        .unwrap_or(WorldPreset::Continents);
    let seed = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    let size: Option<u32> = args.get(3).and_then(|s| s.parse().ok());
    let mut params = WorldParams::from_preset(preset, seed, 4);
    if let Some(s) = size {
        params.width = s;
        params.height = s;
    }
    params.wrap_x = false;
    // TORUS=<metres per cell>: a world that wraps both ways, with planet-like climate bands.
    if let Some(m) = std::env::var("TORUS").ok().and_then(|m| m.parse::<f32>().ok()) {
        params.wrap_x = true;
        params.wrap_y = true;
        params.metres_per_cell = m;
    }
    if let Some(c) = args.get(4) {
        params.climate = worldgen::types::ClimateRegime::parse(c).unwrap_or(params.climate);
    }
    let world = generate_world(&params);
    let g = &world.grid;
    for p in &g.places {
        println!("place: {} at {},{}", p.kind.as_str(), p.x, p.y);
    }
    fs::create_dir_all(&out).expect("create out dir");
    let shade = hillshade(g);

    write(&out, "relief", g, &shade, |i| {
        let e = g.elevation_m[i];
        if g.is_land(i) && g.bathymetry_m[i] > 0.0 {
            return [70, 140, 215];
        }
        if !g.is_land(i) {
            let d = (g.bathymetry_m[i] / 600.0).min(1.0);
            lerp3([70, 130, 180], [20, 40, 90], d)
        } else {
            let t = (e / 1400.0).clamp(0.0, 1.0);
            if t < 0.5 {
                lerp3([110, 150, 90], [200, 185, 130], t * 2.0)
            } else {
                lerp3([200, 185, 130], [245, 245, 240], (t - 0.5) * 2.0)
            }
        }
    });
    write(&out, "rock", g, &shade, |i| {
        if !g.is_land(i) {
            return water(g, i);
        }
        match g.rock[i] {
            0 => [214, 150, 150], // granite
            1 => [150, 120, 160], // schist
            2 => [90, 90, 100],   // basalt
            3 => [215, 160, 90],  // sandstone
            4 => [170, 200, 230], // limestone
            5 => [245, 245, 230], // chalk
            _ => [120, 150, 110], // shale
        }
    });
    write(&out, "soil", g, &shade, |i| {
        if !g.is_land(i) {
            return water(g, i);
        }
        // Hue: acid (red) to lime-rich (blue); dark = waterlogged; light = dry.
        let b = g.soil_base[i] as f32 / 255.0;
        let wet = g.drainage[i] as f32 / 4.0;
        let c = lerp3([200, 90, 60], [80, 140, 210], b);
        let c = lerp3(c, [40, 60, 40], wet * 0.7);
        if g.deposit[i] == 1 {
            [150, 120, 70] // peat
        } else {
            c
        }
    });
    write(&out, "climate", g, &shade, |i| {
        if !g.is_land(i) {
            return water(g, i);
        }
        // Warmth (growing season) vs water balance.
        let warm = ((g.warm_month_c[i] - 4.0) / 18.0).clamp(0.0, 1.0);
        let wet = (g.moisture[i]).clamp(0.0, 1.0);
        let dry_warm = lerp3([90, 110, 200], [230, 200, 90], warm);
        lerp3(dry_warm, [40, 140, 80], wet * 0.8)
    });
    write(&out, "landform", g, &shade, |i| {
        if !g.is_land(i) {
            return water(g, i);
        }
        Landform::from_u8(g.landform[i]).debug_colour()
    });
    write(&out, "habitat", g, &shade, |i| {
        Habitat::from_u8(g.habitat[i]).debug_colour()
    });

    // Legend + histogram.
    let mut counts = vec![0usize; 64];
    for &hb in &g.habitat {
        counts[hb as usize] += 1;
    }
    let mut legend = String::new();
    for (k, &c) in counts.iter().enumerate() {
        if c > 0 {
            let hb = Habitat::from_u8(k as u8);
            let [r, gg, b] = hb.debug_colour();
            legend.push_str(&format!(
                "{:>3} {:<28} {:>7}  #{r:02x}{gg:02x}{b:02x}\n",
                k,
                hb.name(),
                c
            ));
        }
    }
    fs::write(Path::new(&out).join("habitat.txt"), &legend).expect("write legend");
    print!("{legend}");
}

fn water(g: &WorldGrid, i: usize) -> [u8; 3] {
    let d = (g.bathymetry_m[i] / 300.0).min(1.0);
    lerp3([90, 150, 200], [25, 45, 100], d)
}

fn hillshade(g: &WorldGrid) -> Vec<f32> {
    let w = g.width;
    let mut s = vec![1.0; g.len()];
    for y in 0..g.height {
        for x in 0..w {
            let i = y * w + x;
            let e = |dx: i32, dy: i32| {
                g.step(x, y, dx, dy)
                    .map(|(nx, ny)| g.elevation_m[ny * w + nx].max(0.0))
                    .unwrap_or(g.elevation_m[i].max(0.0))
            };
            let gx = (e(1, 0) - e(-1, 0)) / 200.0;
            let gy = (e(0, 1) - e(0, -1)) / 200.0;
            // Light from the north-west.
            let nl = (1.0 + gx * 1.0 + gy * 1.0) / (1.0 + gx * gx + gy * gy).sqrt();
            s[i] = (0.35 + 0.65 * nl.clamp(0.0, 1.6)).clamp(0.3, 1.35);
        }
    }
    s
}

fn lerp3(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
    ]
}

fn write(out: &str, name: &str, g: &WorldGrid, shade: &[f32], f: impl Fn(usize) -> [u8; 3]) {
    let mut buf = Vec::with_capacity(g.len() * 3 + 32);
    write!(buf, "P6\n{} {}\n255\n", g.width, g.height).expect("header");
    for (i, &sh) in shade.iter().enumerate() {
        let c = f(i);
        let s = if g.is_land(i) { sh } else { 1.0 };
        for ch in c {
            buf.push((ch as f32 * s).clamp(0.0, 255.0) as u8);
        }
    }
    fs::write(Path::new(out).join(format!("{name}.ppm")), buf).expect("write ppm");
}
