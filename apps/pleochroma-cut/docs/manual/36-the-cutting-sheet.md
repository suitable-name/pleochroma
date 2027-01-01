# 36. The Cutting Sheet and Other Exports

## What You Will Do

- Export the cutting sheet or the diagram.
- Read the order and the labels of its rows.
- Read the corner each tier is cut to.

![The cutting instructions of a design as the app shows and exports them.](../../../../assets/cutting_instructions.png)

Three further exports live in the command bar's **File** menu. The
cutting instructions come in two formats, one menu item each:

- **Export Cutting Sheet (HTML)...** writes a single, self-contained web
  page: the standard cutting-instructions template, then additional
  information the template has no room for. The page prints on US Letter
  paper exactly like the PDF, and after the template it adds an
  *Additional information* part on its own page: the four views as shaded
  renderings at print resolution, the Orientation block of the crystal
  axis, a table of the masts and the carat estimate (the weight). The save
  dialog proposes `<name>_cutting_sheet.html`.
- **Export Cutting Sheet (PDF)...** writes the standard template only, as
  a PDF ready to print: one US Letter page for a typical design (the
  pavilion and crown lines continue on a further page when they do not
  fit on the first). The save dialog proposes `<name>_cutting_sheet.pdf`.
  A PDF is not written for a design that does not close to a solid, since
  its drawings would be empty.
- **Export Diagram (PNG)...** writes the crown/pavilion/profile drawing as
  its own standalone, print-quality image (about 1800×720 pixels, roughly
  150 DPI at A4 landscape width). It is one wide picture with the three
  panels side by side, not the four views of the sheet.

Both cutting sheets follow the template: a header, the facet counts, the
size ratios and the design data on the left, four line drawings of the
stone beside them, your comments, and then the pavilion and crown lines of
every tier in cutting order. The next section describes each block. Each
save dialog offers its own file type, and the name you give still decides
the format: a name ending in `.pdf` typed in the HTML dialog writes a PDF,
and a name without `.pdf` in the PDF dialog gets it added. The exports
always re-solve the design fresh rather than reusing a cached solve.

All three show "Cannot build a cutting sheet: ..." / "Cannot draw this
design: ..." if the design does not currently solve, and a success toast
naming the file's path otherwise. None is affected by the not-closed-solid
confirmation (Chapter 11, "Confirming a Save When the Design Is Not a Closed Solid") — a design that does not solve at all has nothing to
draw, rather than something to stamp a warning header onto.

## How the Cutting Sheet Is Laid Out

The sheet follows the standard cutting-instructions template, in the HTML
page and in the PDF alike. The header and the three data blocks form a
column on the left, with the four drawings in a two-by-two grid beside it;
the comments and the pavilion and crown lines run across the page below. A
value with nothing to print reads `-` rather than a guess.

- **Header.** The design's title is the heading, over a heavy rule. If the
  design has no title the heading reads "Cutting instructions". Under it
  come the subtitle (when one is given), then the designer and the date
  side by side; an empty one leaves its place blank. The title comes from
  the design's file details, the title, designer, shape and notes stored in
  its `.psdd` file (as they were when the design was opened or last
  saved, so save after you change them in the library). When a file
  detail is empty, the sheet falls back to the `.asc` header lines of the
  design: the first line that does not start with "by" is the title, and a
  line starting with "by " gives the designer. A design opened from a plain
  `.asc` file has only those header lines. The date is the month and year of
  the export, such as "October 2026", taken from your computer's clock when
  you export. Nothing else on the sheet depends on the clock.
- **Facet Data.** How many facets (left) and how many tiers (right) the
  stone has in the pavilion, the girdle and the crown, and the totals. A
  tier with no index list is one facet; any other tier counts one facet for
  each index. A
  concave tier counts one facet for each place the tool is used, on the side
  of the stone it belongs to. The culet counts as a pavilion facet. When the
  design has a table, the crown reads `32+1`: the crown facets, plus the
  table.
- **Size Data.** The six ratios you can check against a printed diagram, to
  three decimals: L/W, H/W, V/W³, P/W, C/W and P/C. They are the same figures
  the status bar and the yield report show (W is the width of the stone), and
  P/C is the pavilion depth over the crown height. A dash means the design
  does not measure (it does not close, or it has no girdle to take the crown
  and pavilion from).
- **Design Data.** Five rows. "RI range" gives the design's refractive-index
  range when one is stated, else the design's own index with its material, for
  example "1.540 (Quartz?)" — a question mark means the material is a guess from
  the index, not a name you set. Whoever stated the range decides how it prints,
  and the material always stays on the row (see "The RI Range Row" below). "Size range" gives
  the size range in millimeters when one is given, else the girdle width
  you set, else `-`. Then the symmetry ("8-fold, mirror" or "8-fold"), the
  index gear ("96 Index") and the shape.
- **Views.** Four line drawings in a two-by-two grid: crisp facet outlines
  with each facet's code, and the index wheel around the crown and the
  pavilion. Top left is "down +Z", the crown seen from above; top right
  "down +X", the side (the profile); bottom left "down -Y", the end, the side
  view turned a quarter turn; bottom right "down -Z", the pavilion seen from
  below. The labels use the stone's own axes, with Z along the axis of the
  stone. A facet too small to hold its code gets the code outside the
  stone, where there is room, with a thin leader line to the facet. In a
  crowded view some of those outside labels are left out, but never a
  tier's last one: every tier keeps at least one label in each view it can
  be seen in, so even the smallest tier can be found on the drawing.
- **Comments.** Your comment lines, centered across the page: the design's
  notes and its `.asc` footnotes. The block is left out when there are none.
- **Pavilion and Crown.** One line per tier in cutting order, on alternating
  gray bands: the tier's code, its angle (`40.00°`), its index list and its
  instruction ("Meet P1, P2, G1"; see "Meet Points on the Sheet" below for
  what it promises). The girdle lines are in the Pavilion
  section, and the Crown section ends with the table ("T", "Table"). A
  concave tier keeps its tool line ("CYL", `+10.00°`, the displacement, the
  tool's size) under its facet line on the same band. When the lines do not
  fit on the first page of the PDF they continue on the next, under the
  section's name and "(continued)".

Index lists print index 0 as the gear's tooth count, as the template does:
`96-24-48-72` on a 96-tooth gear. Other positions keep two digits (`08`).

The HTML page's *Additional information* part lists each tier's code, name
and mast (in millimeters too when a girdle width is set, with the
cheater offset when a tier has one, and a concave tier's tool in
millimeters), then the girdle width and the carat estimate.

The plain-text version of the sheet has the same blocks in the same order
under plain headings, without the four drawings.

## How the Cutting Sheet Is Ordered and Labeled

The sheet lists the tiers in the order they are cut, and that one order is
the same everywhere in the app: the cutting sheet, Cutting mode (Chapter 20),
the Cut To slider (Chapter 13) and a Build This Design lesson (Chapter 22) all
follow it. The plain-text version of the sheet follows the same rules.

- **Order.** The pavilion tiers and the girdle tiers come first, then the
  crown tiers, and the table is always last. Inside each part the tiers keep
  the order of the tier table, so a design stored in any order prints in the
  same cutting order. A concave tier (Chapter 16) is cut after the flat tiers
  of its side, so its row comes after them.
- **A tier that meets a later tier.** A facet cannot meet a facet that is not
  cut yet, so a tier that meets a facet listed lower in the same part of the
  table moves to just after the last facet it meets. If tiers meet each other
  in a circle, or the facet it meets is on the other side of the girdle, the
  tier keeps its place in the table.
- **Codes.** Each row is labeled with the tier's code: P1, P2, ... for the
  pavilion, G1, G2, ... for the girdle, C1, C2, ... for the crown, T for the
  table and Culet for the culet. The codes are numbered separately for each
  letter, in the order the tiers are cut, so P and G count on their own even
  when they alternate (P1, P2, G1, G2, P3). A concave tier carries on the
  count of its side: after the flat tiers P1 and P2, a concave pavilion tier
  is P3. The code at the start of each tier row in the tier table (Chapter 3) shows the same codes.
- **Instruction.** The text on each row starts with the tier's own name when
  it is more than an old-style name such as 1 or A: *Crown Main: Meet P1, P2*.
  A tier that meets named facets prints the codes of those facets, in the order
  its Meets box lists them. A note recorded in an imported `.asc` file is
  printed exactly as the designer wrote it.
- **Your note.** The note you wrote in the **Note** field on the Tier tab for
  an existing tier (Chapter 4) follows the instruction in your own words. The
  Cutting Instructions show it in their notes column too. An `.asc` export
  does not hold it.
- **A tier placed at a depth.** A tier with no meets of its own (set to a
  depth, as every tier of an imported `.asc` file is) gets its instruction
  from the stone as it is when the tier is cut, in the official template's
  words:
  - the first girdle tier says "Set stone size.";
  - pavilion mains that end in one point say "Cut to centerpoint.", unless
    they already reach corners of the stone cut so far (then they say
    "Meet ..." like any other tier);
  - the first crown tier, where it reaches the girdle, says
    "Set girdle width.";
  - in a design whose only crown tier is the table (pavilion mains, girdle,
    table), the table, where it reaches the girdle, says "Set girdle width.";
  - the table says "Set table size." when the stone cut so far has no corner
    a table could reach: the crown's facets meet only in one point on the
    axis and at the girdle;
  - a pavilion tier cut after the girdle but before the stone has any
    corner, whose facets reach that girdle, says "Set girdle line." (a
    design cut girdle first);
  - every other tier names the earlier tiers whose corner it is cut to
    ("Meet P1, G1");
  - a tier whose facets reach no corner of the stone cut so far prints
    only its depth too ("Cut to depth 2.81 mm."); the verdict's Checks,
    not the sheet, name such tiers;
  - a tier cut while the stone has no corner yet (the first tier, for
    example) prints its depth ("Cut to depth 2.18 mm.").

  Without a girdle width the depths are mast readings: "Set to mast
  depth 0.6700". A `.asc` export
  writes "Set stone size." on the same girdle tier. The next section says
  what each of these asks of the cutter.
- **Index lists.** Positions are written with dashes and two digits each:
  96-08-16-24. A position between two teeth keeps two decimals (03.50), and a
  tier with no index list shows a single dash.

## Meet Points on the Sheet

The meet column tells the cutter where to stop. "Meet P1, G1" means: when
you cut this tier, its facets reach a corner that is already on the stone,
a point where facets of P1 and G1 meet. Cut until the new facet just
touches that corner, then stop. The sheet names only a point that is there
at that moment, on the stone cut so far, with every row above already cut.
It never names a corner that appears only once later tiers are cut, because
a cutter cannot cut to a point that is not there yet. A facet counts as
reaching a corner when it passes within 0.005 % of the stone's size of it
(0.0005 mm on a 10 mm stone), which is loose enough for the five-decimal
masts of older GemCad files.

Some rows have no corner to cut to:

- *The anchors* fix a dimension of the stone instead of reaching a point.
  "Set stone size." is the girdle that sets how large the stone is; "Cut to
  centerpoint." is the tier whose facets meet in one point on the axis, at
  the culet or at the top of a crown that closes to a point; "Set girdle
  width." is the first crown tier (or the table, when there is no other),
  cut until the girdle is as wide as you want; "Set table size." is a table
  cut until it is as wide as you want, on a crown with no corner for it to
  meet; "Set girdle line." is the first pavilion tier of a design cut girdle
  first, cut until it reaches the girdle and leaves the girdle line where
  you want it. You cut each one to the dimension you want; the tiers after
  it meet the corners it makes. A real meet point wins over the centerpoint:
  when the tier whose facets end in the centerpoint already reaches corners
  of the stone cut so far, its row names those corners instead of "Cut to
  centerpoint.", as the pavilion mains of Cam's Portuguese do ("Meet P2,
  P3"), and the centerpoint forms by itself.
- *The first tier*, or any tier cut while the stone has no corner yet, has
  nothing to meet. Its row prints its depth: "Cut to depth 2.18 mm.".
- *A tier with no meet point* prints only its depth, as the first tier
  does: "Cut to depth 2.81 mm.". When you cut it, none of its facets reaches a corner of the stone cut so
  far, so nothing on the stone tells you when to stop. Set its depth by
  measurement: with your machine's depth stop or mast reading, or by
  measuring the stone, cut to the depth printed. A small error here moves
  the corners it makes, so expect the meets of the tiers after it to need a
  little adjusting by eye. Without a girdle width the row gives the mast
  reading instead: "Set to mast depth 0.6700". The row stays short on
  purpose: a floating design would otherwise repeat "No meet point" on
  nearly every row. The verdict (Chapter 5) lists these tiers.

A row whose Meets box names facets ("Meet P1, P2", set in the tier form)
prints those names, and a note recorded in an imported `.asc` file prints
as the designer wrote it; the sheet does not reword either.

**Two shorter wordings.** Where a tier's meet is simply a point the cutter can find
without a list of codes, the sheet says so:

- "Meet P1 at centerpoint" (no full stop). A tier that meets a corner of the stone
  cut so far prints this when every point its facets pass through lies on the axis of
  the stone. Crown tiers that close on an apex get the same wording. The tier that is
  the centerpoint itself keeps "Cut to centerpoint.". If one facet of the tier also
  passes through a point off the axis, the tier keeps the plain list of codes.
- "Cut to level girdle." A crown or pavilion tier (not a girdle tier, not the table,
  not an anchor) prints this when all of its facets end on the girdle line that the
  earlier tiers set on that side: the lower line for a pavilion tier, the upper line for
  a crown tier, all at one height. It applies only when the finished stone has a level
  girdle and the tier is not one of those that cut into it. A tier that cuts into the
  girdle keeps its "Meet ..." list, and the Check (Chapter 5) speaks. A design with
  no level girdle gets no such row.

Both only replace the words of a row that already had a list of codes. A tier you gave
a Meets list by hand, and a note recorded in an imported `.asc` file, keep your own
words. Sentences end with a full stop ("Cut to centerpoint.", "Set stone size.", "Cut to
level girdle."); lists of meets do not ("Meet P1, G1, P2", "Meet P1 at centerpoint").

**Pentalume, re-issued.** The meet-point re-issue of Pentalume prints these rows: P1 "Cut to
centerpoint.", G1 "Set stone size.", P2 "Meet P1 at centerpoint", G2 "Meet P1, G1, P2"
(a girdle tier keeps its list), P3 "Cut to level girdle.", C1 "Set girdle width.", C2 and
C3 "Cut to level girdle.", and the table "Meet C1, C3".

**An example.** In the first Pentalume design, P2 and P1 share a corner on the
finished stone, but that corner appears only after P2 is cut. When P2 is cut,
its facets pass 0.12 mm from the nearest corner of the stone cut so far (on a
10 mm stone), so a cutter following a "Meet P1" row could stop anywhere along
the P1 edge. The sheet therefore prints only P2's depth ("Cut to depth ..."),
and the verdict lists P2 among the tiers with no meet point.

**Snapping the depths to meet points.** A tier with no meet point is a
Check in the verdict (Chapter 5), and its **Snap to Meets** fix moves the
depth of each such tier onto the nearest corner of the stone cut so far,
when that corner is within 2 % of the stone's size (0.2 mm on a 10 mm
stone). It walks the tiers in cutting order, so a tier it has moved is
already in place when the next one is judged. Only a tier set by an
explicit depth (a tier whose Meets reads **Exact Scale Value**, which the
Advanced interface offers, as every tier of an imported `.asc` file is) moves; the anchors never do, and no angle or index changes.
A tier whose nearest corner is farther away keeps its depth, and the
verdict keeps listing it.

The nearest corner is not always the one the designer meant, and the new
depths can cut small tiers away. In the Pentalume design the only corner near P2
when it is cut is the culet, so the snap takes P2 down to the culet and cuts all the
facets of P3 and C3 away. The fix names such tiers before it runs
and refuses only a result that breaks the stone (it no longer solves or
closes, the girdle is lost or much thinner, or the table or culet ends up on the wrong
side of the girdle). Look at the stone and the optics afterwards, and undo
if it is not what you want (Chapter 5).

The command-line tool does the same with a limit you choose, and writes the
result as a new design file:

```
pleochroma-cli snap-meets design.psdd --dry-run
pleochroma-cli snap-meets design.psdd --max-move 0.15 --out snapped.psdd
```

It prints one line for each tier it moved, with the old and the new mast,
the facets the new depths cut away, then the tiers that still have no meet
point:

```
P2  0.7662 -> 0.7598  (moved 0.03 mm, now meets P1, G1)
Cut away by the snap: P3 (all 10 facets) and C3 (3 of 10 facets)
Still no meet point: T (0.83 mm off)
```

`--max-move` is in mm and needs the design's girdle width;
`--max-move-fraction 0.05` gives the limit as a share of the stone's size
instead (the default is 0.02, that is 2 %). `--dry-run` only reports and
writes nothing. The tool refuses a result that breaks the stone, as the fix
does (exit code 2, nothing written). It ends with exit code 0 when every
tier but the anchors meets a point and nothing was cut away, and with 4
when some tier still has none or facets were cut away (the new file is
written all the same). `pleochroma-cli snap-meets --help` lists every
option.

## The RI Range Row

The sheet's "RI range" row in the Design Data block follows the design's **RI range**
field, which sits in the Design Settings panel (Chapter 6, "The RI Range Field"). The
cutting sheet has no export dialog of its own, so the export stays one click. Whoever
stated the range decides how it prints, and the material always stays on the row:

| The field says | The row reads |
|---|---|
| Off (the default when the file states no range) | `1.768 (Sapphire)` |
| From File | the range as the file states it, for example `1.70 to 2.15 (Sapphire 1.768)` |
| Type | the range as you typed it, for example `1.58 and up (Sapphire 1.768)` or `1.54 to 1.80 (Sapphire 1.768)` |
| Pleochroma estimate | the traced range, labeled as an estimate, for example `1.58 and up (Pleochroma estimate; Sapphire 1.768)` |

A range stated in the file is never replaced silently. The estimate is written from the
design as it is when the sheet is written; if it is not computed yet, the export shows
"Computing the RI range..." with **Export Without Range**, which writes the sheet without it,
and **Cancel Export**, which writes no sheet.
The estimate may show an upper end as well ("1.58 to 2.31") once the app counts it as
reliable; until then the sheet gives the lower end followed by "and up". The value is
long, so the PDF, the HTML page and the text sheet all break it before the parenthesis
into two lines.

The geometric hint of Chapter 6 ("Pavilion needs RI 1.50 or more") is never printed
on a sheet: it holds only for light entering through the table.

## Next Steps

Continue to Chapter 20 to read the same steps one page at a time on the screen.
