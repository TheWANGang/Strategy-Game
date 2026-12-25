# The interface's art

Used by `src/style.rs`.

## Icons

`icons.txt` holds every icon as 16 by 16 letters, one a pixel, under a list of what colour each
letter is. To add one, draw it at the end of the file and add its name at the end of `Icon` in
`src/style.rs`.

## Typefaces

All are under the SIL Open Font License, whose texts are beside them.

| File | Made from | Used for |
|---|---|---|
| `ledger-text*.ttf` | Alegreya (regular, bold, italic) | text and numbers |
| `ledger-title.ttf` | IM Fell English | the village's name, the day |
| `ledger-caps.ttf` | IM Fell English SC | headings |
| `ledger-initial.ttf` | UnifrakturCook | the first letter of the village's name |

They are cut down to Latin letters, which takes them from 1.2 MB to 0.3 MB, and have names of
their own because the licence asks that of a changed font. egui cannot switch on a font's features,
so in Alegreya the figures that stand on the line and are all equally wide are made the ordinary
ones: numbers under each other line up. `tools/subset_fonts.py` does all this.
