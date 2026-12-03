# 3. Loading a Design into the Editor and Understanding the Tier List

## What You Will Do

This chapter gets a design open in the editor and explains every part of a
row in the tier list, so the numbers on screen make sense before you touch
anything.

The editor described in this chapter and Chapters 4–8 is the **Tiers** tab of the
side panel in the **Design** place: the command bar, the design settings, the
tier list and the inspector, beside the picture of the stone.

## The Editor's Toolbar

The command bar is one compact row of grouped buttons; in a narrower panel it
wraps into two rows. Each row ends in empty space rather than spreading its
buttons out, and a single hint line underneath shows an explanation of
whatever button you are currently hovering. Tab reaches every button and Space
or Enter presses it, and a screen reader hears the same hint as the button's
description. The **?** at the right end of the hint line opens this section of
the manual. The groups, left to right:

- **Undo, Redo.**
- **Solve (a split button), Deep Solve** — the Solve button shows its state and the
  checks; the chevron on its right holds the Auto-Solve menu (Auto-Solve Off / 150 ms /
  300 ms / 1 s / 3 s — Chapter 5) and Abandon Solve. When the design has checks to
  report, the button reads "Solved" and a "N checks" chip beside it opens the check
  details. Deep Solve is Advanced; it grays out when there is nothing for it to do,
  and hovering a grayed-out button shows the specific reason right on the button.
- **Retarget..., Tilt Batch..., Tilt Chart, Cut Mode** — Retarget is an automated
  proposal for adapting a design to a different material (Chapter 6). **Tilt Batch...**
  computes the tilt curves and **Tilt Chart** opens the chart (Chapter 14).
- **Baseline** (Advanced interface, Chapter 17) — a menu with Set Baseline and Compare.
- **File** — a menu with New Design..., Open..., Load Selected, Save, Export .asc...,
  Copy Cutting Schedule, Export Cutting Sheet (HTML)..., Export Cutting Sheet (PDF)...,
  Export Diagram (PNG)... and, in the Advanced interface, Export as Gem Cut Studio (.gcs).... When
  the design will ask before it saves, **Will Ask Before Saving** sits beside the
  button. See Chapter 11 for what each item actually writes, and for how the HTML
  and PDF cutting sheets differ.

Undo and Redo are icon buttons at the left end, and a design's **Design Actions
Menu** (the "..." in the header; **Export .asc** stays visible beside it) holds the
rest of the per-design actions. A problem with the solid (a failed solve, an
unclosed stone) appears as a banner over the picture that names the tier and
holds its fix. Below about 990 px the command bar shows icons only.

The tier actions are not on the command bar. **+ Add Tier** and **More Ways to Add a Tier**
(Tier, Concave Tier, QUICK ADD Table, Girdle and Culet, Girdle Facet Preset) are in
the tier list's header, next to the **Tier List Menu** (Adopt All and Select); each row has its own "..." menu (**Actions for Tier N**, also
on right-click) with Move Up, Move Down, Duplicate and Delete (Ctrl+D and Delete work on the selected row), and
**Optimize** has its own Optimize and Cancel buttons on the inspector's Optimize
tab (Chapter 4).

Undo and Redo say what they are about to do, rather than a bare "Undo"
and "Redo" — hover either button, or open the Edit menu, and you will see
something like "Undo: Set P1 angle to 41.0 degrees" or "Redo: Add tier
C1'". This works for every kind of edit the app makes, including a Retarget
or an Apply Optimize Result.

## Some Terms First

- **Tier**: one row of the cutting instructions — one facet, or one symmetric
  family of identical facets cut at the same angle and depth.
- **Index**: the position on the cutting machine's dividing head (its
  "gear") where a facet is cut. A design with a 96-tooth gear has 96
  possible index positions around the stone.
- **Orbit**: the complete set of index positions that a symmetric tier
  occupies. On an 8-fold, 96-tooth design, one orbit of a facet that
  appears once per repeat has 8 members, 12 teeth apart.
- **Girdle, crown, pavilion**: the three vertical "blocks" of a stone — the
  girdle is the narrow band at the widest point, the crown is everything
  above it (culminating in the table), the pavilion is everything below it
  (culminating, on most cuts, in a culet or point).
- **Meet point**: the point where three or more facet planes intersect. A
  facet's actual depth is determined by where its plane meets its
  neighbours — you rarely set a depth number directly; you say what the
  facet *meets*, and the app works the depth out.
- **Mast**: the solved distance of a facet's plane from the center, along
  its own normal — this is the number a real cutting machine's mast gauge
  would read. It is always a solver *output*, never something you type in.
- **Anchor**: a tier whose depth is fixed without reference to other facets:
  a **Center Point** (the facets meet in one point on the stone's axis) or a
  stated depth (an exact scale value, a depth, a girdle thickness or a table
  width). Every block (crown, pavilion, girdle) needs at least one anchor, or
  its overall size has nothing to be measured against.

## Loading a Design from the Catalog

**Click a design in the catalog.** A click on a card opens the design for
editing. The picture shows the library design while it loads, then the design
is solved and the picture, the tier list and the inspector belong to it. The
open tab of the side panel and the place you are on do not change. Stepping
through the list with the arrow keys does not open every row it passes: the
design opens once the selection has rested for a moment.

A click opens a design only when nothing can be lost. It does not open while:

- the design that is open has unsaved changes. The clicked design is shown
  view-only, with the line "This library design is shown view-only: <name> has
  unsaved changes." above a read-only list of its steps, and two buttons:
  **Back to <name>** shows your own design again and loads nothing, and
  **Edit This Design** opens the clicked one, after the Save / Discard / Cancel
  question;
- a Solve, Deep Solve, Optimize or Angle Sweep is running. The line then reads
  "This library design is shown view-only while <action> runs." with **Back to
  <name>**;
- the design cannot be opened. The line gives the reason, with **Back to
  <name>** while a design is open;
- a guide step locks file actions.

A design opened by a click and left unchanged is replaced by the next click
without a question.

**Load Selected.** **File**, then **Load Selected**, on the command bar, and
the command palette's **Load Selected Library Design** (**Ctrl+K**, Chapter 19)
open the selected design in every state, and ask what to do with unsaved
changes first. They are the way to open a design when you want the
Save / Discard / Cancel question, or when a click did not open it.

**The design opens in the Tiers tab.** A design that arrives in the editor by
New Design, **Open...** (Ctrl+O), **Open Recent**, Load Selected, or the offer
to reopen your last design when the app starts shows the **Design** place with
the **Tiers** tab of the side panel, whichever page or tab you were on, because
that is where its tier list, inspector and picture are. This holds on every
page: load a design while you look at Cutting Instructions or Files &
Downloads, and you are taken to the Design place once the design is there. A
file that takes a moment to read, or a remote design that has to download,
moves you when it arrives. Nothing moves when the load is cancelled or fails.
Two cases leave the page alone: a design file named on the command line opens
with the app on the Design place's picture, and a design that a tutorial loads
for you is shown the way that tutorial's first step needs it (Chapter 22).

What happens next depends on the design and where it lives:

- **A remote-library design**: opening it fetches that entry's own
  `.asc` file over the network from the worker and loads it exactly like a
  local one, with a matching toast, `Loaded '<name>' into the editor.`,
  naming the file itself rather than the catalog title (a remote fetch
  never carries the two together). This needs a real attached `.asc` file
  on the worker's side; a remote design with none fails with
  a clear error message instead of the placeholder reconstruction a local
  design in the same situation gets (Chapter 12). There is nothing to
  switch or reconfigure first; you do not need to be browsing your local
  library to load a remote design into the editor.
- **No design selected**: "No diagram selected to load."
- **Local design with an attached `.asc` file**: the editor parses that
  file and builds the tier list from its exact recorded masts. Every tier
  starts pinned to that exact value (an anchor) — see "Pinned vs. Free
  Tiers" below. You get a toast: `Loaded '<title>' into the editor.`
- **Local design with no attached file, but a stored cutting-instructions
  table**: the editor reconstructs a schedule from that table, but it has
  no way to recover the original masts, so every mast is filled with a
  placeholder of `0.0`. You get an informational toast: "Loaded a
  reconstructed schedule -- mast distances are placeholders (no attached
  .asc file was found); adjust masts before exporting." Do not export this
  as-is — solve it and, where needed, add real scale-reference values
  first.
- **Neither**: "This diagram has no cutting-instructions data to load."

**Loading solves immediately.** As soon as a design loads, the app runs a
full solve, so every row's solved state and mast are already filled in
by the time you see it.

## Starting a New Design Instead

Choose **File**, then **New Design...** on the command bar (or File → New Design... at the top of the window) to open the New Design dialog rather
than loading an existing design: pick the preform shape and dimensions, the
index gear, symmetry order, mirror, and a starting material, then click
**Create**. Every one of these stays editable afterward — gear, symmetry,
mirror and material through the Design Settings panel of the Tiers tab (Chapter
6), the preform through the inspector's own Preform tab (Chapter 4) — see
the worked example in Chapter 7.

The dialog is a template gallery: pick one of the everyday shapes (round
brilliant, oval, cushion, emerald step cut, princess), one of the round variants
and teaching designs, or **Empty** for a blank draft (Chapter 1, "Starting from
Nothing"). A stone template arrives with its tiers already written; a blank draft
starts with zero tiers, and its very first Add Tier defaults to angle 0.0 and
"Unspecified Vertex". Chapter 7's worked example takes you through building a
stone by hand from the blank draft.

The dialog floats over every page (Ctrl+N and the command palette open it
anywhere), and opening it does not move you. When you click **Create**, the
window shows the Design place with the new design on the Tiers tab, as it does for a loaded one.
Cancel leaves you where you were.

## Reading the Tier List

![The Edit view: the Solid view of the stone, the tier list and the inspector with a crown tier selected.](../../../../assets/cad.png)

In a short window (under 700 px high) the Design place shows one pane at a time: a
**3D View | Tier Editor** switch at the bottom left picks the picture or the
side panel. The second segment of the switch carries the name of the open tab:
**Tier Editor** on the Tiers tab, otherwise Stone, Lighting or Render. It starts
on the tier editor when a design is open, and on the 3D view (the start cards)
when none is. A guide step that needs the other pane switches it for you. Text
typed into the tier form but not applied is dropped when you switch, as it is
when you go to another tab.

Each row is one tier, in cutting order. Rows are grouped under small PAVILION,
CROWN and GIRDLE headings that also say how many tiers the group holds. From the
left, a row reads:

| Part of the row | Meaning |
|---|---|
| **Stripe and step number** | A stripe in the color of the tier's block, then the tier's position in the schedule. In Select mode (see "Tier List Menu" below) the number gives way to a tick box; a ticked row shows a check mark. |
| **Code** | The tier's label on the cutting sheet (Chapter 11): P1, P2, ... for pavilion tiers, G1, ... for girdle tiers, C1, C2, ... for crown tiers, T for the table and Culet for the culet. The codes are numbered separately for each letter, in the order the tiers are cut, so the numbers do not have to follow the order of the rows; a concave tier carries on the count of its side. The letter is the block this tier's angle actually classifies into: Crown, Pavilion, or Girdle, regardless of what you meant it to be (see "Anchors and Blocks" below). At exactly 0 degrees the code is a button: click it to flip the facet to the other block. Hover for the full block name. |
| **Angle** | An editable cell: the facet's cutting angle, in degrees off the girdle plane, always shown as a plain positive number. Which side of the girdle the facet is on is not in the number: the letter of the code says it (a pavilion facet sits below the girdle, a crown facet above it), and a tier keeps its side when you edit its angle. Only the files keep the older convention of a negative angle for the pavilion (Chapters 4 and 11). A single click on this cell selects the row, like clicking anywhere else in it; double-click it (or press F2 on the selected row) to edit the value in place. See Chapter 4. |
| **Index positions** | The index position(s) the tier occupies, in full; a long list wraps to a second line. This part stretches with the width of the side panel. |
| **Detail line** | A small line under the index positions: the tier's name when it has one that differs from its code, then what the tier's constraint is: "scale" and the value for an exact scale value, "meets" and the names for named facets, "center point" for a center point, the depth, girdle or table figure for a target (in mm, or as "girdle 2%" and "table 55%" for a share of the stone's width), "meet point" for an unspecified vertex, or "Concave tool" for a concave tier. When the tier's orbit is incomplete the line also gives the count, such as "6/8 orbit" (see "Orbits" below); a complete orbit is not listed. A detached tier says "detached". |
| **Marks** | At the right end, a margin mark for a tier that has one (a pavilion tier; a crown tier gets an estimate, Chapter 6): how far its angle sits above the design's critical angle, in green (for example "+15.6°"), in amber with "thin" in front when it is small, and in red with "window" in front (for example "window -0.5°") when the facet would let light leak. See Chapter 6. A frost icon marks a frosted tier, a link icon marks an angle that follows another tier, and the last mark is the state mark: a green tick when the tier is solved and clear, an amber triangle when it needs a look ("Not solved yet", "Needs an anchor", or its own manufacturability warning). Hover a mark to read it. |
| **"..." menu** | A button at the very end of the row, labeled "Actions for Tier N" to a screen reader. Right-clicking the row opens the same menu. It holds the row's actions, described below. |

**In the Simple interface** (Chapter 17) the "..." menu leaves out the **Adopt**,
**Pin**, **Complete Orbit** and **Detach / Reattach** items, and
the tier list menu leaves out **Adopt All**; the Steps / Mirror tools and the
filter box are hidden too. Hiding changes nothing about the design
or about what Solve does; the items come back when you switch to Advanced. A
stale filter text does nothing while the filter box is hidden, so no row is
dimmed by something you cannot see. When any tier is detached, a line under the
toolbar reads "Some advanced settings are in use. Switch to Advanced to see
them." The rest of this section describes the Advanced table.

Every mark, button and field has a hover tip in plain words, ending
with "See the glossary." where the Glossary (Appendix A) has an entry for it.
The table is one Tab stop; its keys are in Chapter 4, "Keyboard Navigation in
the Tier List."

The **"..." menu** at the end of every row holds its actions: **Adopt**
(Chapter 8), **Pin**, **Add Anchor**, **Complete Orbit**, **Detach / Reattach**,
**Move Up** and **Move Down** (move the tier earlier or later in the table, and so
in the cutting order of its side of the stone; the same as Alt+Up/Alt+Down,
Chapter 4), **Duplicate**, **Surface Finish** and **Delete**, all covered in
Chapter 4. Only the items that apply to that tier are listed. The menu is also
the way to reach them without a mouse: Tab to the "..." button of the row
that holds the keyboard cursor and press Space or Enter. A row needing an anchor
(Chapter 5) offers **Add Anchor**, which jumps the inspector straight to
that tier with "Exact Scale Value" already selected, ready for you to type
the number and save. **Add Anchor does not create a new tier or fill in a
number for you**: it only selects the existing tier the app already
flagged as the one missing an anchor, and opens the Tier form to it with
the constraint kind preset; you still type the actual scale value and
press Enter yourself.

The first time (each session) a design you're editing lacks an anchor, a
one-time card explains why the solver needs one before Add Anchor even
does anything: relative "this meets that" statements fix a block's shape
but never its size, so one tier per block has to state a real, authored
depth. Click **Got It** to dismiss it, or tick **Don't Show Again** to
stop it appearing for good — that choice is remembered across sessions. The
card also names **Center Point**, the choice for a crown or pavilion that needs
no number (Chapter 4).

A tier whose solve method is trusted (see below) also offers **Pin** in
its "..." menu, the mirror image of Adopt (Chapter 8): click it to freeze that
tier's *current* solved mast as an exact **Exact Scale Value** anchor,
converting a free (meet-derived) tier back into a pinned one. This is
useful once Solve or Optimize has found a mast you want to lock in place
so further edits elsewhere cannot move it. Pin is left out for a tier that is
already an anchor, and for any tier whose solve method is still uncertain
(amber) — pinning a stale or placeholder mast would freeze the wrong
number, so the app does not offer it until the value is trustworthy.

Above the rows is a small filter box: type a few letters of a
name, index, block, solve method, or meet constraint and every
non-matching row dims (rather than disappearing) so the row numbers and
Up/Down/Home/End behaviour stay exactly as they would with no filter set.

If two or more rows are Ctrl-clicked into a multi-select group (Chapter 4),
a small bar above the table shows "N selected" with **Clear** and
**Delete** buttons — Delete removes every selected tier as one Undo step
per tier. Shift-click a row instead to select every tier between it and
whichever row you selected last, inclusive; see "Selecting Several Tiers
for a Batched Nudge" in Chapter 4 for how that range then behaves.

A tier that is cut frosted, as a whole or facet by facet, carries a small frost
icon among the marks at the right end of its row; hover it to read "Frosted" or, for a tier frosted facet by facet,
"Frosted: 2 of 8" (Chapter 4, "Frosting a Tier").

If there are no tiers yet, the list reads: "No tiers yet. Open the Tiers
tab below to add one."

### Trusting the Solve Method

Every tier's mast comes from one solve method. The row's state mark tells you
at a glance whether to trust it (a green tick, or an amber triangle with its
reason on hover), and the Solved section of the Tier tab (Chapter 4) names the
method. The filter box matches it too. The exact label is one of:

| Label | Meaning | Trust it? |
|---|---|---|
| **Scale reference** | An anchor tier (Meets: Exact Scale Value, or a depth, girdle or table target) — the mast is exactly the number you typed, not derived. | Yes |
| **Dependency order** | A real meet vertex, settled directly in the solver's first pass. | Yes |
| **Joint group** | A real meet vertex from a mutually-dependent group the solver had to settle together rather than in strict order. | Yes |
| **Least-squares est.** | No usable meet-vertex candidate; this is a per-block estimate, not real solved geometry. | No — treat the design as not actually finished |
| **FAILED (untrusted)** | The solve could not even produce an estimate; the mast shown is a placeholder. | No |
| **not solved** | This row has changed since the design's last successful Solve. | No — click Solve |
| **blocked** | This tier's own block is fine, but *another* block in the design has no anchor, so nothing solves yet. | No — fix the other block (Chapter 5) |
| **no anchor yet** | This tier's own block is the one missing an anchor. | No — Add Anchor (below) or Chapter 5 |
| **stale (‹label›)** | A cached result is shown without a fresh solve, e.g. "stale (Least-squares est.)" — the parenthesised label is what it was at the last real solve. | No — click Solve |

Hover the state mark for a one-line explanation specific to that tier when
the app has one to give.

### Orbits

The detail line under a tier's index positions tells you whether a symmetric
tier's listed index positions form a complete, evenly spaced family under the
design's stated fold count. It says nothing when the orbit is complete (the
Solved section of the Tier tab, Chapter 4, shows the orbit shape). It shows a
count only when the orbit is incomplete:

- `3/4 orbit` — an incomplete or inconsistent set of indices. This is the app
  telling you that editing or Optimize could
  propagate this tier onto index positions you did not expect, or that a
  facet is simply missing from its family. Choose **Complete Orbit** in the
  row's "..." menu (Advanced interface) to fill in the missing symmetric
  positions automatically.
- No count — a complete orbit, or a single-facet tier with nothing to link
  (e.g. the table).

This matters because editing one row of a multi-index tier normally moves
the *whole* orbit — see Detach in Chapter 4 if you want to break that.

### Selecting a Tier

Clicking a row, pressing Enter on it, using the Up/Down/Home/End/Page
Up/Page Down keys (Chapter 4), or clicking one of its facets in the Solid
viewport or the Diagram view (Chapter 13) all select the *same* tier
everywhere at once: the row highlights and scrolls into view if it was off
screen, the tier form on the inspector's Tier tab re-seeds with that tier's
values, and the tier's whole symmetric orbit tints in both the Solid
viewport and the Diagram view. Selecting a tier one way always shows up
everywhere else.

If the tier form holds a change when the selection moves, the change is
applied to its tier first and the form then shows the tier you picked. A new
tier's draft, or a change the design cannot take, is never thrown away
silently — see "Losing an Unsaved Draft" in Chapter 4.

Orbiting the 3D view (dragging to rotate the stone) does not select the facet
under the cursor on release; only a click that barely moved between press and
release counts as a pick.

### The Cutting Order: Cutting Instructions

The inspector has no Schedule tab (its tabs are Tiers,
Preform, Optimize and History). The cut order of the design you are editing is
on the **Cutting Instructions** page, the second place in the places segment at
the right end of the design header (Design, Cutting Instructions,
Files & Downloads). It lists one card per step in cutting order (the pavilion
and girdle tiers first, then the crown, the table last: Chapter 11), built from
this design's own current, solved tier list, not the catalog's stored
original. The palette command **Go to Cutting Instructions** (Chapter 19) opens
it. For a copyable text, use **Copy Cutting Schedule** in the File menu of the
command bar, or Copy as Text on the page; for a file, use Export .asc. A screen
reader announces the cards as a list and reads each step as facet, angle and
index.

### Pinned vs. Free Tiers

- A **pinned** tier is one whose "Meets" constraint is **Exact Scale
  Value** — its size is a stated number, not derived. Every design loaded
  from a real `.asc` file starts with *every* tier pinned to its exact
  original mast, so the geometry reproduces the source file precisely.
- A **free** tier is one whose constraint is **Unspecified Vertex** or
  **Named Facet(s)** (or a **Center Point** that follows from its meets) — its depth is derived by the solver from where its
  plane actually meets its neighbours.

This distinction matters for two later chapters: Optimize (Chapter 8) can
only move free tiers, and a freshly loaded catalog design starts with
*zero* free tiers — you convert a pinned tier back to a free, meet-based
one with **Adopt** when you want to let the solver (or Optimize) move it.

### Anchors and Blocks

Each of the three blocks — crown, pavilion, girdle — needs **at least one**
anchor in it. For the girdle that is a tier of kind **Exact Scale Value**. For
a crown or a pavilion it is a tier set to **Center Point** (no number
needed), or a tier that states a depth (an Exact Scale Value, a Cut to Depth,
a girdle thickness or a table width). Meet-point geometry alone can
never fix a whole block's overall size, because shifting every facet in a
block along its own axis by the same amount preserves every internal meet
point — something has to place the block. With Center Point the program
places it, and where it places it changes nothing about the stone. If a block
has no such anchor, Solve fails with a message naming exactly which
block(s) are missing one; see Chapter 5. Every tier the app puts in that
missing block also grows a row-level **Add Anchor** button (see "Reading
the Tier List" above) that jumps straight to the fix.

A tier's block is not what you intended it to be, it is whatever its angle
actually classifies as: crown or pavilion by the side the angle is stored on
(the tier list prints the plain number and names the side in the letter of
the tier code), and **girdle only at exactly 90 degrees** — the tolerance is very
tight, so "about 90" still classifies as crown or pavilion, not girdle.
Check the tier's own code in the tier list (above) if a block you expected to
be anchored still reads as missing one; the tier you added may have
classified somewhere you did not expect. Chapter 7's worked example shows
this in practice.

## Next Steps

Continue to Chapter 4 to add or edit tiers, or Chapter 5 to understand
Solve and its status messages.
