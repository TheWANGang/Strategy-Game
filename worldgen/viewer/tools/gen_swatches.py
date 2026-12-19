"""Seeds the ground swatches in assets/swatches/ from hand-designed cluster stamps.

Each swatch is a 32x32 tileable greyscale PNG. A pixel's grey level is a shade offset
added to the lit ramp index: 0 = -2, 64 = -1, 128 = 0 (base), 192 = +1, 255 = +2.
The renderer samples swatches in world space, one texel per art pixel.

This script only places the stamps below on a tileable blue-noise layout to give an
artist a starting point. Repaint the PNGs by hand in Aseprite (greyscale, 5 levels)
and stop running this script once they have been touched.

    python worldgen/viewer/tools/gen_swatches.py
"""
import os
import random
import struct
import zlib

N = 32
LEVEL = {-2: 0, -1: 64, 0: 128, 1: 192, 2: 255}

# Stamps: rows of characters. '.' = leave, '-' = -1, '=' = -2, '+' = +1, '#' = +2, '0' = base.
STAMPS = {
    # A grass tuft: lit blade tips over a dark root pixel.
    "tuft": ["+.+",
             ".+.",
             ".-."],
    "tuft_small": ["+",
                   "-"],
    "clump": [".++.",
              "+00+",
              "-00-",
              ".--."],
    "dry_tuft": ["+.+",
                 ".-."],
    "bare_streak": ["---.",
                    ".---"],
    "pebble": ["+0",
               "0-"],
    "stone": [".+.",
              "+0-",
              ".--"],
    "ripple": ["++.",
               ".--"],
    "crack": ["+..",
              "-+.",
              ".-+",
              "..-"],
    "ledge": ["++++",
              "----"],
    "drift": ["---"],
    "shrub": [".++.",
              "++++",
              "0000",
              "----"],
    "reed": ["+.",
             "+-",
             "-."],
    "bloom": [".+.",
              "+#+",
              ".-."],
    "puddle": [".--.",
               "-==-",
               ".--."],
    "glint": ["+"],
}

# Per material: list of (stamp, count, min spacing in texels).
RECIPES = {
    "grass": [("clump", 3, 9), ("tuft", 14, 5), ("tuft_small", 10, 3)],
    "steppe": [("bare_streak", 6, 8), ("dry_tuft", 10, 5), ("pebble", 3, 6)],
    "soil": [("stone", 3, 9), ("pebble", 10, 5), ("glint", 4, 4)],
    "sand": [("ripple", 9, 7)],
    "rock": [("crack", 4, 10), ("ledge", 3, 9), ("pebble", 4, 5)],
    "snow": [("drift", 6, 8)],
    "lush": [("shrub", 7, 7), ("tuft", 8, 5)],
    "marsh": [("reed", 14, 5), ("puddle", 2, 12)],
    "heather": [("bloom", 7, 6), ("clump", 3, 9), ("tuft_small", 8, 4)],
    "mud": [("puddle", 4, 10), ("glint", 8, 4)],
}

CHAR = {".": None, "0": 0, "-": -1, "=": -2, "+": 1, "#": 2}


def tor_dist2(a, b):
    dx = min(abs(a[0] - b[0]), N - abs(a[0] - b[0]))
    dy = min(abs(a[1] - b[1]), N - abs(a[1] - b[1]))
    return dx * dx + dy * dy


def make(name, recipe, seed):
    rnd = random.Random(seed)
    grid = [[0] * N for _ in range(N)]
    placed = []
    for stamp, count, spacing in recipe:
        rows = STAMPS[stamp]
        for _ in range(count):
            for _try in range(200):
                p = (rnd.randrange(N), rnd.randrange(N))
                if all(tor_dist2(p, q) >= spacing * spacing * 0.5 for q in placed):
                    break
            else:
                continue
            placed.append(p)
            for y, row in enumerate(rows):
                for x, ch in enumerate(row):
                    v = CHAR[ch]
                    if v is not None:
                        grid[(p[1] + y) % N][(p[0] + x) % N] = v
    return grid


def write_png(path, grid):
    raw = b"".join(b"\x00" + bytes(LEVEL[v] for v in row) for row in grid)

    def chunk(tag, data):
        c = tag + data
        return struct.pack(">I", len(data)) + c + struct.pack(">I", zlib.crc32(c) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 0, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


if __name__ == "__main__":
    out = os.path.join(os.path.dirname(__file__), "..", "assets", "swatches")
    for i, (name, recipe) in enumerate(RECIPES.items()):
        write_png(os.path.join(out, f"{name}.png"), make(name, recipe, 1000 + i))
        print("wrote", name)
