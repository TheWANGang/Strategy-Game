"""Makes art/ui/fonts/ledger-*.ttf (see art/ui/README.md).

    npm pack @expo-google-fonts/{alegreya,im-fell-english,im-fell-english-sc,unifrakturcook}
    (unpack each, and put the .ttf files used below into one folder)
    pip install fonttools
    python3 tools/subset_fonts.py <that folder>
"""
import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

FROM = sys.argv[1]
TO = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "art", "ui", "fonts")
LATIN = [*range(0x20, 0x7F), *range(0xA0, 0x100)]
SIGNS = [0x2212, 0x2013, 0x2018, 0x2019, 0x201C, 0x201D, 0x2026, 0x2022]


def replaced_by(font, feature):
    """Which glyph stands in for which when a feature is on."""
    table = font["GSUB"].table
    out = {}
    for record in table.FeatureList.FeatureRecord:
        if record.FeatureTag != feature:
            continue
        for index in record.Feature.LookupListIndex:
            for sub in table.LookupList.Lookup[index].SubTable:
                sub = getattr(sub, "ExtSubTable", sub)
                for old, new in getattr(sub, "mapping", {}).items():
                    out[old] = new if isinstance(new, str) else new[0]
    return out


def make(source, target, name, figures=False):
    font = TTFont(os.path.join(FROM, source))
    if figures:
        lining, tabular = replaced_by(font, "lnum"), replaced_by(font, "tnum")
        for table in font["cmap"].tables:
            for digit in range(0x30, 0x3A):
                if digit in table.cmap:
                    glyph = lining.get(table.cmap[digit], table.cmap[digit])
                    table.cmap[digit] = tabular.get(glyph, glyph)
    options = subset.Options()
    options.layout_features = ["kern"]
    options.name_IDs = ["*"]
    options.hinting = False
    options.notdef_outline = True
    cut = subset.Subsetter(options)
    cut.populate(unicodes=LATIN + SIGNS)
    cut.subset(font)
    for record in font["name"].names:
        if record.nameID in (1, 3, 4, 16):
            record.string = name
        elif record.nameID == 6:
            record.string = name.replace(" ", "")
    font.save(os.path.join(TO, target))


make("Alegreya_400Regular.ttf", "ledger-text.ttf", "Ledger Text", figures=True)
make("Alegreya_700Bold.ttf", "ledger-text-bold.ttf", "Ledger Text Bold", figures=True)
make("Alegreya_400Regular_Italic.ttf", "ledger-text-italic.ttf", "Ledger Text Italic", figures=True)
make("IMFellEnglish_400Regular.ttf", "ledger-title.ttf", "Ledger Title")
make("IMFellEnglishSC_400Regular.ttf", "ledger-caps.ttf", "Ledger Caps")
make("UnifrakturCook_700Bold.ttf", "ledger-initial.ttf", "Ledger Initial")
