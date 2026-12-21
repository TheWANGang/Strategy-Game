"""Before/after sheets for two `--coast-eval` runs on the same sites.

Usage: python3 compare.py <before_dir> <after_dir> <out_dir> [zoom ...]
One PNG per site: a row per zoom (default close, mid, plan), before left, after right.
"""
import pathlib
import sys

from PIL import Image, ImageDraw


def label(img, text):
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, 8 * len(text) + 10, 18], fill=(0, 0, 0))
    d.text((5, 3), text, fill=(255, 255, 255))


def main(before, after, out, zooms):
    before, after, out = map(pathlib.Path, (before, after, out))
    out.mkdir(parents=True, exist_ok=True)
    sites = sorted({p.stem.rsplit("-", 1)[0] for p in after.glob("*.ppm")})
    for site in sites:
        rows = []
        for z in zooms:
            pair = []
            for tag, d in (("before", before), ("after", after)):
                p = d / f"{site}-{z}.ppm"
                if p.exists():
                    im = Image.open(p).convert("RGB")
                    label(im, f"{site} {z} {tag}")
                    pair.append(im)
            if len(pair) == 2:
                rows.append(pair)
        if not rows:
            continue
        w, h = rows[0][0].size
        sheet = Image.new("RGB", (w * 2, h * len(rows)))
        for r, (a, b) in enumerate(rows):
            sheet.paste(a, (0, r * h))
            sheet.paste(b, (w, r * h))
        sheet.save(out / f"{site}.png")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:] or ["close", "mid", "plan"])
