# 16. Concave Tiers

## What You Will Do

Most facets are flat: a lap grinds one plane, and the stone stays convex. A
*concave tier* is cut with a shaped *tool* instead — a cylinder, a cone, a
ring, a disc or a sphere — and leaves a groove, a bowl or a dimple. This chapter
covers adding and editing such a tier in the tier table and the inspector, how it
is written on the cutting sheet, how the solid view, the render and the
performance numbers treat it, what each file format keeps of it, and what it
cannot do yet.

## How a Concave Tier Is Written

A concave tier follows the standard notation for fantasy and concave cuts: it is
another tier in the same table, written on *two lines*.

| Column | Line 1 (the facet) | Line 2 (the tool) |
|---|---|---|
| Tier | the tier's name | the tool: `CYL`, `CON`, `CIR`, `DSC` or `SPH` |
| Angle | the facet's angle φ off the girdle plane | the tool's azimuth θ |
| Indices | the index-wheel positions | the displacement `X = …, Y = …, Z = …`, each as a ratio of the girdle width |
| Instructions | your free-text cutting instructions | `D/W =` the tool's diameter over the girdle width, then (for a cone or disc) `angle = …°`, then `reciprocating` or `plunge` |

For example, a cylinder groove at −42° reads:

```
Groove   -42.00 deg ...  indices [0, 2, 4, 6, 8, 10, 12, 14]
CYL                  0.00°   X = 0.000, Y = 0.150, Z = 0.030   D/W = 0.250, reciprocating
```

The girdle width in these ratios is the width W of the finished stone, the same W as in the
sheet's L/W, C/W and P/W (Chapter 36, "How the Cutting Sheet Is Laid Out"): the width of the
flat design before any tool has cut. It is one number for the whole design, whatever stage
the stone is at when a concave tier is cut, so a `D/W` of 0.250 on a stone with a girdle width of 10 mm is a 2.5 mm tool.
The width in millimeters is the design's **Girdle Width** (Chapter 33).

The two lines are one tier: they share one shaded band in every table. Concave
tiers are cut after the flat faceting of their section — at the end of the pavilion
and girdle section, and at the end of the crown, directly above the table.

## Adding a Concave Tier

![The inspector's Tier tab with the blank concave tier form.](../../../../assets/concave_tier_form.png)

Open the menu of **+ Add Tier** in the toolbar of the tier table (the small arrow at the right
end of the button) and choose **Concave Tier**. Or press Ctrl+K, type `concave` and run **Add Concave Tier** (Chapter 19). The inspector opens on its Tier tab with the concave form, blank.
Fill in:

- **Name**, **Angle** and **Indices**: the facet line. The angle is more than 0° and less
  than 90° from the girdle plane, with a minus sign for the pavilion side. Indices are
  typed as in the flat form. A concave tier may not take a flat tier's name, and no tier
  can *meet* it by name.
- **Note**: your own words for the facet line. The sheet prints them. It may stay empty.
- **Cylinder**, **Cone**, **Circle**, **Disc** or **Sphere**: the tool. The sheet writes
  `CYL`, `CON`, `CIR`, `DSC` or `SPH`.
- **Turn**: the azimuth of the tool's axis around the stone, in degrees (θ on the sheet).
  Blank is 0.
- **D/W**: the tool's diameter over the girdle width. It must be more than 0.
- **Position**: three fields, X, Y and Z, for the displacement of the tool as ratios of the
  girdle width. Blank is 0.
- **Tool Angle**: the included angle of a cone or a disc, in degrees. Those two need it;
  for the other tools the field is grayed out.
- **Stroke**: **Back and Forth** strokes the tool (`reciprocating` on the sheet), **One
  Way** plunges it straight in (`plunge`).

Press **Add Concave Tier**. The tier appears in the table, is selected, and the
solid view and the render show the cut.

A field that cannot be used is outlined in red, and the message under the form (also shown
as a toast) starts with the field's name, for example "Turn" or "D/W". A message about the
tier as a whole, for example a tool that does not fit its facet, names no field and
outlines none. Retyping a field clears its outline. The inspector keeps
your draft the same way it does for a flat tier: if you click another row while the
form holds an unapplied change to a saved tier, the change is applied first, in one undo step,
and the other row loads. The form asks whether to keep the draft or load the other row
only for a new tier's draft or a change the design refuses (Chapter 4, "Losing an Unsaved Draft").

## The Concave Rows of the Tier Table

Concave rows come after the flat ones, in the order you authored them. They differ
from a flat row in a few ways:

- Under its indices the row reads *Concave tool* instead of a meet setting. The tool line
  (tool, θ, displacement, D/W, motion) of a saved tier stands in its form, under the heading
  *Sheet Line*.
- The row shows no margin mark: a concave tier has no mast, no solve strategy and no
  critical-angle margin of its own.
- The angle cell is read-only — edit a concave tier's angle in the inspector.
- Pin, Detach, Adopt, Add Anchor and Complete Orbit are not offered, and a click
  with Ctrl or Shift selects the row alone: the multi-select group is made of flat
  tiers.
- **Move Up** and **Move Down** (Alt+Up, Alt+Down), **Duplicate** (Ctrl+D) and **Delete**
  (the Delete key) in the row's menu work.
  A concave tier moves only among the concave rows, because their order is their
  cutting order within a section. Nothing can meet a concave tier, so removing one
  never asks "Remove Anyway?". Each is one Undo step.

Clicking a concave row loads it into the concave form. Selecting a flat row
returns the inspector to the flat form.

Clicking a tool facet in the solid view or the 2D diagram selects its concave
tier: the row is selected, the concave form opens, and every tool facet of that tier
is tinted in both views. Selecting a concave row in the table tints its tool facets
the same way. Hovering a tool facet shows its name, tool code, θ and D/W. A click
with Ctrl or Shift on a tool facet selects the concave row alone, like a click on its
row. While the Slice tool holds an unconfirmed tier, a click selects nothing until
you keep or discard it.

## The Cutting Sheet and the Cutting Order

The text, HTML and PDF cutting sheets and the **Cutting Instructions** page, also for a
library design, print a concave tier as its two lines in one band, with the zebra striping
alternating per tier. Flat tiers print in the usual way. **Copy as Text** on that page puts
each tool line under its facet line.

## The Solid View, the Render and the Numbers

The solid view, the 2D diagram and the render show the stone with every tool's cut
removed. The tool's facets have their own ids, so hover and picking name them.

Rendering a stone with tools:

- **Local rendering.** The Path-Traced renderer follows the local compute setting: the GPU
  kernels trace the tools along with the planes, up to the 128 tool placements a design can hold.
  A render of a concave design is slower than the same design without its tools.
- **Coordinator.** A remote coordinator receives the tools with the scene and traces the
  same stone, so local, remote and combined renders agree.
- The optical metrics (brilliance, windowing, extinction, scintillation, fire),
  the tilt curves and the tilt hover preview are computed on the stone with its
  tools.
- A design the tiers of which do not resolve to tools — a tier that fails
  validation, or more tool placements than the limit — is drawn as its flat stone
  alone, and the tier table's warning badge says why. A half-resolved set of tools
  would be less truthful than none.

## Saving and Exporting

| Format | What it keeps of a concave tier |
|---|---|
| `.psdd` | Everything, exactly. This is the lossless carrier; open it to get your concave tiers back. |
| `.asc` | Two footnotes per tier (the facet line and the tool line), in cutting order. A concave tier is never written as an `.asc` tier. Re-opening the `.asc` alone reads them as ordinary footnotes. |
| `.gcs` | The same footnotes, in the file's footer fields; no tier record. |

**Export Edited .asc...** and, in the Advanced interface, **Export as Gem Cut Studio
(.gcs)...** tell you before writing how many concave tiers cannot be written to this format (the
`.asc` keeps them as footnotes, the `.psdd` file keeps them in full), and ask
**Export Anyway**. A design with no concave tiers is never asked.
In the library, exporting a design whose `.asc` is rebuilt from its stored table
asks the same question, and writes its concave rows as footnotes rather than as flat
tiers.

**Save** writes the `.psdd` file (the library's `.asc` carries the
footnotes) and needs no question: nothing is lost.

## Limitations

- **The Rough Planner fits the carved outline.** It measures a design with concave
  tiers from its carved stone (Chapter 24): the volume, carat and yield, the width,
  length and height, and the outline it places in the rough all come from the
  convex hull of the stone after the tools have cut it, and it draws the tool cuts.
  A tool only removes material, so this outline is never larger than the flat
  stone's. It is smaller only where a tool removes a vertex that sets the outline
  (the manufacturability check warns "the tool cuts away a vertex that sets the stone's width, length or height"); a
  groove or dimple inside the outline changes nothing, and a design without concave
  tiers is measured from its flat stone. A design measured under another rule is
  measured again on the next plan, and a plan that used such a measurement shows a
  note saying so. Concave tiers do not enter the library search as
  geometry, only as a count.
- **The Compare window.** The window of Chapter 14 draws, traces and measures a concave
  stone with its tools. Tracing is on the CPU, so a slow concave side may be traced at a
  lower sample count; the status line says so.
- **One tool, one cut.** A tier's tool is placed once per index, and every placement is
  sized and positioned from the finished flat stone's width W (see "How a Concave Tier Is
  Written"); concave edits never move the stone's width, length or height, which come from
  the flat tiers. If a tool removes a vertex that sets the width (the manufacturability
  check says so), the carved stone is narrower than W, and W stays the flat stone's, as a
  printed diagram's W would.
- **Previews and scoring use the stone with its tools.** The solid view, the **Cut To** slider,
  the pictures of the History tab, the library's previews and tilt curves, the optimizer, Retarget and
  the angle sweep all draw or measure the stone with its tools. A library design with no
  real design file (only an angle table) takes its tools from the table's concave rows,
  which hold each tool at the cutting sheet's rounded precision (angles to two decimals,
  ratios to three), so such a preview can differ from the design file's own by that
  rounding.

## Next Steps

Chapter 11 describes the file formats in full; Chapter 13 covers the solid view,
whose hover and pick work on tool facets; Chapter 9 covers rendering and export.
