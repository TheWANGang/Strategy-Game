"""Draws art/ui/ambitions.png, the pictures on the ambition cards (src/town/ambitions.rs).

    pip install pillow
    python3 tools/gen_ambitions.py

One picture under another, 48 by 36 pixels each, in the order of `Ambition::ALL`, and last the
hand that holds the cards.
"""
import math
import os

from PIL import Image, ImageDraw

W, H = 48, 36
INK, DARK, WOOD, BARK, TAN = "#2a2436", "#4a3b4a", "#9a6d42", "#6b4a35", "#c79a5b"
GOLD, PALE, RED, DEEP, PEACH = "#e0b54a", "#f6e08a", "#c9503f", "#8e2f35", "#e08f6c"
PINE, LEAF, LIME, CREAM, STONE = "#3d5940", "#87a04a", "#c8d07a", "#fbf6e4", "#d9cfb8"
GREY, SLATE, SEA, SKY, SAND = "#8f857a", "#5c5a70", "#2464a4", "#4aa3d8", "#f0dcae"


class Scene:
    def __init__(self, *sky):
        self.image = Image.new("RGB", (W, H))
        self.d = ImageDraw.Draw(self.image)
        band = H / len(sky)
        for y in range(H):
            for x in range(W):
                at = y / band - 0.5
                n = min(max(math.floor(at), 0), len(sky) - 1)
                # The bands run into each other in a checked row or two.
                near = at - math.floor(at) > (0.8 if (x + y) % 2 else 0.95)
                self.image.putpixel((x, y), tuple(bytes.fromhex(sky[min(n + near, len(sky) - 1)][1:])))

    def box(self, x, y, w, h, fill, edge=INK):
        self.d.rectangle([x, y, x + w - 1, y + h - 1], fill=fill, outline=edge)

    def poly(self, points, fill, edge=INK):
        self.d.polygon(points, fill=fill, outline=edge)

    def line(self, points, fill=INK, width=1):
        self.d.line(points, fill=fill, width=width)

    def dot(self, x, y, r, fill, edge=None):
        self.d.ellipse([x - r, y - r, x + r, y + r], fill=fill, outline=edge)

    def specks(self, points, fill):
        self.d.point(points, fill=fill)

    def hill(self, level, height, swing, shift, fill, edge=None):
        tops = [(x, round(level - height * math.sin((x + shift) / swing))) for x in range(W)]
        self.d.polygon([(0, H)] + tops + [(W - 1, H)], fill=fill)
        if edge:
            self.d.line(tops, fill=edge)

    def house(self, x, y, w, h, roof=TAN, wall=CREAM, lit=GOLD):
        top = max(4, w // 2)
        self.box(x, y - h, w, h + 1, wall)
        for beam in range(x + 3, x + w - 2, 4):
            self.line([(beam, y - h + 1), (beam, y - 1)], WOOD)
        self.poly([(x - 2, y - h), (x + 2, y - h - top), (x + w - 3, y - h - top), (x + w + 1, y - h)], roof)
        self.line([(x + 2, y - h - 2), (x + w - 3, y - h - 2)], BARK)
        self.box(x + w // 2 - 1, y - 3, 3, 4, DARK)
        self.specks([(x + 1, y - h + 2), (x + w - 2, y - h + 2)], lit)

    def tree(self, x, y, r, dark=PINE, light=LEAF):
        self.box(x - 1, y - r, 3, r + 1, BARK)
        self.dot(x, y - 2 * r, r, dark, INK)
        self.dot(x - r // 3, y - 2 * r - r // 3, max(r - 2, 1), light)

    def flag(self, x, y, h, colour, w=9, way=1):
        self.line([(x, y), (x, y - h)], INK)
        end = x + way * w
        self.poly([(x, y - h), (end, y - h), (end - way * 2, y - h + 3), (end, y - h + 6), (x, y - h + 6)], colour)


def full_larder():
    s = Scene(BARK, BARK)
    for x in range(0, W, 8):
        s.line([(x, 0), (x, H)], DARK)
    for y in (12, 23):
        s.box(1, y, W - 2, 3, TAN)
    for x, c in ((4, RED), (11, GOLD), (18, LEAF)):
        s.box(x, 5, 6, 7, c)
        s.box(x + 1, 3, 4, 3, CREAM)
        s.specks([(x + 1, 7), (x + 1, 8)], CREAM)
    s.line([(32, 0), (32, 3)], SAND)
    s.poly([(30, 3), (34, 3), (37, 8), (34, 11), (30, 11), (27, 8)], RED)
    s.specks([(30, 6), (30, 7), (31, 5)], PEACH)
    s.line([(42, 0), (42, 3)], SAND)
    s.dot(42, 6, 3, GOLD, INK)
    for x in (4, 13, 22):
        s.dot(x + 3, 19, 3, SAND, INK)
        s.line([(x + 1, 18), (x + 4, 18)], TAN)
    s.box(33, 16, 11, 7, STONE)
    s.line([(35, 18), (41, 18)], GREY)
    for x, c in ((3, SAND), (15, STONE), (28, SAND)):
        s.poly([(x, 35), (x - 1, 29), (x + 3, 26), (x + 8, 26), (x + 12, 29), (x + 11, 35)], c)
        s.line([(x + 3, 28), (x + 8, 28)], WOOD)
        s.specks([(x + 4, 25), (x + 6, 24), (x + 7, 25), (x + 5, 25)], PALE)
    return s


def old_village():
    s = Scene("#d98a6a", "#f0b27c", PALE, SAND)
    s.dot(37, 11, 4, CREAM)
    s.hill(22, 3, 9, 4, LEAF)
    s.hill(27, 2, 11, 0, PINE)
    s.hill(29, 1, 8, 6, LEAF, INK)
    s.house(3, 28, 13, 7)
    s.house(31, 28, 13, 7)
    s.house(16, 31, 15, 9, TAN)
    for n, (x, y) in enumerate(((27, 11), (28, 9), (27, 7), (29, 5), (30, 3))):
        s.dot(x, y, 1 + n // 3, STONE)
    s.poly([(21, 35), (22, 31), (25, 31), (28, 35)], SAND, TAN)
    return s


def lettered_town():
    s = Scene(DARK, DARK, BARK)
    s.box(3, 3, 14, 17, SKY)
    s.dot(13, 7, 2, CREAM)
    s.line([(10, 3), (10, 19)], WOOD, 1)
    s.line([(3, 11), (16, 11)], WOOD, 1)
    s.box(3, 3, 14, 17, None, WOOD)
    s.box(0, 28, W, 8, WOOD)
    s.line([(0, 31), (W, 31)], BARK)
    s.poly([(9, 30), (11, 19), (23, 21), (23, 32)], CREAM)
    s.poly([(37, 30), (35, 19), (23, 21), (23, 32)], CREAM)
    for y in (22, 24, 26, 28):
        s.line([(12, y), (21, y + 1)], GREY)
        s.line([(25, y + 1), (34, y)], GREY)
    s.box(12, 21, 3, 4, RED, DEEP)
    s.box(40, 18, 4, 11, CREAM)
    s.box(38, 28, 8, 3, GOLD)
    s.dot(41, 12, 5, "#7a5a48")
    s.poly([(41, 9), (43, 14), (42, 17), (40, 17), (39, 14)], GOLD, RED)
    s.specks([(41, 14), (41, 15)], CREAM)
    return s


def old_wood():
    s = Scene(LIME, LIME, LEAF, LEAF)
    for x in (4, 12, 34, 42):
        s.poly([(x, 4), (x + 5, 26), (x - 5, 26)], "#5f7d48", None)
    s.hill(27, 1, 7, 2, PINE)
    for x, y, r in ((6, 30, 5), (42, 30, 5)):
        s.tree(x, y, r)
    s.poly([(20, 32), (22, 18), (26, 18), (28, 32), (32, 34), (16, 34)], BARK)
    s.line([(23, 21), (22, 31)], WOOD)
    s.line([(25, 22), (26, 30)], DARK)
    for x, y, r in ((15, 14, 6), (33, 14, 6), (24, 9, 8), (19, 17, 4), (29, 17, 4)):
        s.dot(x, y, r, PINE, INK)
    for x, y, r in ((15, 13, 4), (33, 13, 4), (24, 9, 6), (20, 14, 4), (28, 14, 4)):
        s.dot(x, y, r, LEAF)
    for x, y, r in ((13, 11, 2), (21, 6, 3), (31, 11, 2)):
        s.dot(x, y, r, LIME)
    s.box(23, 25, 3, 4, INK)
    return s


def great_work():
    s = Scene(SKY, "#8cc4e0", SAND)
    s.hill(31, 1, 9, 0, LEAF, INK)
    s.box(12, 17, 24, 15, STONE)
    s.poly([(10, 17), (24, 9), (37, 17)], SLATE)
    s.box(8, 11, 8, 21, STONE)
    s.poly([(7, 11), (12, 2), (17, 11)], SLATE)
    s.box(32, 15, 8, 17, STONE)
    s.dot(24, 21, 3, SEA, INK)
    s.specks([(24, 21), (23, 20), (25, 22)], GOLD)
    s.poly([(21, 31), (21, 28), (24, 25), (27, 28), (27, 31)], DARK)
    for x, y in ((11, 15), (11, 21), (35, 20), (35, 25), (18, 21), (29, 21)):
        s.box(x, y, 2, 3, DARK, DARK)
    for x in (30, 42):
        s.line([(x, 11), (x, 32)], WOOD)
    for y in (12, 18, 24):
        s.line([(29, y), (43, y)], WOOD)
        s.line([(30, y + 6), (42, y)], TAN)
    s.line([(44, 32), (44, 3), (31, 3)], BARK, 2)
    s.line([(34, 4), (34, 9)], INK)
    s.box(33, 8, 4, 3, GREY)
    return s


def long_line():
    s = Scene(DARK, DEEP, DARK)
    for x in (2, 16, 31, 44):
        s.box(x - 2, 0, 5, 29, STONE)
        s.line([(x - 1, 1), (x - 1, 28)], CREAM)
    s.box(0, 28, W, 8, TAN)
    s.poly([(4, 35), (9, 28), (39, 28), (44, 35)], RED, GOLD)
    for x, y, robe, hair in ((9, 12, SEA, CREAM), (24, 14, PINE, GREY), (38, 17, WOOD, BARK)):
        foot = 32
        s.poly([(x - 2, y + 5), (x + 2, y + 5), (x + 5, foot), (x - 5, foot)], robe)
        s.dot(x, y + 2, 3, PEACH, INK)
        s.line([(x - 2, y), (x + 2, y)], hair, 2)
        s.line([(x + 3, y + 11), (x + 7, y + 10)], PEACH, 2)
    s.line([(4, 13), (4, 32)], GOLD)
    s.dot(4, 12, 1, PALE)
    for x in (17, 31):
        s.line([(x, 22), (x + 2, 22)], GOLD)
        s.dot(x - 1, 22, 1, PALE)
    return s


def full_market():
    s = Scene(SKY, "#8cc4e0", SAND)
    s.house(1, 23, 11, 8, RED)
    s.house(36, 23, 11, 8, RED)
    s.box(0, 24, W, 12, STONE, STONE)
    s.specks([(x, y) for y in range(26, 36, 3) for x in range((y % 2) * 3, W, 6)], GREY)
    for x, colour in ((4, RED), (25, SEA)):
        s.line([(x + 1, 16), (x + 1, 32)], BARK)
        s.line([(x + 17, 16), (x + 17, 32)], BARK)
        s.poly([(x - 1, 17), (x + 2, 10), (x + 16, 10), (x + 19, 17)], colour)
        for n in range(1, 5, 2):
            left = x + 1 + n * 3
            s.poly([(left - 1, 17), (left, 11), (left + 3, 11), (left + 2, 17)], CREAM, None)
        s.box(x - 1, 25, 21, 7, WOOD)
        goods = (GOLD, RED, LEAF) if colour == RED else (CREAM, PEACH, SAND)
        for n, c in enumerate(goods):
            s.dot(x + 3 + n * 6, 23, 2, c, INK)
    s.dot(24, 32, 2, SAND, INK)
    return s


def quiet_hand():
    s = Scene(INK, "#33345a", "#4b5580")
    s.specks([(4, 4), (12, 8), (20, 3), (28, 7), (45, 5), (43, 13), (7, 13), (24, 11)], CREAM)
    s.dot(37, 8, 5, CREAM)
    s.dot(39, 7, 4, "#33345a")
    s.hill(24, 2, 10, 5, SLATE)
    for x, y in ((3, 24), (14, 23), (25, 24), (36, 23)):
        s.house(x, y, 8, 4, DARK, SLATE, PALE)
        s.specks([(x + 2, y - 1), (x + 6, y - 1)], GOLD)
    s.hill(27, 1, 9, 0, PINE, INK)
    s.poly([(12, 35), (14, 28), (34, 28), (36, 35)], BARK)
    s.d.ellipse([13, 25, 35, 31], fill=TAN, outline=INK)
    s.d.ellipse([18, 27, 30, 29], outline=WOOD)
    s.line([(17, 27), (33, 24)], INK, 4)
    s.line([(18, 27), (32, 24)], WOOD, 2)
    s.poly([(30, 20), (35, 19), (37, 27), (32, 28)], GREY)
    s.line([(32, 21), (33, 26)], STONE)
    return s


def open_road():
    s = Scene(SKY, "#8cc4e0", PALE)
    s.dot(24, 13, 5, CREAM)
    s.hill(17, 4, 6, 3, "#7f9fb0")
    s.hill(20, 2, 9, 0, LEAF)
    s.hill(24, 1, 13, 5, "#a3b65a")
    s.poly([(23, 18), (25, 18), (22, 22), (31, 26), (44, 35), (12, 35), (20, 27), (18, 22)], SAND, TAN)
    s.tree(5, 27, 4)
    s.tree(43, 25, 4)
    s.house(33, 20, 7, 3, RED)
    s.poly([(17, 25), (19, 18), (31, 18), (33, 25)], CREAM)
    s.line([(22, 19), (21, 24)], STONE)
    s.line([(27, 19), (28, 24)], STONE)
    s.box(16, 25, 18, 4, WOOD)
    for x in (20, 30):
        s.dot(x, 30, 3, BARK, INK)
        s.dot(x, 30, 1, GOLD)
    return s


def sworn_realm():
    s = Scene(SKY, "#8cc4e0", SAND)
    s.hill(24, 3, 8, 6, "#7f9fb0")
    s.hill(27, 2, 10, 0, LEAF)
    s.poly([(8, 35), (18, 23), (30, 23), (40, 35)], PINE)
    s.line([(24, 24), (24, 2)], BARK, 2)
    s.poly([(14, 4), (35, 4), (35, 17), (30, 21), (24, 17), (19, 21), (14, 17)], RED)
    s.line([(15, 6), (34, 6)], GOLD)
    s.poly([(20, 14), (19, 9), (22, 11), (24, 8), (27, 11), (30, 9), (29, 14)], GOLD, DEEP)
    for x, y, c in ((4, 30, SEA), (12, 33, GOLD), (43, 30, LEAF), (35, 33, CREAM)):
        way = 1 if x < 24 else -1
        s.line([(x, y), (x, y - 12)], INK)
        s.poly([(x, y - 12), (x + way * 7, y - 10), (x, y - 7)], c)
    return s


def five_lands():
    s = Scene(SKY, "#8cc4e0", CREAM)
    for x, top, w in ((36, 3, 12), (45, 7, 10), (28, 10, 9)):
        s.poly([(x - w, 24), (x, top), (x + w, 24)], SLATE)
        s.poly([(x - w // 4, top + 5), (x, top), (x + w // 4, top + 5), (x, top + 7)], CREAM, None)
    s.d.ellipse([16, 16, 34, 34], fill=LEAF, outline=INK)
    s.poly([(0, 24), (W, 22), (W, 36), (0, 36)], "#a3b65a", None)
    s.poly([(0, 21), (9, 21), (13, 28), (9, 35), (0, 35)], SAND, None)
    s.poly([(0, 21), (6, 21), (9, 28), (5, 35), (0, 35)], SEA, None)
    s.line([(1, 25), (4, 25)], CREAM)
    s.line([(2, 30), (6, 30)], CREAM)
    for x, y in ((14, 24), (18, 22), (22, 25), (17, 28)):
        s.poly([(x, y - 9), (x + 3, y), (x - 3, y)], PINE)
    s.line([(9, 34), (17, 32), (26, 33), (32, 29), (30, 25), (36, 20), (35, 15)], INK, 4)
    s.line([(9, 34), (17, 32), (26, 33), (32, 29), (30, 25), (36, 20), (35, 15)], SAND, 2)
    return s


def peacemaker():
    s = Scene("#8cc4e0", CREAM, SAND)
    s.hill(28, 1, 9, 0, LEAF, INK)
    for x, way, c, d in ((8, 1, RED, DEEP), (39, -1, SEA, "#1b4870")):
        s.line([(x - way * 5, 34), (x - way * 5, 3)], INK)
        s.poly([(x - way * 5, 3), (x + way * 5, 5), (x - way * 5, 10)], c)
        s.poly([(x - 7, 15), (x + 7, 15), (x + 7, 24), (x, 32), (x - 7, 24)], c)
        s.poly([(x, 17), (x + 5, 17), (x + 5, 23), (x, 29)], d, None)
        s.line([(x, 17), (x, 29)], GOLD)
        s.line([(x - 5, 21), (x + 5, 21)], GOLD)
    s.poly([(17, 15), (23, 17), (20, 7), (27, 14), (31, 14), (33, 16), (30, 18), (26, 22), (21, 21)], CREAM)
    s.specks([(30, 15)], INK)
    s.line([(33, 16), (34, 16)], GOLD)
    s.line([(33, 17), (34, 20)], PINE)
    s.specks([(33, 19), (35, 19), (33, 21), (35, 21)], LEAF)
    return s


def hand():
    s = Scene(INK)
    s.image = Image.new("RGBA", (W, H))
    s.d = ImageDraw.Draw(s.image)
    skin, shade = "#cf9468", "#a86f4c"
    # The sleeve, its cuff, the palm, and the thumb that lies across the cards.
    s.poly([(5, 35), (9, 28), (33, 28), (38, 35)], SEA)
    s.line([(12, 31), (11, 34)], SKY)
    s.poly([(9, 25), (6, 19), (7, 13), (11, 9), (17, 9), (24, 15), (33, 19), (34, 25)], skin)
    s.line([(24, 24), (32, 24)], shade)
    s.poly([(12, 18), (15, 12), (22, 9), (30, 7), (37, 6), (41, 8), (41, 11), (38, 13), (31, 15), (25, 18), (20, 22)], skin)
    s.line([(12, 18), (20, 22)], skin)
    s.line([(14, 18), (21, 21), (25, 17), (31, 14)], shade)
    s.poly([(36, 7), (40, 8), (40, 10), (36, 10)], SAND, None)
    s.line([(29, 9), (30, 11)], shade)
    s.box(7, 24, 29, 5, CREAM)
    s.line([(9, 27), (33, 27)], STONE)
    return s


ALL = [full_larder, old_village, lettered_town, old_wood, great_work, long_line,
       full_market, quiet_hand, open_road, sworn_realm, five_lands, peacemaker, hand]

sheet = Image.new("RGBA", (W, H * len(ALL)))
for n, draw in enumerate(ALL):
    sheet.paste(draw().image.convert("RGBA"), (0, n * H))
to = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "art", "ui", "ambitions.png")
sheet.save(to)
