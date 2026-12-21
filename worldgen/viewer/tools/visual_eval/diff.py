"""Build per-site Before / After / 3x-Delta side-by-side comparison sheets from two `--visual-eval` runs.

Usage:
    python worldgen/viewer/tools/visual_eval/diff.py <before_dir> <after_dir> [out_dir]
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont


def load_font(size: int = 13):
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


def make_diff_heatmap(im_a: Image.Image, im_b: Image.Image) -> tuple[Image.Image, float]:
    a = np.asarray(im_a, dtype=np.float32)
    b = np.asarray(im_b, dtype=np.float32)
    diff = np.abs(b - a)
    mean_l1 = float(diff.mean() / 255.0 * 100.0)
    # 3x amplified perceptual difference over a dimmed grayscale reference of `after`.
    gray = (0.2126 * b[..., 0] + 0.7152 * b[..., 1] + 0.0722 * b[..., 2]) * 0.22
    mag = np.clip(diff.max(axis=-1) * 3.0, 0.0, 255.0)
    out = np.zeros_like(b)
    out[..., 0] = np.clip(gray + mag * 1.0, 0.0, 255.0)
    out[..., 1] = np.clip(gray + mag * 0.55, 0.0, 255.0)
    out[..., 2] = np.clip(gray + np.maximum(mag - 140.0, 0.0) * 0.9, 0.0, 255.0)
    return Image.fromarray(out.astype(np.uint8)), mean_l1


def main():
    if len(sys.argv) < 3:
        print("usage: python diff.py <before_dir> <after_dir> [out_dir]")
        sys.exit(2)
    before_dir = Path(sys.argv[1])
    after_dir = Path(sys.argv[2])
    out_dir = Path(sys.argv[3]) if len(sys.argv) >= 4 else after_dir / "ab_diff"
    out_dir.mkdir(parents=True, exist_ok=True)

    rep_a = json.loads((before_dir / "visual_report.json").read_text(encoding="utf-8"))
    rep_b = json.loads((after_dir / "visual_report.json").read_text(encoding="utf-8"))
    sites_a = {s["name"]: s for s in rep_a["sites"]}
    seed = rep_b["seed"]
    preset = rep_b["preset"]

    font = load_font(14)
    font_sm = load_font(12)
    want_zooms = ["superclose", "vclose", "close", "mid"]
    tile_w, tile_h = 360, 202
    pad = 8
    label_h = 22
    header_h = 74

    for sb in rep_b["sites"]:
        name = sb["name"]
        sa = sites_a.get(name)
        if not sa:
            continue
        fa_map = {f["zoom"]: f for f in sa["frames"]}
        fb_map = {f["zoom"]: f for f in sb["frames"]}
        zooms = [z for z in want_zooms if z in fa_map and z in fb_map]
        if not zooms:
            continue

        sheet_w = pad + len(zooms) * (tile_w + pad)
        sheet_h = header_h + 3 * (tile_h + label_h + pad) + pad
        sheet = Image.new("RGB", (sheet_w, sheet_h), (18, 20, 24))
        draw = ImageDraw.Draw(sheet)

        draw.text(
            (pad, 8),
            f"A/B VISUAL DIFF  {preset} seed={seed}  site={name}  (Top: BEFORE | Mid: AFTER | Bot: 3x Delta)",
            fill=(130, 214, 158),
            font=font,
        )
        pa_a = sa.get("physics_alignment") or {}
        pa_b = sb.get("physics_alignment") or {}
        if pa_a and pa_b:
            draw.text(
                (pad, 30),
                f"WATER/BANK DELTA: white {pa_a.get('pure_white_water_pct', 0):.1f}% -> {pa_b.get('pure_white_water_pct', 0):.1f}%  |  "
                f"patchy {pa_a.get('shallow_patchiness_ratio', 0):.2f}x -> {pa_b.get('shallow_patchiness_ratio', 0):.2f}x  |  "
                f"grey_rim {pa_a.get('bank_grey_rim_pct', 0):.1f}% -> {pa_b.get('bank_grey_rim_pct', 0):.1f}%  |  "
                f"depth_rho {pa_a.get('water_depth_lum_rho', 0):.2f} -> {pa_b.get('water_depth_lum_rho', 0):.2f}  |  "
                f"flow_align {pa_a.get('river_flow_alignment', 0):.2f} -> {pa_b.get('river_flow_alignment', 0):.2f}",
                fill=(186, 214, 238),
                font=font_sm,
            )
        wb = sb.get("warnings", [])
        draw.text(
            (pad, 50),
            "AFTER WARNINGS: none" if not wb else "AFTER WARNINGS: " + " | ".join(wb[:5]),
            fill=(116, 198, 132) if not wb else (242, 168, 92),
            font=font_sm,
        )

        for col, z in enumerate(zooms):
            x = pad + col * (tile_w + pad)
            fa = fa_map[z]
            fb = fb_map[z]
            pa_img = before_dir / fa["file"]
            pb_img = after_dir / fb["file"]
            if not (pa_img.exists() and pb_img.exists()):
                continue
            ima_full = Image.open(pa_img).convert("RGB")
            imb_full = Image.open(pb_img).convert("RGB")
            im_diff_full, l1_pct = make_diff_heatmap(ima_full, imb_full)

            ima = ima_full.resize((tile_w, tile_h), Image.Resampling.LANCZOS)
            imb = imb_full.resize((tile_w, tile_h), Image.Resampling.LANCZOS)
            imd = im_diff_full.resize((tile_w, tile_h), Image.Resampling.LANCZOS)

            y0 = header_h
            sheet.paste(ima, (x, y0))
            draw.text(
                (x, y0 + tile_h + 3),
                f"BEFORE [{z}] t2f={fa['tex_to_form_ratio']:.2f} sky={fa['sky_hole_pct']:.1f}%",
                fill=(196, 188, 184),
                font=font_sm,
            )

            y1 = y0 + tile_h + label_h + pad
            sheet.paste(imb, (x, y1))
            draw.text(
                (x, y1 + tile_h + 3),
                f"AFTER  [{z}] t2f={fb['tex_to_form_ratio']:.2f} sky={fb['sky_hole_pct']:.1f}%",
                fill=(158, 224, 174),
                font=font_sm,
            )

            y2 = y1 + tile_h + label_h + pad
            sheet.paste(imd, (x, y2))
            draw.text(
                (x, y2 + tile_h + 3),
                f"3x DIFF [{z}] mean_dRGB={l1_pct:.2f}%",
                fill=(236, 192, 132),
                font=font_sm,
            )

        dst = out_dir / f"{seed}-{name}-ab.png"
        sheet.save(dst)
        print(f"wrote {dst}")


if __name__ == "__main__":
    main()
