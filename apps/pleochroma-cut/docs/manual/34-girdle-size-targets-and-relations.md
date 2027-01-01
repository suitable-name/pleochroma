# 34. Girdle Size, Targets, Relations, and the Gear

## What You Will Do

- Give the stone its width.
- Cut a tier to a stated depth, girdle or table.
- Let one tier follow another.
- Change the gear.

## Setting the Girdle Size

"Girdle size" can mean two things, and each is set in its own place:

- **How thick the girdle is.** Select the girdle tier (the tier at 90°) in
  the tier table, open the **Tier** tab, and pick **Girdle** in the **Meets**
  row. Type the thickness in the value field, then choose **mm** or **%** on
  the switch beside it: millimeters, or a share of the stone's width (2 % on a
  7 mm stone is 0.14 mm). Solve, and the program moves that tier until the
  whole girdle is as thick as you typed. The Preform tab's **Girdle
  thickness** line and its **G/W** figure show the result. A thickness in
  millimeters needs the girdle width (below); a percentage does not. The details are
  in "Targets: Cut to Depth, Girdle Thickness, Table Width" below.
- *How wide the stone is* (its girdle width). Type it in millimeters in
  **Girdle Width (mm)** in the Preform tab's Yield group or on the Stone tab;
  it is one value. It sets the stone's
  real size for the carat estimate, the color depth and every millimeter
  figure. It does not change the stone's shape.

## Targets: Cut to Depth, Girdle Thickness, Table Width

A tier can carry an authoring-level **target** instead of a raw scale
value — three of the choices of **Meets** (Depth, Girdle and Table; Center
Point, which carries no number, is described with the Meets list in Chapter 4):

- **Depth** (announced as Cut to Depth (mm)) — the facet's own plane offset, stated directly in
  millimeters rather than the model-unit scale value **Exact Scale Value**
  uses. Converts through the design's own mm-per-unit scale in one pass: the
  design is solved once with this tier bootstrapped at mast `0.0` to measure
  its own width, the millimeter figure you typed is converted to a mast
  through that measurement, and that mast becomes the tier's real scale
  reference.
- **Girdle** (announced as Girdle Thickness) — searches (bisects) this tier's own mast until
  the *whole design's* girdle is as thick as the figure you typed (millimeters
  or a share of the stone's width, see below),
  measured at the girdle line: the corners where girdle facets meet and the
  ends of level edges, the same figure the Preform tab's Girdle Thickness
  readout shows. On a girdle that is not level it is the thinnest point of
  the line. The V-shaped scallops that break facets cut into the girdle
  facets between those corners do not count. A design with no girdle line
  is measured over the girdle facets' full height. Put it on the
  girdle tier: moving the girdle in or out changes its thickness all round.
  On a crown or pavilion tier the search moves only that tier, and a crown or
  pavilion facet can only make the girdle thinner than the other tiers leave
  it. When another tier with an exact scale value also reaches the girdle
  (the crown facets between this tier's, say), a thicker girdle is out of
  reach (see below).
- **Table** (announced as Table Width) — searches (bisects) this tier's own mast until the
  table facet's own measured width matches the figure you typed
  (millimeters or a share of the stone's width).

**Millimeters or a share.** Girdle Thickness and Table Width take values
in millimeters or as a percentage of girdle width. The **mm | %** switch
has the accessible labels "Millimeters" and "Percent of Girdle Width".
The field holds a number and is labeled "Value in Millimeters" or
"Value in Percent of Girdle Width". When you select Girdle or Table from
another meet kind, the form starts in **%** if girdle width is unset and
**mm** if it is set. Changing the meet kind or unit clears the value field
so you can enter a fresh measurement. For a girdle width of 7 mm, enter
2 in percent mode or 0.14 in millimeter mode for the same target. Cut to
Depth uses millimeters.

A millimeter target needs a **Girdle Width (mm)** set on the Preform tab's
Yield group (Chapter 6) — that is the one figure the mm-per-unit conversion is
built from. A share (and Center Point) needs no Girdle Width. The
girdle-thickness and table-width searches also cost more than an ordinary
edit, in millimeters or as a share: each is up to 24 solves (a bisection
search) rather than one, so expect Solve to take noticeably longer on a
design with one of these authored.

The detail line under the tier's index positions in the tier table shows the
target itself (e.g. "3.20 mm depth," "girdle 0.25 mm," "table 4.10 mm,"
"girdle 2%," "table 55%," "center point"); the
Solved section of the Tier tab shows the *resolved* depth once the
design has solved, the same as for any other tier. Choosing another kind in **Meets**
and saving clears the target — the tier goes back to being an ordinary
tier, exactly as if the target had never been set.

### When a Target Cannot Be Resolved

Three things can stop a target from resolving into a real mast; each
surfaces as the status strip's (and the Solve toast's) problem text, the same
way a missing anchor does:

- **No girdle width set.** *"a millimeter target needs a girdle width -- set
  Girdle Width (mm) on the Preform tab"* This is raised only for a
  millimeter target.
  Remedy: set **Girdle Width (mm)** on the Preform tab's Yield group,
  then Solve again, or state a girdle thickness or table width in percent,
  which needs no stone size.
- **The bisection search could not bracket the target.** *"tier N's target
  could not be bracketed -- widen or remove it"* This means the millimeter
  figure you typed is outside what the design can physically produce (for
  example, a table width wider than the preform itself allows). Remedy:
  type a more plausible figure, or clear the target and author an ordinary
  **Exact Scale Value** instead.
- **A girdle thickness a crown or pavilion tier cannot reach.** *"tier ‹number›'s
  girdle thickness of ‹wanted› is out of reach: moving tier ‹number› gives ‹thickest› at most.
  A crown or pavilion tier only makes the girdle thinner -- put the thickness on the girdle tier..."*
  Every position of the tier left the girdle thinner than you asked for: the
  other tiers that reach the girdle hold it there, and this tier can only cut
  it thinner. The figure after *gives* is the thickest girdle the search
  measured. Remedy: put the girdle thickness on the girdle tier instead, let
  the other tiers that reach the girdle meet this tier (**Vertex** or
  **Facets**) so they move with it, or type a thinner girdle.

## Relations Between Tiers

A **relation** makes one tier's angle follow other tiers' angles instead of
being a number of its own. If P2 follows P1 with the relation `P1 - 2`, then
P2 is always two degrees shallower than P1: change P1 and P2 moves with it,
by itself, in the same undo step. Use a relation for the things that are
meant to stay in step — a ladder of step cuts, a main that sits a fixed
number of degrees from its break, a facet halfway between two others.

### Typing a Relation

In the Tier tab, start the **Angle (deg)** field with `=` and write what the
angle should follow, then press Enter (or **Add This Tier** for a new tier):

| You type | The angle becomes |
| --- | --- |
| `=C1-4` | 4° less than tier C1 |
| `=(P1+P3)/2` | halfway between P1 and P3 |
| `=P1*0.5` | half of P1 |
| `=[Crown Main]-2` | 2° less than the tier called "Crown Main" |

A tier's name stands for its angle measured from the girdle plane, always
as the positive number the tier table shows — a pavilion tier at 41° counts as 41. The tier you
are editing keeps its own side, so a pavilion tier that follows a pavilion
tier stays a pavilion tier. Names are matched exactly first, then ignoring
capital letters. A name with a space in it goes in square brackets. You can
use numbers, `+ - * /` and round brackets.

Text that does not start with `=` is never a relation: `41.5+0.3` is
worked out once and the tier gets the number 41.8.

Once saved, the tier is marked in three places:

- the Angle field shows the relation after the `=` (for example
  `=P1 - 2`), so you can edit it there;
- a small note under the field reads "Follows a relation" and gives the
  angle it works out to now, with a **Remove Relation** button;
- the tier table shows a small link icon in the angle cell; hover it to read
  "Angle follows: P1 - 2."

To change the relation, type a new one in the Angle field and save. To stop
following, click **Remove Relation**: the tier keeps the angle it has right
now and becomes an ordinary tier again. Each of these is one undo step; the
Undo button reads *Undo: Set P2 = P1 - 2* or "Undo: Clear relation for P2."

### What Is Refused

Nothing changes when the app refuses a relation; the reason appears in
plain words directly under the Angle field:

- **A loop.** P1 cannot follow P2 while P2 follows P1: "P1 and P2 refer to
  each other in a loop." A tier cannot follow itself either.
- **A tier that does not exist.** A name that no tier has, or that two
  tiers share, is named in the message.
- **An angle that is not a facet angle.** The result must be more than 0°
  and at most 90°. If a later change would push a follower out of that
  range (nudging P1 so far that P2 would come out at 91°), that change is
  refused, naming the tier that would break.
- **A tier that cannot follow anything.** A table or culet tier (0°) and a
  girdle tier (90°) are fixed by their meaning, not by other tiers.
- **A plain angle on a tier that follows a relation.** Typing 38 into the
  Angle field of P2 while it follows `P1 - 2` is refused: "This angle
  follows a relation (P2 = P1 - 2). Edit the relation or remove it." The
  rest of the form (name, indices, Meets) still saves as long as the Angle
  field still holds the relation, or the angle the tier already has.

### Nudging and Dragging

A tier that follows a relation has no angle of its own to nudge. A
double-click or F2 on its angle cell, Ctrl+scroll over the cell, and the
**Offset** box of a multi-selection change nothing for that tier and show
the hint "This angle follows a relation. Edit it in the Tier form." In the
Solid view its *angle handle is
hidden* — only the depth and index handles are drawn — and the hint line
says why when you select the tier. If you nudge several tiers together,
the tiers that follow a relation are skipped and the rest are nudged as
usual.

The other direction works as you would hope: nudge or drag the tier that is
being followed, and every tier that follows it moves along. The whole move,
followers included, is one undo step.

### Removing a Tier Other Tiers Follow

Removing P1 while P2 follows it is allowed. P2 keeps the angle it has and
stops following anything; a message names the tiers that were freed ("Removed
the relation of P2; its angle stays as it is."). One Undo brings back P1 and
the relation together.

### A Ladder That Stays Linked

The **Steps / Mirror** panel above the tier table (Advanced interface) generates a ladder of step
cuts. Tick **Keep Linked** before **Generate** and every tier after the first
gets a relation to the first (`Step1 + 2`, `Step1 + 4`, and so on), so
*later changes to the first tier move the others by the same steps*.
Without the tick the ladder is made of ordinary tiers.

### Saving and Exporting

Relations are saved with the design.
An `.asc` file has no way to say "follows," so exporting one writes each
tier's current angle as a plain number.

### Numbers Elsewhere

The same small calculations work in the other number fields of the Tiers tab:
the Exact Scale Value, the Cheater Offset, the Preform Half-Width, Length /
Width, Depth and Y-offset, the Girdle Width and Specific Gravity Override
of the Yield group, the Index offset (teeth) and the Symmetry Order (which
must work out to a whole number), the multi-select **Offset** box, and the
position box of **+ Add** and the teeth box beside **Rotate Up** (Advanced interface) in the Tier tab.
So does the angle in the windows of Add Culet Facets, Add Break Facets and Split Tier.
Hover the Angle, scale value, Cheater Offset, Offset or a Preform label for a
reminder.

## Facets Cut to a Meet Point

Four commands build a change that Design Paths (Chapter 31) also builds, so that you can make it by hand: **Add Culet Facets...**, **Add Break Facets...**, **Split Tier...** and **Merge with...**. They differ from **+ Add Tier**, which gives you a tier with a depth you set yourself. These commands never leave a new tier with a free depth: each new facet is cut to a corner that the stone cut so far offers (Chapter 36, "Meet Points on the Sheet"), and the whole result must pass the same check that Paths uses. The check needs a closed stone, a level girdle when yours is level, a girdle band not thinner than four fifths of yours, no facet too small to polish or vanishing, indices on the gear and complete around the symmetry, safe angles, and no tier meeting a tier that is cut later. They need no weakness to be found first, and they do not need the Paths view.

**Where they are.** **Add Culet Facets...** and **Add Break Facets...** are in the menu beside **+ Add Tier**, under their own caption **TO A MEET POINT**, after the Girdle Facet Preset. (The QUICK ADD item **Culet** adds a single flat culet tier; the new command adds facets near the culet that are cut to a meet point.) **Split Tier...** and **Merge with...** are in the **...** menu of a tier's row. The command palette (Chapter 19) has **Add Culet Facets**, **Add Break Facets**, **Split Selected Tier** and **Merge Selected Tier With Another**. A guided lesson that locks Add Tier locks them too.

Each command opens a small window beside the stone. It stays open while you work: turn, zoom and click the stone, change the view, or use a shortcut. **Cancel**, the apply button, **Esc** while the keyboard is in the window, a change to the design, another preview on the stone, or starting another command closes it.

**The preview.** While a window is open, the stone shows the result of the choices, the same way an Optimize candidate previews. Nothing in the design changes until you press the apply button. The apply button is one undo step: a single Ctrl+Z puts everything back, and a message says what was added, for example "Added culet facets as P4. Undo takes them back."

### Add Culet Facets...

"New facets near the culet, cut to a meet point after P2. Shown as a preview on the stone." The fields:

- **Index Set** — the sets the gear and the symmetry allow, at most six, such as "0, 16, 32, 48, 64 (as P1)": the index sets of existing tiers of the pavilion, the positions halfway between neighboring facets, and those shifted by one tooth.
- **Angle** — the cutting angle, in the app's angle field: a number or a small calculation in degrees; Up and Down step a plain number by 0.1° (Shift 1°, Ctrl 0.01°). It starts at the first angle the builder tries, a few degrees below the lowest pavilion angle. The hint beside it reads, for example, "at least 36.3°": the critical angle of the material plus 2°. It takes no relation.
- **Meet At** — the corners of the stone cut so far that the new facets can reach, named by their facets, for example "P1 · P2 corner". The facets must stay near the culet.
- **Cancel** and **Add**.

### Add Break Facets...

"New facets between the girdle and the main facets, cut to a meet point on the girdle line. Shown as a preview on the stone." It has the same fields, and a **Side** row, **Pavilion** or **Crown**. The window opens on the pavilion side; if no break can be built there but can be built on the crown side, it opens on the crown side. The meet is a corner on the girdle line, so the girdle stays level.

### Split Tier...

Only a pavilion tier can be split. "Each P1 facet becomes two, turned apart by the tooth offset; both keep P1's meet." The fields are **Tooth Offset** (±1, ±2, ±3: how many gear teeth the two new tiers turn to either side) and **Angle** (starting at the tier's own angle, with the hint "for both new tiers"). A line under them says what results, for example "P1 becomes two tiers of 5 facets, 1 tooth either side." The buttons are **Cancel** and **Split**.

### Merge with Another Tier

The tiers of the same side that the command can merge with are listed under **Within ‹reach›** (2.5°), each with its angle ("P3 · 44.40°"): neighbors within 2.5° whose index sets interleave. Choose one: "The tier you choose is merged into P1: one tier with both index sets and the mean angle. Shown as a preview on the stone." A line under the list says what results ("P1 and P3 become one tier of 10 facets at 44.50°."). The buttons are **Cancel** and **Merge**. A tier that meets the removed one by name gets its constraint rewritten. When no neighbor qualifies, the menu item is dimmed and its tooltip reads "No neighboring tier of this block is within 2.5° on interleaving indices."

### When a Command Refuses

A command refuses where the check refuses. In the window the apply button is dimmed and a sentence stands under the field it is about, in the words of the failed rule, for example:

- "No meet point for these facets on the stone as cut." — and **Meet At** is dimmed and reads "No corner on the stone as cut".
- "A pavilion facet must be at least 36.3°, 2° above the critical angle." — under the angle field, which is marked invalid, as it is for text that is not a number.
- "The angle must be below 41.20°, the lowest pavilion angle."
- "The girdle would not stay level." / "A facet would be too small to polish." / "The index set would not repeat evenly around the stone."
- "Only a pavilion tier can be split." / "This side has no wide main tier that reaches the girdle."

If the design changed while the window was open, it says "The design changed while this window was open. Open it again." If the design does not solve yet, "The design does not solve yet, so the stone cannot be read." The command palette opens the same window, so a refusal reads the same there.

## Changing the Gear

To cut a design on another index gear, press **Edit...** on the Design Settings
panel of the Tiers tab. Beside **Index gear** pick 64, 72, 77, 80, 96 or 120 teeth.
For any other number, pick the last choice, *Other*, type the number of teeth and press
**Change Gear...**.

The window **Confirm Index Remap** opens. Nothing has changed yet: it lists every
tier with its positions now and after the change. A position keeps its place
around the stone, so it is multiplied by the new number of teeth and divided by the
old one. From 96 to 80 teeth, position 12 becomes 10.

**Rounded positions.** A position can fall between two teeth of the new gear. Its
row then carries the mark **Rounded**, and a line under the table counts these
tiers. The program takes the nearest tooth. In the Advanced interface the window
then also shows **Rounding** with **Nearest**, **Floor** (the tooth below) and
**Ceil** (the tooth above). A rounded facet stands up to half a tooth away from its
old place, with Floor or Ceil up to a whole tooth, so its meets can move: solve the
design afterwards and look at the verdict (Chapter 5). Two positions of one tier
that land on the same tooth become one.

**Confirm Remap** changes the gear and all positions, with the index offset, facets
frosted one by one and picked meet points, as one step you can undo. Undo brings
the old positions back exactly. **Cancel** keeps the old gear.

## Next Steps

Continue to Chapter 5 to solve the design and read what its status messages mean.
