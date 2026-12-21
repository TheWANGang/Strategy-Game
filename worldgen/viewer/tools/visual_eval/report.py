"""Build per-site zoom sheets, rotation sheets, and animated stability GIFs from `--visual-eval`.

Usage:
    python worldgen/viewer/tools/visual_eval/report.py <visual_out_dir>
"""

from __future__ import annotations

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


def build_zoom_sheet(out_dir: Path, preset: str, seed: int, st: dict, font, font_sm) -> Path:
    frames = st["frames"]
    cols = len(frames)
    tile_w, tile_h = 340, 191
    pad = 8
    header_h = 66
    sheet_w = pad + cols * (tile_w + pad)
    sheet_h = header_h + tile_h + 44 + pad
    sheet = Image.new("RGB", (sheet_w, sheet_h), (18, 20, 24))
    draw = ImageDraw.Draw(sheet)

    warns = st.get("warnings", [])
    badge = (72, 188, 108) if not warns else (232, 152, 62)
    draw.text(
        (pad, 8),
        f"ZOOM SHEET  {preset} seed={seed}  site={st['name']}  ({st['x_m']:.0f}, {st['z_m']:.0f} m)",
        fill=badge,
        font=font,
    )
    draw.text(
        (pad, 30),
        "WARNINGS: none" if not warns else "WARNINGS: " + " | ".join(warns[:5]),
        fill=(116, 198, 132) if not warns else (242, 168, 92),
        font=font_sm,
    )

    y = header_h
    for col, fr in enumerate(frames):
        x = pad + col * (tile_w + pad)
        p = out_dir / fr["file"]
        if p.exists():
            im = Image.open(p).convert("RGB").resize((tile_w, tile_h), Image.Resampling.LANCZOS)
            sheet.paste(im, (x, y))
        line = f"[{fr['zoom']}] t2f={fr['tex_to_form_ratio']:.2f} o={fr['orphan_dab_pct']:.1f}% sky={fr['sky_hole_pct']:.1f}%"
        draw.text((x, y + tile_h + 3), line, fill=(212, 218, 226), font=font_sm)

    parts = []
    if st.get("zoom_lum_drift") is not None:
        parts.append(f"zoom_dL={st['zoom_lum_drift']:+.3f}")
    if st.get("pan_diff_pct") is not None:
        parts.append(f"pan_diff={st['pan_diff_pct']:.1f}%")
    if st.get("temporal"):
        tm = st["temporal"]
        parts.append(f"flicker={tm['flicker_pct']:.1f}% dip={tm['contrast_dip_pct']:.1f}%")
    if st.get("physics_alignment"):
        pa = st["physics_alignment"]
        parts.append(
            f"superclose: white={pa['pure_white_water_pct']:.1f}% patchy={pa['shallow_patchiness_ratio']:.2f}x "
            f"dome={pa['water_center_doming_m']:+.2f}m grey_rim={pa['bank_grey_rim_pct']:.1f}% "
            f"frags={pa['river_components']} drho={pa['water_depth_lum_rho']:.2f} flow={pa['river_flow_alignment']:.2f}"
        )
    draw.text((pad, y + tile_h + 21), "  |  ".join(parts), fill=(176, 206, 232), font=font_sm)

    out_path = out_dir / f"{seed}-{st['name']}-zoom.png"
    sheet.save(out_path)
    return out_path


def build_rot_sheet(out_dir: Path, preset: str, seed: int, st: dict, font, font_sm) -> Path | None:
    rot = st.get("rot_frames", [])
    if not rot:
        return None
    zooms = []
    yaws = []
    for r in rot:
        if r["zoom"] not in zooms:
            zooms.append(r["zoom"])
        if r["yaw_deg"] not in yaws:
            yaws.append(r["yaw_deg"])
    rmap = {(r["zoom"], r["yaw_deg"]): r for r in rot}

    tile_w, tile_h = 340, 191
    pad = 8
    header_h = 44
    sheet_w = pad + len(yaws) * (tile_w + pad)
    sheet_h = header_h + len(zooms) * (tile_h + 24 + pad) + pad
    sheet = Image.new("RGB", (sheet_w, sheet_h), (18, 20, 24))
    draw = ImageDraw.Draw(sheet)
    draw.text(
        (pad, 10),
        f"ROTATION SHEET  {preset} seed={seed}  site={st['name']}  ({len(zooms)} zooms x {len(yaws)} angles)",
        fill=(210, 224, 238),
        font=font,
    )

    y = header_h
    for z in zooms:
        for col, yaw in enumerate(yaws):
            x = pad + col * (tile_w + pad)
            r = rmap.get((z, yaw))
            if not r:
                continue
            p = out_dir / r["file"]
            if p.exists():
                im = Image.open(p).convert("RGB").resize((tile_w, tile_h), Image.Resampling.LANCZOS)
                sheet.paste(im, (x, y))
            draw.text(
                (x, y + tile_h + 3),
                f"[{z}] yaw={yaw:.0f}° t2f={r['tex_to_form_ratio']:.2f} o={r['orphan_dab_pct']:.1f}% sky={r['sky_hole_pct']:.1f}%",
                fill=(212, 218, 226),
                font=font_sm,
            )
        y += tile_h + 24 + pad

    out_path = out_dir / f"{seed}-{st['name']}-rot.png"
    sheet.save(out_path)
    return out_path


def save_gif(out_dir: Path, rel_paths: list[str], dst: Path, duration_ms: int = 130) -> Path | None:
    imgs = []
    for rel in rel_paths:
        p = out_dir / rel
        if p.exists():
            imgs.append(Image.open(p).convert("P", palette=Image.Palette.ADAPTIVE, colors=128))
    if len(imgs) < 2:
        return None
    imgs[0].save(dst, save_all=True, append_images=imgs[1:], duration=duration_ms, loop=0)
    return dst


def main():
    if len(sys.argv) < 2:
        print("usage: python report.py <visual_out_dir>")
        sys.exit(2)
    out_dir = Path(sys.argv[1])
    data = json.loads((out_dir / "visual_report.json").read_text(encoding="utf-8"))
    preset = data["preset"]
    seed = data["seed"]
    font = load_font(14)
    font_sm = load_font(12)

    for st in data["sites"]:
        zp = build_zoom_sheet(out_dir, preset, seed, st, font, font_sm)
        rp = build_rot_sheet(out_dir, preset, seed, st, font, font_sm)
        print(f"wrote {zp.name}" + (f", {rp.name}" if rp else ""))
        if st.get("anim_gif_frames"):
            gp = save_gif(out_dir, st["anim_gif_frames"], out_dir / f"{seed}-{st['name']}-anim.gif", duration_ms=140)
            if gp:
                print(f"wrote {gp.name}")
        if st.get("pan_gif_frames"):
            gp = save_gif(out_dir, st["pan_gif_frames"], out_dir / f"{seed}-{st['name']}-pan.gif", duration_ms=140)
            if gp:
                print(f"wrote {gp.name}")


if __name__ == "__main__":
    main()
