# 3. Loading a Design into the Editor and Understanding the Tier Table

## What You Will Do

This chapter gets a design open in the editor and explains every part of a
row in the tier table, so the numbers on screen make sense before you touch
anything.

The editor described in this chapter and Chapters 4–8 is the **Tiers** tab of the
side panel in the **Design** place: the command bar, the design settings, the
tier table and the inspector, beside the picture of the stone.

## The Editor's Toolbar

The command bar is one compact row of grouped buttons; in a narrower panel it
wraps into two rows. Each row ends in empty space rather than spreading its
buttons out, and while you point at a button, a hint line under the bar
explains it. Tab reaches every button and Space
or Enter presses it, and a screen reader hears the same hint as the button's
description. The round **?** at the right end of the bar, beside **File**, opens
this section of the manual. The groups, left to right:

- **Undo, Redo.**
- **Solve** (a split button) and **Deep Solve** — the Solve button shows its state and the
  checks; the chevron on its right holds the Auto-Solve times (**Off**, **150 ms**,
  **300 ms**, **1 s**, **3 s**, Chapter 5) and **Cancel Solve**. When the design has checks to
  report, the button reads "Solved" and a "N checks" chip beside it opens the check
  details. **Deep Solve** (Advanced interface) is grayed out when there is nothing
  for it to check or while another run is going; point at it to read which. When
  the design gives it nothing to check, the **Details** list of the status strip
  says why too (Chapter 5).
- **Retarget...**, **Tilt Batch...** and **Tilt Chart** (both Advanced interface),
  **Cut Mode**: Retarget proposes how to adapt the design to another material
  (Chapter 35), Tilt Batch computes the tilt curves, Tilt Chart opens the chart
  (Chapter 14), and Cut Mode opens the cutting steps page by page (Chapter 20).
- **Baseline** (Advanced interface, Chapter 17) — a menu with Set as Baseline, Compare... and Measure Tilt.
- **File** — a menu with New Design..., Open..., Load Selected, Save, Export Edited .asc...,
  Copy Cutting Instructions, Export Cutting Sheet (HTML)..., Export Cutting Sheet (PDF)...,
  Export Diagram (PNG)... and, in the Advanced interface, Export as Gem Cut Studio (.gcs).... When
  the design will ask before it saves, the button shows an amber warning sign, and its
  tooltip says why. See Chapter 11 for what each item actually writes, and Chapter 36 for how the HTML
  and PDF cutting sheets differ.

Undo and Redo are icon buttons at the left end, and the **...** menu in a design's
header (its disk button, announced as Export .asc, stays visible beside it) holds the
rest of the per-design actions. A problem with the solid (a failed solve, an
unclosed stone) appears as a banner over the picture that names the tier and
holds its fix. The bar shows as many names as the side panel has room for: every
name from 990 px of panel width, the names of Deep Solve, Retarget and Cut Mode
from 840 px, and icons only below that. The Solve state and **File** always have
their words.

The tier actions are not on the command bar. **+ Add Tier** and the arrow beside it
(announced as More Ways to Add a Tier; its menu holds Tier, Concave Tier, the QUICK ADD items
Table, Girdle and Culet, and Girdle Facet Preset) are above the tier table, next to its
**...** menu (**Adopt All** and **Select**); each row has its own **...** menu (announced
as "Actions for Tier N", also on right-click) with Move Up, Move Down, Duplicate and Delete (Ctrl+D and Delete work on the selected row), and
**Optimize** has its own Optimize and Cancel buttons on the inspector's Optimize
tab (Chapter 4).

Undo and Redo say what they are about to do, rather than a bare "Undo"
and "Redo" — hover either button, or open the Edit menu, and you will see
something like "Undo: Set P1 angle to 41.0 degrees" or "Redo: Add tier
C1 (2)". This works for every kind of edit the app makes, including a Retarget
or an Apply Optimize Result.

## Some Terms First

- **Tier**: one row of the cutting instructions — one facet, or one symmetric
  family of identical facets cut at the same angle and depth.
- **Index:** the position on the cutting machine's dividing head (its
  "gear") where a facet is cut. A design with a 96-tooth gear has 96
  possible index positions around the stone.
- **Orbit**: the complete set of index positions that a symmetric tier
  occupies. On an 8-fold, 96-tooth design, one orbit of a facet that
  appears once per repeat has 8 members, 12 teeth apart.
- **Girdle, crown, pavilion:** the three vertical "blocks" of a stone — the
  girdle is the narrow band at the widest point, the crown is everything
  above it (culminating in the table), the pavilion is everything below it
  (culminating, on most cuts, in a culet or point).
- **Meet point:** the point where three or more facet planes intersect. A
  facet's actual depth is determined by where its plane meets its
  neighbors — you rarely set a depth number directly; you say what the
  facet *meets*, and the app works the depth out.
- **Mast**: the solved distance of a facet's plane from the center, along
  its own normal — this is the number a real cutting machine's mast gauge
  would read. It is always a solver *output*, never something you type in.
- **Anchor**: a tier whose depth is fixed without reference to other facets:
  a **Center** tier (announced as Center Point: the facets meet in one point on the stone's axis) or a
  stated depth (an exact scale value, a depth, a girdle thickness or a table
  width). Every block (crown, pavilion, girdle) needs at least one anchor, or
  its overall size has nothing to be measured against.

## Loading a Design from the Library

**Click a design in the library.** A click on a card opens the design for
editing. The picture shows the library design while it loads, then the design
is solved and the picture, the tier table and the inspector belong to it. The
open tab of the side panel and the place you are on do not change. Stepping
through the list with the arrow keys does not open every row it passes: the
design opens once the selection has rested for a moment.

A click opens a design only when nothing can be lost. It does not open while:

- the design that is open has unsaved changes. The clicked design is shown
  view-only, with the line "This library design is shown view-only: ‹name› has
  unsaved changes." above a read-only list of its steps, and two buttons:
  **Back to ‹name›** shows your own design again and loads nothing, and
  **Edit This Design** opens the clicked one, after the Save / Discard / Cancel
  question;
- a Solve, Deep Solve, Optimize or Angle Sweep is running. The line then reads
  "This library design is shown view-only while ‹action› runs." with **Back to
  ‹name›**. When the action has ended, the line reads "This library design is
  not open for editing. ‹name› is still open in the editor.", with **Back to
  ‹name›** and **Edit This Design**. A click that met a plain Solve opens the
  design as soon as the Solve has ended;
- the design cannot be opened. The line gives the reason, with **Back to
  ‹name›** while a design is open;
- a guide step locks file actions.

A design opened by a click and left unchanged is replaced by the next click
without a question.

**Load Selected.** **File**, then **Load Selected**, on the command bar, and
the command palette's **Load Selected Library Design** (Ctrl+K, Chapter 19)
open the selected design in every state, and ask what to do with unsaved
changes first. They are the way to open a design when you want the
Save / Discard / Cancel question, or when a click did not open it.

**The design opens in the Tiers tab.** A design that arrives in the editor by
New Design, **Open...** (Ctrl+O), **Open Recent**, Load Selected, or the offer
to reopen your last design when the app starts shows the **Design** place with
the **Tiers** tab of the side panel, whichever place or tab you were on, because
that is where its tier table, inspector and picture are. This holds in every
place: load a design while you look at Cutting Instructions or Files &
Downloads, and you are taken to the Design place once the design is there. A
file that takes a moment to read, or a remote design that has to download,
moves you when it arrives. Nothing moves when the load is cancelled or fails.
Two cases leave the place alone: a design file named on the command line opens
with the app on the Design place's picture, and a design that a tutorial loads
for you is shown the way that tutorial's first step needs it (Chapter 22).

What happens next depends on the design and where it lives:

- **A remote-library design:** opening it fetches the design's own files
  from the remote library and opens them as a local design's: the `.psdd`
  first, with its concave tiers and its material, else the `.asc`, `.gem` or
  `.gcs`. The toast names the design's title,
  `Loaded '<title>' into the editor.` Without any of these files the design is
  rebuilt from its angle table, with the warning a local one gets. You do not
  need to switch to your local library first.
- **No design selected:** "No design is selected in the library."
- **Local design with an attached `.asc` file:** the editor parses that
  file and builds the tier table from its exact recorded masts. Every tier
  starts pinned to that exact value (an anchor) — see "Pinned vs. Free
  Tiers" below. You get a toast: `Loaded '<title>' into the editor.`
- **Local design with no attached file, but a stored cutting-instructions
  table:** the editor rebuilds the design from that table. You get a warning
  that says: "This design was rebuilt from its angle table, which has no mast
  distances. Its facet depths are approximate." Check the depths before you
  cut; solve the design and, where needed, add real anchor values first.
- **Neither:** "This design has no cutting-instructions data to load."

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
Nothing: The Empty State"). A stone template arrives with its tiers already written; a blank draft
starts with zero tiers, and its very first Add Tier defaults to angle 0.0 and
"Unspecified Vertex". Chapter 7's worked example takes you through building a
stone by hand from the blank draft.

The dialog floats over every place (Ctrl+N and the command palette open it
anywhere), and opening it does not move you. When you click **Create**, the
window shows the Design place with the new design on the Tiers tab, as it does for a loaded one.
Cancel leaves you where you were.

## Reading the Tier Table

![The Design place: the Solid view of the stone, the tier table and the inspector with a crown tier selected.](../../../../assets/cad.png)

In a short window (under 700 px high) the Design place shows one pane at a time: a
**3D View | Tier Editor** switch at the bottom left picks the picture or the
side panel. The second segment of the switch carries the name of the open tab:
**Tier Editor** on the Tiers tab, otherwise Stone, Lighting or Render. It starts
on the tier editor when a design is open, and on the picture (the start cards)
when none is. A guide step that needs the other pane switches it for you. Text
typed into the tier form but not applied is dropped when you switch, as it is
when you go to another tab.

Each row is one tier, in cutting order. Rows are grouped under small PAVILION,
CROWN and GIRDLE headings. The title above the table gives the number of all
tiers, for example "TIERS (12)". From the left, a row reads:

| Part of the row | Meaning |
|---|---|
| Stripe and step number | A stripe in the color of the tier's block, then the tier's position in the table. In Select mode (below) the number gives way to a tick box; a ticked row shows a check mark. |
| **Code** | The tier's label on the cutting sheet (Chapter 36): P1, P2, ... for pavilion tiers, G1, ... for girdle tiers, C1, C2, ... for crown tiers, T for the table and Culet for the culet. The codes are numbered separately for each letter, in the order the tiers are cut, so the numbers do not have to follow the order of the rows; a concave tier carries on the count of its side. The letter is the block this tier's angle actually classifies into: Crown, Pavilion, or Girdle, regardless of what you meant it to be (see "Anchors and Blocks" below). At exactly 0 degrees the code is a button: click it to flip the facet to the other block. Hover for the full block name. |
| **Angle** | An editable cell: the facet's cutting angle, in degrees off the girdle plane, always shown as a plain positive number. Which side of the girdle the facet is on is not in the number: the letter of the code says it (a pavilion facet sits below the girdle, a crown facet above it), and a tier keeps its side when you edit its angle. Only the files keep the older convention of a negative angle for the pavilion (Chapters 4 and 11). A single click on this cell selects the row, like clicking anywhere else in it; double-click it (or press F2 on the selected row) to edit the value in place. See Chapter 4. |
| Index positions | The index position(s) the tier occupies, in full; a long list wraps to a second line. This part stretches with the width of the side panel. |
| Detail line | A small line under the index positions: the tier's name when it has one that differs from its code, then what the tier's constraint is: "scale" and the value for an exact scale value, "meets" and the names for named facets, "center point" for a center point, the depth, girdle or table figure for a target (in mm, or as "girdle 2%" and "table 55%" for a share of the stone's width), "meet point" for an unspecified vertex, or "Concave tool" for a concave tier. When the tier's orbit is incomplete the line also gives the count, such as "6/8 orbit" (see "Orbits" below); a complete orbit is not listed. A detached tier says "detached". |
| Marks | At the right end, a margin mark for a tier that has one (a pavilion tier; a crown tier gets an estimate, Chapter 6): how far its angle sits above the design's critical angle, in green (for example `+15.6°`), in amber with "thin" in front when it is small, and in red with "window" in front (for example "window -0.5°") when the facet would let light leak. See Chapter 6. A frost icon marks a frosted tier, a link icon marks an angle that follows another tier, and the last mark is the state mark: a green tick when the tier is solved and clear, an amber triangle when it needs a look. Hover the mark to read why: the tier is not solved yet, it needs an anchor, the solver found no meet point and the depth is an estimate, the solver could not place the tier, or the tier has a manufacturability warning. |
| **...** menu | A button at the very end of the row, labeled "Actions for Tier N" to a screen reader. Right-clicking the row opens the same menu. It holds the row's actions, described below. |

In the Simple interface (Chapter 17) the **...** menu leaves out the **Adopt**,
**Pin**, **Complete Orbit**, **Detach** and **Reattach** items, and
the **...** menu above the table leaves out **Adopt All**; the Steps / Mirror tools and the
filter box are hidden too. Hiding changes nothing about the design
or about what Solve does; the items come back when you switch to Advanced. A
stale filter text does nothing while the filter box is hidden, so no row is
dimmed by something you cannot see. When any tier is detached, a line under the
toolbar reads "Some advanced settings are in use. Switch to Advanced to see
them." The rest of this section describes the Advanced table.

Every mark, button and field has a hover tip in plain words, ending
with "See the glossary." where the Glossary (Appendix A) has an entry for it.
The table is one Tab stop; its keys are in Chapter 4, "Keyboard Navigation in
the Tier Table".

The **...** menu at the end of every row holds its actions: **Adopt**
(Chapter 8), **Pin**, **Add Anchor**, **Complete Orbit**, **Detach** or
**Reattach**, **Move Up** and **Move Down** (move the tier earlier or later in
the table, and so in the cutting order of its side of the stone; the same as
Alt+Up/Alt+Down, Chapter 4), **Duplicate**, **Add to Selection** or
**Remove from Selection**, **Surface Finish**, **Split Tier...**,
**Merge with...** and **Delete**, all covered in Chapter 4. Only the items that apply to that tier are listed. The menu is also
the way to reach them without a mouse: Tab to the **...** button of the row
that holds the keyboard cursor and press Space or Enter. A row needing an anchor
(Chapter 5) offers **Add Anchor**, which jumps the inspector straight to
that tier with "Exact Scale Value" already selected, ready for you to type
the number and save. *Add Anchor does not create a new tier or fill in a
number for you*: it only selects the existing tier the app already
flagged as the one missing an anchor, and opens the Tier form to it with
the constraint kind preset; you still type the actual scale value and
press Enter yourself.

The first time (each session) a design you're editing lacks an anchor, a
one-time card explains why the solver needs one before Add Anchor even
does anything: relative *this meets that* statements fix a block's shape
but never its size, so one tier per block has to state a real, authored
depth. Click **Got It** to dismiss it, or tick **Don't Show Again** to
stop it appearing for good — that choice is remembered across sessions. The
card also names **Center** (Center Point), the choice for a crown or pavilion that needs
no number (Chapter 4).

A tier whose strategy is trusted (see below) also offers **Pin** in
its **...** menu, the mirror image of Adopt (Chapter 8): click it to freeze that
tier's *current* solved mast as an exact **Exact Scale Value** anchor,
converting a free (meet-derived) tier back into a pinned one. This is
useful once Solve or Optimize has found a mast you want to lock in place
so further edits elsewhere cannot move it. Pin is left out for a tier that is
already an anchor, and for any tier whose strategy is still uncertain
(amber) — pinning a stale or placeholder mast would freeze the wrong
number, so the app does not offer it until the value is trustworthy.

Above the rows is a small filter box: type a few letters of a
name, index, block, strategy, or meet constraint and every
non-matching row dims (rather than disappearing) so the row numbers and
Up/Down/Home/End behavior stay exactly as they would with no filter set.

If two or more rows are Ctrl-clicked into a multi-select group (Chapter 4),
a small bar above the table shows "N selected" with **Clear** and
**Delete** buttons; **Delete** removes every selected tier as one undo step.
Shift-click a row instead to select every tier between it and
whichever row you selected last, inclusive; Chapter 4, "Selecting Several Tiers
for a Batched Nudge", says how that range then behaves.

**Select mode.** **Select** in the **...** menu above the table puts a box in place of every step number. Click the boxes of the tiers you want to change together; Ctrl+click, Shift+click and Space build the same group (Chapter 4, "Selecting Several Tiers for a Batched Nudge"). Choose **Select** again to leave the mode. The box of a concave tier cannot be ticked.

A tier that is cut frosted, as a whole or facet by facet, carries a small frost
icon among the marks at the right end of its row; hover it to read "Frosted" or, for a tier frosted facet by facet,
"Frosted: 2 of 8" (Chapter 4, "Frosting a Tier").

If there are no tiers yet, the table reads: "No tiers yet. Press + Add Tier
to add the first one."

### Trusting the Strategy

Every tier's mast comes from one strategy. The row's state mark tells you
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
| **no anchor yet** | This tier's own block is the one missing an anchor. | No — Add Anchor (above) or Chapter 5 |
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
  row's **...** menu (Advanced interface) to fill in the missing symmetric
  positions automatically.
- No count — a complete orbit, or a single-facet tier with nothing to link
  (e.g. the table).

This matters because editing one row of a multi-index tier normally moves
the *whole* orbit — see Detach in Chapter 4 if you want to break that.

### Selecting a Tier

Clicking a row, pressing Enter on it, using the Up/Down/Home/End/Page
Up/Page Down keys (Chapter 4), or clicking one of its facets in the Solid
view or the Diagram view (Chapter 13) all select the *same* tier
everywhere at once: the row highlights and scrolls into view if it was off
screen, the tier form on the inspector's Tier tab re-seeds with that tier's
values, and the tier's whole symmetric orbit tints in both the Solid
view and the Diagram view. Selecting a tier one way always shows up
everywhere else.

![The Diagram view of the same design: the selected crown tier is tinted in every panel.](../../../../assets/cad_solved_diagram.png)

If the tier form holds a change when the selection moves, the change is
applied to its tier first and the form then shows the tier you picked. A new
tier's draft, or a change the design cannot take, is never thrown away
silently — see Chapter 4, "Losing an Unsaved Draft".

Orbiting the picture (dragging to rotate the stone) does not select the facet
under the cursor on release; only a click that barely moved between press and
release counts as a pick.

### The Cutting Order: Cutting Instructions

The cut order of the design you are editing is in the **Cutting Instructions**
place, the second place in the places segment at the right end of the design
header (**Design**, **Cutting Instructions**, **Files & Downloads**). It lists one card per step in cutting order (the pavilion
and girdle tiers first, then the crown, the table last: Chapter 36), built from
this design's own current, solved tier table, not the original stored in the
library. The palette command **Go to Cutting Instructions** (Chapter 19) opens
it. For a copyable text, use **Copy Cutting Instructions** in the File menu of the
command bar, or Copy as Text in that place; for a file, use **File > Export Edited .asc...**. A screen
reader announces the cards as a list and reads each step as facet, angle and
index.

### Pinned vs. Free Tiers

- A *pinned* tier is one whose "Meets" constraint is **Exact Scale
  Value** — its size is a stated number, not derived. Every design loaded
  from a real `.asc` file starts with *every* tier pinned to its exact
  original mast, so the geometry reproduces the source file precisely.
- A *free* tier is one whose constraint is **Unspecified Vertex** or
  **Named Facet(s)** (or a **Center** tier that follows from its meets) — its depth is derived by the solver from where its
  plane actually meets its neighbors.

This distinction matters for two later chapters: Optimize (Chapter 8) moves
only free tiers unless you tick **Vary Anchored Tiers** (Advanced interface; it lets Optimize turn
pinned tiers about their girdle edge), and a freshly loaded library design
starts with *zero* free tiers, so with that tick off Optimize has nothing to
do on it. You convert a pinned tier back to a free, meet-based one with
**Adopt** when you want to let the solver (or Optimize) move it.

### Anchors and Blocks

Each of the three blocks — crown, pavilion, girdle — needs *at least one*
anchor in it. For the girdle that is a tier with a typed **Scale** value or with a
**Girdle** thickness. For
a crown or a pavilion it is a tier set to **Center** (Center Point: no number
needed), or a tier that states a depth (an Exact Scale Value, a Cut to Depth,
a girdle thickness or a table width). Meet-point geometry alone can
never fix a whole block's overall size, because shifting every facet in a
block along its own axis by the same amount preserves every internal meet
point — something has to place the block. With Center Point the program
places it, and where it places it changes nothing about the stone. If a block
has no such anchor, Solve fails with a message naming exactly which
block(s) are missing one; see Chapter 5. Every tier of that block also offers
**Add Anchor** in its **...** menu (see "Reading the Tier Table" above); it takes
you straight to the fix.

A tier's block is not what you intended it to be, it is whatever its angle
actually classifies as: crown or pavilion by the side the angle is stored on
(the tier table prints the plain number and names the side in the letter of
the tier code), and *girdle only at exactly 90 degrees* — the tolerance is very
tight, so "about 90" still classifies as crown or pavilion, not girdle.
Check the tier's own code in the tier table (above) if a block you expected to
be anchored still reads as missing one; the tier you added may have
classified somewhere you did not expect. Chapter 7's worked example shows
this in practice.

## Next Steps

Continue to Chapter 4 to add or edit tiers, or Chapter 5 to understand
Solve and its status messages.
