# pleochroma-text

The font for text that Pleochroma draws itself.

Text that is drawn into a picture or onto a printed sheet must look the same on every
computer, in the browser and on a phone, so it cannot use the fonts of the machine.
`pleochroma-text` carries one font family, Noto Sans, in two weights. The files are
compiled into the binary. The crate shapes, measures and draws text with them and cuts font
subsets for documents. It depends on no other workspace crate and reads no system font, so
the output is the same on every machine (pixels are equal on one machine and build; zeno
works in `f32`, so they are not promised equal across platforms).

## What it offers

- **`TextRenderer`** — owned by the caller, no global state. It holds the parsed fonts and
  bounded caches of shaped runs and glyph bitmaps, so a frame that draws the same labels as
  the last one neither shapes nor rasterizes (`stats()` counts the work).
  - `shape(text, weight, size) -> Arc<Run>` — glyph ids with positions (kerning and mark
    positioning applied), the advance, the ink box, ascent, descent and cap height, all in
    the unit of `size` (pixels for pictures, points for the sheet). `x` grows to the right,
    `y` downward from the baseline. An empty text and a size that is zero, negative, not a
    number or above `MAX_SIZE` give an empty run.
  - `draw(&run, &mut canvas, x, y, color, clip)` — blends anti-aliased coverage into an RGBA8
    `Canvas` (straight alpha), clipped to `Clip` and the picture. Snapping rule: the origin
    of each glyph is rounded to the nearest whole pixel, halves toward positive infinity; the
    same input gives the same pixels.
  - `subset(weight, &glyph_ids) -> Subset` — a font file that holds only those glyphs plus the
    missing-glyph box (id 0), the old-to-new glyph map and the widths in font units (for the
    `W` array of a PDF; the new glyph id is the CID with Identity-H). `Subset::web_face`
    adds a character map, the `OS/2` table, the layout tables of the font and a `kern` table
    built from the shaper's pair advances, for a browser font face.
  - `has_glyph(char)` — whether the family has a glyph of its own; a character without one is
    drawn as the missing-glyph box, never as a blank or a `?`.
- **`Glyph`** keeps `advance` (shaped) and `nominal_advance` (the font's width, what a PDF
  width table holds); their difference is the kerning. `cluster` is the byte offset in the
  text, for a ToUnicode map.
- **`Weight`** — `Regular` and `Bold`, with `Weight::ALL`.
- **`Weight::font_data`** — the complete font file of a weight (TrueType outlines in an
  OpenType container).
- **`Weight::class`**, **`Weight::postscript_name`** — the weight class and the PostScript
  name the file states for itself.
- **`FAMILY`**, **`FONT_VERSION`** — the family name and version of the files.
- **`LICENSE_TEXT`** — the license of the font files, so an app can show it with its other
  notices.

## The font files

| File | Weight | Bytes | SHA-256 |
|---|---|---|---|
| `fonts/NotoSans-Regular.ttf` | Regular (400) | 431,364 | `f3961a9cde016d41a4879aecda1474d3a36d6bf54fa0e4643de029cc2248b0e8` |
| `fonts/NotoSans-Bold.ttf` | Bold (700) | 432,376 | `87cb2d84472a7d66da659ee47b6cdb9552326e8c128245231f191b6ac72529d9` |
| `fonts/OFL.txt` | license text | 4,374 | `f2095b08bed08b23a6fe26112fcd679a2bee3f002eef077eb05d215ed1051bd8` |

- **Family and version:** Noto Sans, version 2.015, copyright 2022 The Noto Project Authors.
- **Source:** the font repository of the Noto project,
  `https://github.com/notofonts/notofonts.github.io`, commit
  `265bd13935d6ceead9fd47043e435612dccb7efa`, files
  `fonts/NotoSans/unhinted/ttf/NotoSans-Regular.ttf`,
  `fonts/NotoSans/unhinted/ttf/NotoSans-Bold.ttf` and `fonts/LICENSE` (stored here as
  `OFL.txt`). The files are unchanged copies.
- **Why the unhinted files:** hinting instructions are only read by a rasterizer that
  applies them, and they add about 200 KB per weight.
- **Coverage:** 2,965 characters per weight. Basic Latin, Latin-1, Latin Extended-A and
  Extended-B, Cyrillic and its supplement, and the combining marks are complete; Greek has
  121 of the 144 positions of its block. There are no Arabic, Hebrew, Chinese or Japanese
  glyphs.
- **Embedding:** the files state no embedding restriction.

## License

The Rust code is under the MIT license of the workspace. The font files are under the
SIL Open Font License 1.1 (`fonts/OFL.txt`). That license allows shipping the fonts with a
program and embedding them in documents. It asks that the copyright line and the license
text travel with every copy, and it forbids selling the fonts by themselves.

## Replacing the font files

The tests read the files themselves: they check that each file is whole, that it states
the family, weight and version named in `src/lib.rs`, that it may be embedded, and that the
letters the apps need have glyphs. After replacing a file, update `FONT_VERSION` and the
table above, then run the tests.

```sh
cargo test -p pleochroma-text
```
