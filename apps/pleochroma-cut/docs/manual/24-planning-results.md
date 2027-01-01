# 24. Planning and Reading the Results

## What You Will Do

- Start a plan and follow it while it runs.
- Read a layout, its designs and its cut plan.
- Take a design to the bench.

## Planning

Step 4, **Plan Settings**, sets up what the planner may use and how much it must
leave; the **Plan** block below the steps starts the plan.

- **Designs, up to** — a stepper from 1 to 99, 1 by default: the most *different* designs
  one layout may mix. Set it to 1 and every layout uses a single design (as many stones of it as
  fit best, up to the stone limit below); raise it to let the planner combine a
  large stone of one design with smaller stones of others in the space that is
  left.
- **Stones, up to** — a stepper from 0 to 99: the most stones one layout may hold in all,
  whatever their designs. 0, the default, means no limit (the stepper shows "No limit"): the planner fits as many stones as yield the most weight, one
  stone or dozens, within the losses and the minimum width below. With a limit,
  the planner looks for the heaviest layouts of at most that many stones. It does
  not simply drop stones from a bigger layout, so with fewer stones the pieces,
  and often the stones, are larger. The two limits apply together:
  **Designs, up to** 2 and **Stones, up to** 5 give layouts of at most five
  stones of at most two designs.
- **Candidate designs** — a segmented switch, with the counts in its segments, that
  says which designs the planner may use:
  - "Filter · ‹N›" (Current Filter for screen readers) — only the designs the library's search and
    filters currently show (Chapter 2). This is the default, and the way to use
    only round brilliants, or only designs you can cut on your machine. While a
    "Show in library" filter from the planner is active (see "Library Links"),
    this means exactly those designs.
  - "Library · ‹N›" (Whole Library for screen readers) — every design in the library, except
    entries
    you have flagged as ignored.
  - "‹N› designs excluded", with a **Show** link — not a third choice, but a line under the
    switch that appears as soon as one design is excluded. **Show** opens the
    list of excluded designs inline. An excluded design
    is left out of the filter scope and of the library scope alike, before
    anything is measured, and neither count includes it. Use it for a design that
    keeps winning but that you do not want to cut, such as a plain cube. The
    design stays in the library, in every search and in the preview and tilt
    batches; only the planner leaves it out, and a small "Not Planned" note marks
    its card in the library list.

    To exclude a design, choose **Exclude from Planner** in the ⋯ menu of its
    design card in the expanded layout (the card then says "Left out of future
    plans"), or in the
    right-click menu of its card in the library (Chapter 2). To bring it back,
    press **Show** on the excluded line to unfold the list and press **Restore** next
    to the design, or **Restore All** for every one. **Include in Planner**, in
    the same menu or in the library's, restores one design too. The menu entries in the planner are grayed
    out while a plan runs. The mark is stored in your library, so, unlike the
    planner's inputs, it survives a restart. Excluding or restoring a design
    never changes the layouts on screen: a note tells you to plan again. The mark
    is written in the background, so the window never waits for the library, even
    while an import or a search is using it; a second click that comes before the
    first is saved gets "The last change to the excluded designs is still being
    saved. Try again in a moment." Like the rest of the planner, it works on the
    local library only.

  The counts follow the library while the planner is open, so you do not need to
  reopen it. They are worked out when you choose **Library > Plan Rough...**,
  when the library list has followed a change of its search or filters, each
  time you press **Plan**, after a "Show in library" button, when you switch libraries and
  after a change to the exclusions. **Plan** itself reads the library filter and
  the exclusions afresh when you press it, so a count that is out of date never
  changes what is planned. Counts of a thousand or more are written with
  separators ("Filter · 1,234"), and the segments show the number alone. While the
  counts are being worked out they read "counting...". When
  the library cannot be read they read "not counted". They are counted again with
  the next search of the library, when the planner is opened and when you plan.
  You can plan all the same: **Plan** reads the library afresh.
- **Losses (mm)** — a one-line summary of the four loss settings (*kerf 0.30 ·
  allow. 0.20 · min 1.00*) with an **Edit** link. The line names the rough
  skin too when it is not zero. **Edit** unfolds
  the fields inline (kerf, allowance, skin, minimum width) and folds them away again:
  - **Saw Kerf** — the material lost to the saw blade at every cut.
    Default 0.30 mm. It applies to the sawn layouts; an exact single stone (see
    below) involves no saw cut.
  - **Allowance / Side** — extra material kept on every side of each stone
    for preforming and polishing, so the finished stone is smaller than the piece
    it comes from by twice this amount along each axis. Default 0.20 mm.
  - **Rough Skin** — the outer crust trimmed off every face of the rough
    before any cutting. Default 0.00 mm. A skin that leaves nothing of the rough
    gives "The skin allowance leaves nothing of the rough."
  - **Min Girdle Width** — the narrowest finished stone the planner will
    accept, measured across the stone's smaller horizontal width. Default
    1.00 mm. A rough smaller than this plus the allowances gives no layouts at
    all.

Kerf, allowance and skin cannot be negative and the minimum width must be greater
than 0. Kerf, allowance and skin may not exceed 50 mm and the minimum width may not
exceed 1000 mm; a larger value is refused with a message such as "Kerf must be at
most 50 mm.". Skin plus allowance must leave something of the rough, and a minimum
width larger than the rough gives no layouts.

**Plan** also refuses to start when one saw kerf plus the allowance on both sides of
a stone is more than the rough's smallest side, because no piece could be sawn from
it. The message names the three figures, for example: "The kerf (0.30 mm) and the
allowance on both sides of a stone (0.40 mm) need 0.70 mm, more than the rough's
smallest side (0.50 mm)." Lower the kerf or the allowance, or use a bigger rough.

Press **Plan** (or Ctrl+Enter). **Plan** is grayed out while a scan is being read or
when no material can be weighed, and the reason stands in the button (see Chapter 15, "The Plan
Block"). It takes a size you are still typing. If the rough cannot be planned as it is,
no plan starts and the red line above **Plan** says why; the step it belongs to is
marked with a red dot.

If the layouts on screen are a plan you have not saved, the planner asks before it
throws them away. A question opens at the top of the Layouts tab, "Replace 4
Unsaved Layouts?", with **Replace** and **Keep**. **Replace** starts the plan;
**Keep** (or Esc) leaves the layouts as they are and starts nothing. Layouts you
have saved do not trigger the question, and the amber **Unsaved** badge in the
Layouts header tells you when they are the kind that would.

While the plan runs the Plan block shows **Cancel**, the stage line and a
progress bar. The layouts appear in the Layouts tab when the plan has finished, not
one by one: while it runs, the line under the bar only counts the layouts found so far
and the best weight. **Cancel** is
available at every stage. The layouts from before come back as they were, with
a line above them that says "Planning cancelled."; the stage line reads
"Cancelling..." until the plan has stopped. Esc also cancels a running plan.

### The First Run: Measuring the Designs

To fit a design into a rough the planner needs to know how big the finished stone
is: its footprint, its height, its volume and its convex outline. It gets these by
solving each design's facets into a solid and measuring it, which takes a moment
per design.

The first time a design is used in a plan, that measuring happens and the measurement
is stored in your library database. The progress line reads "Measuring designs
120 / 3,299" while it works. Every later plan reads the stored figures instead,
so it starts straight on the planning stage. If only the outlines are missing from a
design's stored measurement, the line reads
"Measuring design outlines 120 / 3,299 (one-time)". On a
large library the first run over the library scope can take a while; a run over a
small filter measures only those designs.

A few things to know about the stored measurements:

- They are per design, not per plan: they do not depend on the rough, the
  material or any loss setting, so changing those never triggers a re-measure.
- If you cancel while measuring, the designs already measured stay stored, and
  the next run continues from there.
- A design is measured again automatically when its geometry changes: when you
  re-import a design over an existing one, save a design over its library
  entry, or when a mirrored library updates it. If the app itself later changes
  how designs are measured, every stored measurement is treated as missing and
  re-measured once.

After measuring, the stage line steps through the planning stages: "Planning:
pruning designs", "Planning: sizing the pieces", "Planning: cut orders (k of 6
finished)", "Planning: alternatives", "Planning: single-design layouts",
"Fitting single stones: ‹stage› ‹k› / ‹n›" (the stage is *screening*, *exact search* or
*polishing*), "Refining", and
finally "Preparing the layouts...".

### What "Fits" Means

The planner builds its ten layouts from two kinds of layout, ranked together.

**Sawn layouts, one stone per piece.** The rough is sawn the way rough is
actually sawn: cuts always run edge to edge across the whole part, in three
stages. The first cut direction divides the rough into **slabs**, the second
divides each slab into **bars**, and the third divides each bar into **pieces**.
The planner tries all six orders of the three axes. Every saw cut costs one
kerf, and every piece holds at most one stone.

The stone is the design scaled evenly to the largest size that fits inside its
piece less the allowance, with its table facing any of the six rough faces. For
this the planner treats a stone as the smallest box around it: the footprint of
the finished stone (its length and width, measured on the stone's outline
however it is turned about the table) times its height. Stones of different
designs can be mixed in one layout.

- On a *block without cuts* the pieces are boxes inside the block.
- On a *cut block, a cylinder or a pebble* the saw still runs across the
  rough's bounding box, so a piece can be partly air. The stone box must fit in
  the part of the piece that is really rough, less the allowance. A piece that
  sticks out of the rough holds a smaller stone, placed off-center where the
  rough is; a piece entirely outside the rough holds none.

**Exact single stones.** For one stone the planner does better than a box: it
uses each design's real convex outline, turns it freely in every direction,
scales and slides it, and looks for a very good fit: a large copy that lies
entirely inside the rough with the skin and the allowance taken off all round
(the search is a search, not a proof of the best possible fit; see "Limitations, and How to Read the Numbers"). A single stone in a
round or cut rough can therefore sit tilted, with its table not facing any rough
face. To keep this affordable across thousands of designs, the planner first
scores every design coarsely, then searches orientations in detail for a
shortlist of at least 48 of the best-scoring ones and polishes the best of those.

The two kinds of layout are merged and ranked together, so a tilted single stone
can be number 1, with a sawn layout of several stones right behind it. When the
same single design is found both ways, only the heavier of the two is listed.

### Why One Big Stone Often Wins, and Why Several Sometimes Do

A finished stone's weight grows with the *cube* of its size. Cutting a rough in
half along one axis does not give two half-weight stones; it gives two stones
that are each only a fraction of the size, plus you lose a kerf and two more
allowances. On a rough with a roughly even shape, one large stone that fills it
therefore usually weighs more than two or three smaller ones. That is why the top
layout on an evenly shaped rough is often one or two big stones: the planner
places as many stones as weigh the most, and here that is few.

A long, thin rough is the opposite. A single stone must fit inside the
cross-section, so it can only grow as big as the thin sides allow, and the extra
length goes unused. Cutting the rough into several pieces along its length gives
each piece the full cross-section to work with, and several stones of that size
weigh far more than one stone of the same size that leaves most of the rough
behind. On such a rough the top layouts become a row of stones, and the planner
fills what is left at the ends and sides with smaller stones where they add
weight.

A mix of different designs can beat any single design when the rough has an
awkward shape: a broad, shallow stone from one design in one part of the rough
and a slimmer one in another. **Designs, up to** sets how many designs may be
mixed; when the best layout would need more, the planner drops the design that
adds the least weight and plans again until the layout is within the limit.
**Stones, up to** is part of the search itself: every cut order is planned for
its heaviest layout of at most that many stones, rather than a larger layout
being cut down. A small limit on a large rough can leave a piece much bigger
than its stone; the rest is shaped away when you preform the stone.

## The 3D View

The center column shows the rough being modeled, or, once you select a layout, that
layout: the stones inside the rough. Controls float over the picture as glass
overlays:

- **Top left.** The **Rough | Layout** switch (the second segment reads "Layout #n"
  with the number of the selected layout). **Layout** is grayed out until there is a layout;
  press **Plan** first. It shows the selected layout, or the one you looked at last.
- **Top right.** Icon buttons **Front**, **Top**, **Side** and **Reset** (the camera
  presets). While the view is being drawn a small "Drawing the view..." chip also shows here.
- **Top center.** A cyan banner chip, "Click a face — Esc cancels", while
  **Face from View** or an axis pick (**Align to Face**, **Align to Edge**) waits for your click.
- **Bottom bar.** In Rough mode, the hint text and **Cut Faces**; in Layout mode, the
  design legend and the layer toggles (see below); on a 3D scan, the **Problems**
  and **Outline** toggles with their legend (see Chapter 15, "Scans in the View").

**Rough being modeled.** The rough is drawn as a solid. Its own faces are pale
gray and the faces of your cuts are tinted amber while **Cut Faces** is on. The
selected cut is outlined.

**A selected layout.** The stones are drawn as their real designs, each design in
its own color (eight soft colors that repeat), the same color as the dot on
its design card and in the legend. The rough is drawn around them as a faint glass volume with its
edges. The saw pieces are drawn as amber outlines. The bottom bar holds:

- the *design legend*: one entry for each design, with its color dot, the stone
  count and its short name ("17 Oval"). Click an entry to select that design's card in
  the layout's detail and highlight its stones in the view. In a window narrower than 1180 pixels the legend is hidden;
- the layer toggles **Rough**, **Saw** and **Stones**, drawn as toggle segments (icons
  in a narrow window).

The view's controls:

| Control | What it does |
| --- | --- |
| Drag with the left mouse button | Orbit around the rough |
| Mouse wheel | Zoom |
| Double-click on empty space | Reset the view |
| Double-click an edge or a corner, or a face while **Face from View** is on (rough view only) | Add its cut at once |
| **Rough \| Layout** | Show the rough you are modeling, or the selected layout |
| **Front**, **Top**, **Side** | Snap the camera to that view (**Side** looks at the right side) |
| **Reset** | The starting view, from the front-top-right |
| **Cut Faces** (rough view only) | Tint the faces of your cuts |
| **Rough**, **Saw**, **Stones** (layout view only) | Show or hide that layer |
| **Problems**, **Outline** (3D scan only) | Show or hide the problem highlights and the outline ghost |

While you drag the picture, or while the wheel is turning, the view is drawn at
half resolution, and at full resolution again as soon as you let go (after the
wheel has been still for about a tenth of a second). That keeps orbiting smooth
with a lot of stones on screen. A drag that moves less than three pixels before
you release still counts as a click.

Hovering shows what is under the pointer in a glass tooltip card next to it. In the
rough view, that is the edge, corner or face you could cut (*Click to cut the edge
Top-Right*; see Chapter 15, "Clicking in the 3D View"). In the
layout view, hovering a stone shows its design, its weight and size, its axis line
when the rough has a crystal axis, and its place in the
saw plan as the slab, bar and piece number that the cut plan uses (see "The Cut
Plan"; an exact single stone is not sawn and has no such place). Clicking a stone
selects its design card in the expanded layout and outlines all stones of that design;
clicking empty space clears the outline.

When a plan finishes, layout #1 is selected and shown. Click a layout row to
show another one. If you then change the model on the left, the view goes back
to the rough you are editing; the layout rows stay where they are, still
belonging to the model they were planned for, and clicking a row shows its
stones again. The **Rough | Layout** switch takes you between the two at any time.

## Reading the Results

The right column's **Layouts** tab is headed by the summary line, which reads like "10
layouts from 2,431 designs -- 3.2 s", with the number of layouts in the tab's own
label ("Layouts · 10"). Next to the summary is an (i) icon whose tooltip carries
the note that the weights and yields are estimates for a rough that is clean except
for the inclusions you added, after your kerf and allowance, and the line that counts the designs
that were skipped (see "Which Designs Are Skipped"); an amber **Unsaved** badge shows while the
layouts are the kind that the replace question guards. Up to ten layout rows
appear below, ranked by weight. All ten fit in the column at 1280 x 820, so you can compare them at a glance. There are fewer than ten when fewer distinct
layouts are possible, and also when the ranking rule that lets at most three
layouts share one set of designs (see "How the List Is Ranked") leaves fewer. If nothing fits, the column shows "No layout fits: the
rough is too small for the minimum girdle width, or no measured design is small
enough." With no plan yet, the tab shows "No layouts yet" and a sentence that says to describe the rough and press **Plan**.

![The Rough Planner after Plan, with the best layout selected.](../../../../assets/rough_planner_result.png)

When a plan stopped at the time limit, the header also shows the amber
"Stopped at the time limit" badge and **Plan Again with More Time** (see
Chapter 15, "Non-Convex Roughs").

When you opened a saved plan, a slim card above the list says `Saved plan "..." ·
2026-09-30` and offers **Re-Plan** (see Chapter 37, "Opening a Saved Plan").

### The Layout Row

Each row is one layout. It shows:

- a **star**, for saving (see Chapter 37); it has a name for screen readers. Click
  it to star the layout; an amber star means the layout is kept for saving;
- the *rank*, *#1* being the heaviest;
- the *total weight* in carats in bold, for all the stones in the layout together
  (volume × specific gravity ÷ 200, the same figure the yield tools use), with a
  *yield bar* under it that is as long as the layout's weight relative to the
  best layout;
- the *stone count* ("1 stone", "6 stones") and the *yield*: the finished
  stones' volume as a percentage of the modeled
  rough's volume, so a cylinder or a cut block is measured against what is really
  there, not against its box;
- one **dot** for each design used, in the design's color;
- a purple *badge* with the layout's short label where it has one (*Best
  orientation*, "Balanced"). The full label, including "(Unrefined)", is in the
  badge's tooltip.

Click a row to select it: the view shows that layout, and the row expands in place.

### The Expanded Layout

The selected row opens into a detail card, outlined in cyan, with:

- one *design card* for each design used, most stones first (see "The Design Card");
- a status line, when the layout has a note (for example about designs that have
  changed, see Chapter 37, "When the Library Has Changed: The Status Chips");
- four *figures* as a two-column grid: the yield, the number of stones, the saw
  cuts with the kerf loss ("27 cuts · kerf loss ≤ *x.xx* ct": the kerf loss is an upper estimate of the weight
  the saw turns to dust), and the share of the weighed rough ("31.4 % of 94.40 ct weighed", shown when you
  entered a weighed carat). **All figures** opens the full table of metrics (see "The Design
  Card" for the table);
- **Show in Library**, beside **All figures**, narrows the library to the designs of this layout (see "Library Links");
- **Cut Plan**, which folds the sawing instructions in and out (see "The Cut Plan");
- **Open in Editor**, for the layout's first design (see "Library Links");
- with a crystal axis, **Stones**, a fold-open list of the stones inside the card (see
  Chapter 25), which keeps pose, **Re-Fit**, lock, free orientation and reason.

The kerf figure costs each cut with the
cross-section of the part it saws, taken from the rough's bounding box, so it is
overstated for a cut or round rough (hence the ≤). An exact single stone (the second kind
of layout described above) is not sawn, so it has no saw-cuts figure.

### The Design Card

Each design card shows:

- the design's preview image when it has one, otherwise a shape icon in the
  design's color (the same color as the stones in the 3D view);
- *count* × *design name* — for example "17 × Oval Brilliant 02.1", with the
  detail line under it: the weight of each stone and, when the stones of one design
  differ, their weight range and the largest stone's size instead. The size is the box around the stone in the
  rough's own X x Y x Z. The name is a link that selects the design in the
  library, exactly as if you had clicked its card, while the planner stays open;
- a short status chip, only on saved plans (see Chapter 37), with the full
  wording on the line under the name;
- a ⋯ menu with **Open in Editor** (the design opens in the editor with the piece of
  rough its stone comes from, see "Library Links"),
  **Show in Library**, **Exclude from Planner** and the design's own **Orientation Rule...** entry
  (Chapter 25). **Exclude from Planner** keeps
  the design out of every later plan (see "Planning"); the card
  then says "Left out of future plans", and **Include in Planner** in the same menu
  brings the design back. The layouts on
  screen stay as they are and a note tells you to plan again. The entry is grayed
  out while a plan runs, for a design that has been deleted from the library, and
  while a remote library is selected, and **Open in Editor** is grayed out while a
  plan runs and while a remote library is selected;
- the metrics. Clicking anywhere else on the card selects it, which outlines
  the design's stones in the view.

The metrics shown by **All figures**, where a group of stones of unlike size shows each figure as a range:

| Metric | What it says |
| --- | --- |
| **Weight** | "0.62 ct · 29 % of the total", "0.62 ct each ...", or a range "0.48-0.62 ct ...". The percentage is this design's share of the layout's weight |
| **Size** | "L x W x D = 7.10 x 5.10 x 3.40 mm" — in the stone's own terms, not the rough's: length along the stone's long side, width across its short side, depth from table to culet |
| **Ratios** | "L/W 1.39 · D/W 67 %" — the design's proportions: length to width, and depth as a percentage of width |
| **Volume** | The finished stone's volume in mm³ |
| **Orientation** | "table faces Top (+Y)" when the table faces a rough face (Top +Y, Bottom -Y, Right +X, Left -X, Front +Z, Back -Z), or "table tilted 23° from Top" against the nearest face. Different orientations in one group are listed with their counts |
| **Fill** | "stone uses 58 % of its piece": the stone's volume over the volume of its piece where the rough is really there. For an exact single stone, which has no piece of its own, "stone uses 41 % of the model" |
| **Optics** | The design's brilliance, extinction and windowing at zero tilt (table up), from its stored tilt curves, for example "brilliance 71 % · extinction 12 % · windowing 4 % (preview material: Quartz)"; "not generated yet" if the design has no stored curves (Chapter 14 covers generating them) |

### The Cut Plan

Click **Cut Plan** in the expanded layout to fold out the instructions for sawing that
layout; click it again to fold them away. The plan is text, for example:

```
Cut order: slabs across X, bars across Y, pieces across Z (each cut loses 0.30 mm)
Stone sizes are X x Y x Z, in the rough's own axes.
Cut X into 3 slabs: 8.10 / 8.10 / 7.80 mm
Slab 1 (8.10 mm): cut Y into 2 bars: 6.00 / 5.70 mm
  Bar 1 (6.00 mm): no cut along Z (one piece, 9.00 mm)
    Piece 1: Design name, table faces Z, 5.10 x 5.10 x 3.40 mm, 0.62 ct
```

Read it from the top. The first line gives the order of the saw cuts and what each
cut costs. The next lines split the rough into **slabs** with the first cut, each
slab into **bars** with the second, and each bar into **pieces** with the third.
The numbers restart at every level: *Piece 1* is the first piece of its bar, *Bar
1* the first bar of its slab. A stone's place in the plan is its slab, bar and
piece number, and the hover text in the 3D view uses the same three numbers.
*No cut along Y* means that stage leaves the part whole. Every piece then names
the design cut from it, which rough face its table faces, the finished stone's
size along the rough's X, Y and Z, and its weight. The sizes listed for the cuts
are the lengths of the pieces *after* the kerf has been taken out; the layout is
built so that they, the kerfs between them, and the skin add up to the rough's
box exactly. On a cut or round rough the pieces may hold air, and the stone is
smaller than its piece. An exact single stone is not sawn: there are no saw stages to follow, so its
card has no saw cuts line, and its plan does not describe slabs, bars and
pieces. It gives the design and the box around the stone, and the **Orientation**
metric says how the stone sits.

### How the List Is Ranked

The list is ranked by weight only. Equal weights are broken in favor of fewer
stones (fewer cuts, fewer stones to polish). Two layouts with the same designs in
the same numbers are listed once, and at most three layouts may use the same set
of designs, so the list stays varied rather than showing "1 x A", "2 x A" and
"3 x A" one after another. Alongside the best mix of designs, the planner also
looks for the next-best mixes that avoid the design the best one uses most, so
more than one mixed layout can appear. Only layouts within both limits
(**Designs, up to** and **Stones, up to**) are listed.

## Library Links

The planner talks to the library in four ways:

- Click a design name in a layout. The design is selected in the main window,
  as if you had clicked its card. The planner stays open. **Show in Library** in the ⋯ menu of its card does the same.
- **Show in Library** in the open part of a layout narrows the library to the designs of that layout, and
  **Show in Library** in the footer of the Layouts tab to the designs of all the layouts. The library list then shows only those designs under a
  labeled banner, for example *Rough plan · layout #3 (4 designs)* or *Rough plan
  · all 10 layouts (17 designs)*; a plan opened from the Saved Plans tab says `Saved
  plan "Aqua pebble" · layout #2 (3 designs)`. The banner has a **Clear** link that
  restores the full list, and any change to the search box or the filters clears
  it too. Designs that have been deleted from the library are left out, and if
  none is left the planner tells you so.
- While such a banner is active, the filter scope in the planner means exactly
  those designs, and the count next to it says how many.
- **Open in Editor**, in the ⋯ menu of every design card (and as a button in the expanded
  layout, for its first design), opens that design in the editor and hands it the
  piece of rough its stone comes from. The design opens exactly as it does with
  **Load Selected** (Chapter 3): if the open design has unsaved changes, you are
  asked to save, discard or cancel first, and Cancel opens nothing. The main window
  comes to the front at once, on the page it was on, so you can answer that
  question. It shows the Design place with the side panel's Tiers tab when the design has landed; a Cancel leaves
  its page as it was. Once the design
  is on the bench, one undo step makes the piece of rough that the first stone of
  that design comes from the design's preform and sets the design's **Girdle
  Width** to the stone's real width. A
  message names what was applied. The next section describes the piece.

With a remote library selected, all of these, **Open in Editor** included, are
grayed out. The tooltip of the (i) icon in the header of the Layouts tab says why:
"Switch to the local library to open designs from these layouts." They work again as
soon as you switch back to the local library. **Open in Editor** is also grayed out
while a plan runs.

## From a Result to the Bench

The piece that **Open in Editor** hands over is the *planned piece*: the sawn piece
of rough the stone comes from, which is the stone's bounding box plus the kerf and
the allowances, clipped by the rough's own outline wherever that outline reaches
into the box. An exact single stone is not sawn, so its piece is the stone's
bounding box in the rough's axes, clipped the same way. The piece is turned and
moved into the design's own frame and scaled to the design's model units, and it may
have any number of flat sides, while the editor's preform shapes are a Block or a
Cylinder. The **Preform** tab (Chapter 4) shows it as its bounding box in the
number fields, with a note under the shape box, for example: `Planned piece from the
Rough Planner: Saved plan "Aqua pebble", layout 3, stone 1 (14 planes). The fields
show its bounding box; Apply Preform replaces it with the shape above.` The stone
number in the note is that of the first stone of that design in the layout, and
**Apply Preform** replaces the piece with a Block or a Cylinder (**Undo** brings the
piece back). The piece is saved in the design file, so the design reopens with it.
Two things do not
reach the editor: inclusions, which the planner plans around but the editor neither
draws nor checks; and the rough's true scanned surface, because a mesh rough enters
as its convex outline. The stone orientation you chose does reach it: the planned
piece follows it. The orientation stays in the library with the plan, and an exported
plan file carries it (see Chapter 37, "Export and Import"). When the rough's Crystal Axis is set (Chapter 25), the design also gets the
stone's true crystal orientation as its own Crystal Axis, together with the orientation
rule the stone was planned under and its Reason.

## Limitations, and How to Read the Numbers

- **A design's concave tiers are honored, and the fit uses its carved outline.** The
  concave (tool-cut) tiers of [Chapter 16](16-concave-tiers.md) only ever remove
  material from the flat stone. The planner measures a design that has them from the
  carved stone: its volume, carat weight and yield, its width, length and height, and
  the outline it places in the rough all come from the convex hull of the stone after
  the tools have cut it, and the 3D view draws the tool cuts. Because a tool only
  removes material, this outline is never larger than the flat stone's, so a planned
  stone always fits. It is smaller only where a tool removes a vertex that sets the
  outline (the manufacturability check warns about exactly that case); a groove or
  dimple inside the outline changes nothing. A design without concave tiers is
  measured from its flat stone. A design whose concave tiers cannot be resolved (an invalid
  tier, too many placements) is skipped and counted in the plan's note; it is never
  planned as a flat stone. A design whose tools remove the whole stone cannot be
  measured and is left out like one that does not close. When the measuring rule differs
  from the one a stored measurement was made under, the library is measured again on the
  next plan. A plan whose designs were measured under the other rule shows a note saying
  so; it is not reported as changed for that reason alone, and its placements stay valid.
  The shape of the rough itself is covered in Chapter 15, "Non-Convex Roughs".
  An inclusion or crack can be modeled as a closed mesh inside any rough (see
  Chapter 15, "Inclusions"), and stones then keep clear of it.
- **A non-convex rough is checked, not optimized, around its notches.** The planner
  verifies every stone against the mesh and drops or shrinks what reaches into air,
  so near a notch a layout can be a little worse than the best possible one. A
  mesh with more than 200,000 triangles (counted after polygon faces are split) falls back to its convex hull (a smooth scan is refused), as does a
  mesh that crosses itself (it is detected and the note names the place) or one
  whose holes are too big to repair (see Chapter 15, "Non-Convex Roughs").
- **A cylinder and a pebble are approximations, always slightly on the small side.**
  The cylinder is a prism with 64 sides inscribed in the circle, whose volume is
  99.84 % of the true cylinder's (0.16 % less). The pebble is a polyhedron with
  162 faces inside the ellipsoid, whose volume is at least 97 % and less than
  100 % of the ellipsoid's. The planner therefore never plans a stone into material
  that is not there. The first, coarse screening pass of the single stones uses a
  coarser 16-sided cylinder and a 42-face pebble.
- **Several stones use the box model.** In a cut, round or pebble rough, and in a
  plain block too, a layout of several stones treats each stone as the smallest box
  around it, so a round stone is treated as needing a square footprint. Only a
  single stone is fitted with its real outline and free rotation.
- **The saw grid has a limited resolution.** The planner looks for saw positions
  on a grid, and then refines the best layouts by moving their cuts
  continuously. To keep the plan quick and its memory use bounded, the grid has at
  most 48 steps per axis for a plain block and at most 20 per axis for a cut,
  cylindrical or pebble rough, and fewer where the table of pieces would otherwise
  grow too large: a 20 mm cube uses 16 steps per axis. With many small stones the
  pieces are only a few grid steps across, so the layouts found with many stones in
  a shaped rough can be a little worse than the best possible one; the continuous
  refinement of the best layouts recovers part of the difference.
- **The single-stone search is a search.** It screens every design coarsely and
  searches orientations in detail for a shortlist of at least 48, so a design that
  only fits well in an unusual orientation can be missed.
- **The model is only as good as your measurements.** The planner assumes a
  rough that is flawless apart from the inclusions you added, stones that come out
  exactly to their design's proportions,
  and allowances and kerf exactly as you typed them. Real rough has inclusions,
  cracks and color zoning that decide where you actually cut, and each stone
  starts as a preform that you shape before faceting (**Open in Editor** gives the
  editor that piece, see "From a Result to the Bench"). Only the inclusions you add
  are known to the planner (see Chapter 15, "Inclusions"); color zoning and
  any flaw you did not model are not. Calipers and a scale give
  you a few percent of error each. Use the weight check to catch a model that is
  clearly off, treat the weights and yields as an estimate for a rough that is
  clean except for the inclusions you added, after your kerf and allowance (real
  yield also depends on the flaws you did not model and on how closely you follow
  the plan; the (i) note in the Layouts header says the same), use the ranking to
  compare options and choose where to look first,
  and do the final marking-up on the rough itself.

## Which Designs Are Skipped

The planner can only use designs it can measure as a closed solid.

- **Designs known only by their angle table.** Some library entries carry a
  table of angles but no design file to build a solid from. The app can draw an
  approximate stone for them, but its size and volume are not real, so the
  planner does not use them.
- **Designs whose facets do not close on their own.** A design that relies on
  its preform to close the stone would measure as the preform's blank instead of
  the stone, so it is left out. A design that deliberately uses its preform
  as part of the stone is skipped for the same reason.
- **Designs whose file cannot be solved.** The size the library may still hold for
  such a design is not the size of a stone you could cut, so it is not used. The
  summary line says how many there are ("; 2 designs skipped: their design files
  could not be solved").

The planner does not name the skipped designs; the (i) tooltip in the Layouts header
counts them ("12 designs skipped: no usable design file"). If every chosen design is skipped,
the summary says that "none of the ‹N› selected designs has a usable design file" (with a capital N at its start).
Designs that could not be loaded or measured at all are named in the summary line
("; 3 designs could not be measured"), and they are retried on every run, since
nothing is stored for them. A skipped design is not an error, and it never blocks
the plan.

A design you have excluded from planning (see "Planning") is a different
case. It is left out before anything is measured, so it is not counted as skipped,
costs no measuring time, and is not part of the count in that message. Instead the summary line carries the clause "; 2 designs excluded from
planning" ("; 1 design excluded from planning" for one), on every outcome,
including "No layout fits". If every candidate is excluded, **Plan** stops before
it starts and says "Every candidate design is excluded from planning. Restore one
under Candidate Designs, or widen the filter."

## Next Steps

Continue to Chapter 37 to keep a plan, or Chapter 20 to cut the design step by step.
To cut one of the designs the planner suggests,
click **Open in Editor** on its row (see "Library Links"), or load it as in Chapter 3.
