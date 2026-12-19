//! CLI runner for the experimental world generator.
//!
//! Exports raw terrain binaries (`terrain.bin`, `terrain_summary.bin`) and `world.json`,
//! and prints a diagnostic report. Performs no rendering or simulation.

use std::path::PathBuf;
use std::time::Instant;

use worldgen::export::write_world;
use worldgen::generate_world;
use worldgen::types::{WorldParams, WorldPreset};

fn print_usage() {
    eprintln!(
        "Usage: worldgen [options]\n\
         \n\
         Options:\n\
           --preset <name>    archipelago | continents | inland-sea | frontier | all (default: continents)\n\
           --seed <u64>       base RNG seed (default: 42)\n\
           --players <u32>    starting nations to validate (default: 4)\n\
           --width <u32>      raster width (default: 512)\n\
           --height <u32>     raster height (default: 256)\n\
           --out <dir>        output directory (default: out)\n\
           --no-write         run and print stats without writing files\n\
           --help             show this message"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut preset_arg = "continents".to_string();
    let mut seed: u64 = 42;
    let mut players: u32 = 4;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut out_root = PathBuf::from("out");
    let mut no_write = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_usage();
                return;
            }
            "--preset" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    preset_arg = v.clone();
                } else {
                    eprintln!("missing value for --preset");
                    std::process::exit(2);
                }
            }
            "--seed" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u64>().ok()) {
                    Some(v) => seed = v,
                    None => {
                        eprintln!("invalid value for --seed");
                        std::process::exit(2);
                    }
                }
            }
            "--players" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u32>().ok()) {
                    Some(v) if v >= 1 => players = v,
                    _ => {
                        eprintln!("invalid value for --players");
                        std::process::exit(2);
                    }
                }
            }
            "--width" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u32>().ok()) {
                    Some(v) if v >= 64 => width = Some(v),
                    _ => {
                        eprintln!("invalid value for --width (>= 64)");
                        std::process::exit(2);
                    }
                }
            }
            "--height" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u32>().ok()) {
                    Some(v) if v >= 64 => height = Some(v),
                    _ => {
                        eprintln!("invalid value for --height (>= 64)");
                        std::process::exit(2);
                    }
                }
            }
            "--out" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    out_root = PathBuf::from(v);
                } else {
                    eprintln!("missing value for --out");
                    std::process::exit(2);
                }
            }
            "--no-write" => no_write = true,
            other => {
                eprintln!("unknown argument: {other}");
                print_usage();
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let presets: Vec<WorldPreset> = if preset_arg.eq_ignore_ascii_case("all") {
        WorldPreset::all().to_vec()
    } else if let Some(p) = WorldPreset::parse(&preset_arg) {
        vec![p]
    } else {
        eprintln!("unknown preset: {preset_arg}");
        print_usage();
        std::process::exit(2);
    };

    for preset in presets {
        let mut params = WorldParams::from_preset(preset, seed, players);
        if let Some(w) = width {
            params.width = w;
        }
        if let Some(h) = height {
            params.height = h;
        }
        let t0 = Instant::now();
        let world = generate_world(&params);
        let elapsed = t0.elapsed();
        let m = &world.manifest;
        let s = &m.stats;
        let v = &m.validation;

        println!(
            "=== {} (seed={} -> chosen={}, attempt={}, {:.0}ms) ===",
            preset.as_str(),
            seed,
            m.chosen_seed,
            v.attempt,
            elapsed.as_secs_f64() * 1000.0
        );
        println!(
            "  Size: {}x{} (summary {}x{}, wrap_x={})",
            params.width, params.height, m.summary_width, m.summary_height, params.wrap_x
        );
        println!(
            "  Land: {:.1}% (target {:.1}%), elev [{:.0}m, {:.0}m], plates={}, basins={} (lakes={})",
            v.land_fraction_actual * 100.0,
            params.land_fraction * 100.0,
            s.elevation_min_m,
            s.elevation_max_m,
            m.plates.len(),
            m.basins.len(),
            s.lake_count
        );
        println!(
            "  Rivers: {} cells, {} estuaries, {:.1}% drain to water/edge",
            s.river_cells, s.estuary_cells, s.river_drains_to_ocean_pct
        );
        println!(
            "  Features: {} harbours, {} river mouths, {} inland hubs, {} straits, {} passes, {} sea zones",
            s.harbour_count,
            s.river_mouth_count,
            s.inland_hub_count,
            s.strait_count,
            s.pass_count,
            s.sea_zone_count
        );
        println!(
            "  Network: {} routes, {} candidate canals",
            s.route_count, s.canal_candidate_count
        );
        println!(
            "  Validation: {} (viable={}, connected={}, chokes={}, spread={:.2}/{:.2})",
            if v.passed { "PASS" } else { "WARN" },
            v.viable_starts,
            v.all_starts_connected,
            v.has_choke_points,
            v.fairness_spread,
            v.fairness_tolerance
        );
        for w in &v.warnings {
            println!("    ! {w}");
        }
        println!(
            "  Resources (cells): food={} timber={} stone={} iron={} coal={} oil={}",
            s.resource_cell_counts.food,
            s.resource_cell_counts.timber,
            s.resource_cell_counts.stone,
            s.resource_cell_counts.iron,
            s.resource_cell_counts.coal,
            s.resource_cell_counts.oil
        );

        if !no_write {
            let dir = out_root.join(format!("{}-{}", preset.as_str(), seed));
            if let Err(err) = write_world(&dir, &world.grid, &world.manifest) {
                eprintln!("failed writing {}: {err}", dir.display());
                std::process::exit(1);
            }
            println!("  Wrote: {}", dir.display());
        }
    }
}
