"""Contact sheets for `worldgen-viewer --coast-eval`.

Usage: python3 montage.py <eval_dir> <out_dir>
Writes one sheet per site (close / mid / far / plan in a 2x2 grid) and one overview
per seed (the `mid` frame of every site), as PNG.
"""
import collections
import pathlib
import sys

from PIL import Image, ImageDraw

ZOOMS = ["close", "mid", "far", "plan"]


def label(img, text):
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, 8 * len(text) + 10, 18], fill=(0, 0, 0))
    d.text((5, 3), text, fill=(255, 255, 255))


def main(src, dst):
    src, dst = pathlib.Path(src), pathlib.Path(dst)
    dst.mkdir(parents=True, exist_ok=True)
    sites = collections.defaultdict(dict)
    for p in sorted(src.glob("*.ppm")):
        seed, site, zoom = p.stem.split("-")
        sites[(seed, site)][zoom] = p
    by_seed = collections.defaultdict(list)
    for (seed, site), frames in sorted(sites.items()):
        imgs = [Image.open(frames[z]).convert("RGB") for z in ZOOMS if z in frames]
        w, h = imgs[0].size
        sheet = Image.new("RGB", (w * 2, h * 2))
        for k, (z, im) in enumerate(zip([z for z in ZOOMS if z in frames], imgs)):
            label(im, f"{seed} {site} {z}")
            sheet.paste(im, ((k % 2) * w, (k // 2) * h))
        sheet.save(dst / f"{seed}-{site}.png")
        by_seed[seed].append(Image.open(frames["mid"]).convert("RGB"))
        label(by_seed[seed][-1], f"{seed} {site}")
    for seed, imgs in by_seed.items():
        w, h = imgs[0].size
        cols = 2
        rows = (len(imgs) + cols - 1) // cols
        sheet = Image.new("RGB", (w * cols, h * rows))
        for k, im in enumerate(imgs):
            sheet.paste(im, ((k % cols) * w, (k // cols) * h))
        sheet.save(dst / f"{seed}-overview.png")


if __name__ == "__main__":
    main(*sys.argv[1:3])
