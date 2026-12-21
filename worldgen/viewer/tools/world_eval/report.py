"""Build labeled contact sheets, diagnostic strips, and radial PSD plots from `--world-eval` output.

Usage:
    python worldgen/viewer/tools/world_eval/report.py <eval_out_dir>
"""

import json
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont


def load_font(size: int = 14):
    for candidate in (
        "C:/Windows/Fonts/consola.ttf",
        "C:/Windows/Fonts/arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ):
        try:
            return ImageFont.truetype(candidate, size)
        except OSError:
            continue
    return ImageFont.load_default()


def fit_image(path: Path, size: tuple[int, int]) -> Image.Image:
    im = Image.open(path).convert("RGB")
    tw, th = size
    im = im.resize((tw, th), Image.Resampling.NEAREST if im.width <= tw else Image.Resampling.LANCZOS)
    return im


def draw_psd_chart(curve: list[list[float]], beta: float, spike_db: float, spike_k: int, size: tuple[int, int]) -> Image.Image:
    w, h = size
    img = Image.new("RGB", (w, h), (24, 28, 34))
    draw = ImageDraw.Draw(img)
    font = load_font(12)
    margin_l, margin_r, margin_t, margin_b = 46, 16, 26, 30
    draw.text((8, 6), f"PSD  beta={beta:.2f}  spike={spike_db:.1f}dB (k={spike_k})", fill=(220, 226, 234), font=font)
    if len(curve) < 2:
        draw.text((margin_l, h // 2), "no PSD data", fill=(160, 168, 178), font=font)
        return img

    xs = [math.log10(max(p[0], 1.0)) for p in curve]
    ys = [p[1] for p in curve]
    x_min, x_max = min(xs), max(xs)
    y_min, y_max = min(ys), max(ys)
    if x_max - x_min < 1e-6:
        x_max = x_min + 1.0
    if y_max - y_min < 1e-6:
        y_max = y_min + 1.0

    def to_px(lx: float, ly: float) -> tuple[int, int]:
        px = margin_l + int((lx - x_min) / (x_max - x_min) * (w - margin_l - margin_r))
        py = margin_t + int((y_max - ly) / (y_max - y_min) * (h - margin_t - margin_b))
        return px, py

    # Grid lines
    draw.rectangle([margin_l, margin_t, w - margin_r, h - margin_b], outline=(70, 78, 88))
    # Linear fit line
    n = len(xs)
    sx, sy = sum(xs), sum(ys)
    sxx = sum(x * x for x in xs)
    sxy = sum(x * y for x, y in zip(xs, ys))
    denom = n * sxx - sx * sx
    if abs(denom) > 1e-9:
        slope = (n * sxy - sx * sy) / denom
        intercept = (sy - slope * sx) / n
        p0 = to_px(x_min, intercept + slope * x_min)
        p1 = to_px(x_max, intercept + slope * x_max)
        draw.line([p0, p1], fill=(235, 130, 82), width=2)

    pts = [to_px(x, y) for x, y in zip(xs, ys)]
    draw.line(pts, fill=(96, 198, 245), width=2)

    draw.text((margin_l, h - 22), f"log10(k): {x_min:.2f} .. {x_max:.2f}", fill=(160, 168, 178), font=font)
    draw.text((4, margin_t), f"{y_max:.1f}", fill=(160, 168, 178), font=font)
    draw.text((4, h - margin_b - 12), f"{y_min:.1f}", fill=(160, 168, 178), font=font)
    return img


def build_seed_sheet(out_dir: Path, preset: str, s: dict) -> Path:
    seed = s["seed"]
    c = s["correctness"]
    i = s["intrigue"]
    sites = s["sites"]
    font = load_font(14)
    font_sm = load_font(12)

    # Determine available zooms from the first site that has frames.
    zooms = []
    for st in sites:
        for fr in st.get("frames", []):
            if fr["zoom"] not in zooms:
                zooms.append(fr["zoom"])
    if not zooms:
        zooms = []

    tile_w, tile_h = 360, 202
    pad = 8
    header_h = 112
    diag_h = 210
    cols = max(len(zooms), 3)
    rows = len(sites)

    sheet_w = max(pad + cols * (tile_w + pad), 1160)
    sheet_h = header_h + diag_h + (rows * (tile_h + 22 + pad) if rows > 0 and zooms else 0) + pad
    sheet = Image.new("RGB", (sheet_w, sheet_h), (18, 20, 24))
    draw = ImageDraw.Draw(sheet)

    status = s["status"]
    badge_color = (72, 188, 108) if status == "PASS" else (232, 152, 62)
    draw.text(
        (pad, 8),
        f"{preset}  seed={seed}  [{status}]  {s['world_w_km']:.1f}x{s['world_h_km']:.1f} km  gen={s['gen_ms']}ms  eval={s['eval_ms']}ms",
        fill=badge_color,
        font=font,
    )

    sc = c.get("subcell")
    sc_line = (
        f"subcell({sc['lattices_checked']} lat): beach_cliff={sc['subcell_beach_cliff_pct']:.1f}%  "
        f"water_step={sc['subcell_water_step_glitches']}  deep_speck={sc['subcell_deep_water_speckle_pct']:.2f}%"
        if sc
        else "subcell: n/a"
    )
    rings_str = f"rings={c.get('local_ring_anomalies', 0)}({c.get('max_local_ring_score', 0.0):.2f})"
    spikes_str = f"spikes={c.get('isolated_sea_spikes', 0)}"
    riv_dens_str = f"riv_km={c.get('major_river_km_per_100km2', 0.0):.1f}"
    draw.text(
        (pad, 30),
        f"CORRECTNESS: riv_ok={c['river_reach_water_pct']:.1f}%  uphill={c['uphill_river_segments']}  "
        f"d8(terr/riv)={c['terrain_d8_bias']:.2f}/{c['river_d8_bias']:.2f}  "
        f"{rings_str}  {spikes_str}  {riv_dens_str}  |  {sc_line}",
        fill=(212, 218, 226),
        font=font_sm,
    )
    draw.text(
        (pad, 50),
        f"INTRIGUE: psd_beta={i['psd_beta']:.2f}  ring_spike={i['psd_ring_spike_db']:.1f}dB  "
        f"peaks(180/350)={i['prominent_peaks_180m_per_100km2']:.1f}/{i['prominent_peaks_350m_per_100km2']:.1f}  "
        f"strahler={i['max_strahler_order']}(Rb={i['mean_strahler_rb']:.2f})  "
        f"coast_fd={i['coast_fractal_dim']:.2f}  jsd(500m/6km)={i['jsd_500m']:.3f}/{i['jsd_6km']:.3f} ({i['novelty_ratio_6km_500m']:.2f}x)",
        fill=(190, 212, 232),
        font=font_sm,
    )
    if s["warnings"]:
        draw.text((pad, 72), "WARNINGS: " + " | ".join(s["warnings"][:5]), fill=(242, 168, 92), font=font_sm)
    else:
        draw.text((pad, 72), "WARNINGS: none", fill=(116, 198, 132), font=font_sm)

    # Diagnostic row: elev, slope, cover + PSD chart
    y = header_h
    diag_items = [
        (f"{seed}-diag-elev.png", "Elevation + Rivers"),
        (f"{seed}-diag-slope.png", "Slope (G<10 Y<25 O<40 R>40)"),
        (f"{seed}-diag-cover.png", "Rock + Canopy Cover"),
    ]
    diag_w = (sheet_w - pad * 5) // 4
    dx = pad
    for fname, label in diag_items:
        p = out_dir / fname
        if p.exists():
            im = fit_image(p, (diag_w, diag_h - 28))
            sheet.paste(im, (dx, y))
        draw.text((dx, y + diag_h - 22), label, fill=(180, 188, 198), font=font_sm)
        dx += diag_w + pad
    psd_im = draw_psd_chart(
        i.get("psd_curve", []), i["psd_beta"], i["psd_ring_spike_db"], i["psd_ring_spike_k"], (diag_w, diag_h - 28)
    )
    sheet.paste(psd_im, (dx, y))
    draw.text((dx, y + diag_h - 22), "Spectral Decay (low k = macro)", fill=(180, 188, 198), font=font_sm)
    y += diag_h

    # Site rows
    if zooms:
        for st in sites:
            fr_map = {fr["zoom"]: fr for fr in st.get("frames", [])}
            for col_idx, z in enumerate(zooms):
                x = pad + col_idx * (tile_w + pad)
                fr = fr_map.get(z)
                if fr:
                    p = out_dir / fr["file"]
                    if p.exists():
                        sheet.paste(fit_image(p, (tile_w, tile_h)), (x, y))
                    label = (
                        f"{st['name']} [{z}] e={st['elev_m']:.0f}m sl={st['slope_tan']:.2f} "
                        f"pal={fr['palette_colours_5bit']} edge={fr['edge_density']:.2f}"
                    )
                    draw.text((x, y + tile_h + 3), label, fill=(205, 212, 222), font=font_sm)
            y += tile_h + 22 + pad

    out_path = out_dir / f"{seed}-sheet.png"
    sheet.save(out_path)
    return out_path


def main():
    if len(sys.argv) < 2:
        print("usage: python report.py <eval_out_dir>")
        sys.exit(2)
    out_dir = Path(sys.argv[1])
    report_path = out_dir / "report.json"
    if not report_path.exists():
        print(f"missing {report_path}")
        sys.exit(1)
    data = json.loads(report_path.read_text(encoding="utf-8"))
    preset = data["preset"]
    for s in data["seeds"]:
        p = build_seed_sheet(out_dir, preset, s)
        print(f"wrote {p}")


if __name__ == "__main__":
    main()
