"""Build labeled visual-analysis contact sheets from `--visual-eval` output.

Usage:
    python worldgen/viewer/tools/visual_eval/report.py <visual_out_dir>
"""

import json
import sys
from pathlib import Path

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


def main():
    if len(sys.argv) < 2:
        print("usage: python report.py <visual_out_dir>")
        sys.exit(2)
    out_dir = Path(sys.argv[1])
    data = json.loads((out_dir / "visual_report.json").read_text(encoding="utf-8"))
    font = load_font(14)
    font_sm = load_font(12)

    sites = data["sites"]
    tile_w, tile_h = 310, 174
    pad = 8
    header_h = 68
    cols = 5
    sheet_w = pad + cols * (tile_w + pad)
    sheet_h = header_h + len(sites) * (tile_h + 44 + pad) + pad
    sheet = Image.new("RGB", (sheet_w, sheet_h), (18, 20, 24))
    draw = ImageDraw.Draw(sheet)

    status = data["status"]
    badge = (72, 188, 108) if status == "PASS" else (232, 152, 62)
    draw.text(
        (pad, 8),
        f"VISUAL EVAL  {data['preset']} seed={data['seed']}  [{status}]  {data['width']}x{data['height']}  {data['elapsed_ms']}ms",
        fill=badge,
        font=font,
    )
    warns = data.get("warnings", [])
    w_txt = "WARNINGS: none" if not warns else "WARNINGS: " + " | ".join(warns[:4])
    draw.text((pad, 32), w_txt, fill=(242, 168, 92) if warns else (116, 198, 132), font=font_sm)

    y = header_h
    for st in sites:
        for col, fr in enumerate(st["frames"][:cols]):
            x = pad + col * (tile_w + pad)
            p = out_dir / fr["file"]
            if p.exists():
                im = Image.open(p).convert("RGB").resize((tile_w, tile_h), Image.Resampling.LANCZOS)
                sheet.paste(im, (x, y))
            line = (
                f"{st['name']}[{fr['zoom']}] t2f={fr['tex_to_form_ratio']:.2f} "
                f"o={fr['orphan_dab_pct']:.1f}% sky={fr['sky_hole_pct']:.1f}%"
            )
            draw.text((x, y + tile_h + 3), line, fill=(212, 218, 226), font=font_sm)

        pa = st.get("physics_alignment")
        tm = st.get("temporal")
        parts = []
        if st.get("zoom_lum_drift") is not None:
            parts.append(f"zoom_dL={st['zoom_lum_drift']:+.3f}")
        if st.get("pan_diff_pct") is not None:
            parts.append(f"pan_diff={st['pan_diff_pct']:.1f}%")
        if tm:
            parts.append(f"flicker={tm['flicker_pct']:.1f}% dip={tm['contrast_dip_pct']:.1f}%")
        if pa:
            parts.append(
                f"macro: white={pa['pure_white_water_pct']:.1f}% patchy={pa['shallow_patchiness_ratio']:.2f}x "
                f"dome={pa['water_center_doming_m']:+.2f}m grey_rim={pa['bank_grey_rim_pct']:.1f}% "
                f"frags={pa['river_components']} drho={pa['water_depth_lum_rho']:.2f} flow={pa['river_flow_alignment']:.2f}"
            )
        draw.text((pad, y + tile_h + 21), "  |  ".join(parts), fill=(176, 206, 232), font=font_sm)
        y += tile_h + 44 + pad

    out_path = out_dir / f"{data['seed']}-visual-sheet.png"
    sheet.save(out_path)
    print(f"wrote {out_path}")


if __name__ == "__main__":
    main()
