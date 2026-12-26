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
| `ledger-text*.ttf` | Laila (medium, bold, regular) | text and numbers |
| `ledger-title.ttf` | Rakkas | titles, the time of year |

They are cut down to Latin letters and have names of their own because the licence asks that of a
changed font. `tools/subset_fonts.py` does this.

## Papers, shelves and trims

These are not files: `dress_sheet` in `src/style.rs` makes them for every dress when the viewer
starts, from its colours (`Dress::palette`), its grain and its trim, which is written there in
letters like the icons.
