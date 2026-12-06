# 4. Editing Tiers

## What You Will Do

This chapter covers the inspector's Tier tab: adding a new facet tier,
editing an existing one, detaching a tier (or a single facet within it)
from its symmetric family, reordering and removing tiers, and undo/redo.
It also covers the tier list's faster paths — inline angle editing,
keyboard nudging, duplicating a tier, and navigating the list from the
keyboard — for when you're adjusting angles on an already-built design
rather than typing a whole tier from scratch.

## The Inspector

Below the tier list, a resizable, collapsible inspector panel has four
tabs: **Tiers** (its accessible name is Tier), **Preform**, **Optimize** and
**History**. The cut order is on the Cutting
Instructions page (Chapter 3). This inspector sits in the **Tiers** tab of the side
panel, whose own tab is also called Tiers. Clicking a tab pill also re-expands the panel if
it was collapsed. The tier list collapses the same way, through the arrow on its
**TIERS** header; the inspector then takes all the space the list gave up. This
chapter covers the Tier tab in full and the Preform tab's proportions/yield
fields; Optimize is Chapter 8 and History is Chapter 18.

**The tier list.** The list shows the tiers flat, in true cutting order, with
block stripes and headings, the step number and the full indices of each tier. A
mark on each row says its state (a tick or a triangle), with marks for frost and
links. The "..." button at the end of a row (**Actions for Tier N**; a right-click
opens the same menu) holds Adopt, Pin, Add Anchor, Complete Orbit, Move Up, Move Down,
Duplicate, Split Tier…, Merge with…, Surface Finish and Delete. Above the list, **+ Add Tier** adds a new
tier and the **Add Tier Menu** beside it (**More Ways to Add a Tier**) holds Tier,
Concave Tier, the QUICK ADD items Table, Girdle and Culet, the Girdle Facet
Preset, and under the caption TO A MEET POINT, Add Culet Facets… and Add Break
Facets… (see "Facets Cut to a Meet Point," below); the **Tier List Menu** holds Adopt All and Select.

Each tab pill is a tab stop with a hover tip, and a screen reader announces
it as a tab, picked or not. A small **?** button at the right of the tab row
opens the manual page for the open tab (the Tier tab opens the tier form, the
concave form opens "Adding a Concave Tier," and so on). The **Simple**
interface (Chapter 17) hides the Tune, Run, Trials and Variants parts of the
Optimize and History tabs. The controls inside the tabs that only matter to
experienced cutters are hidden in the same way, and each tab says so with
"Some advanced settings are in use. Switch to Advanced to see them." when a
hidden control holds something other than its default.

## The Tier Form

![The inspector's Tier tab with a crown tier selected.](../../../../assets/tier_form.png)

The Tier tab has these fields:

- **Angle (deg)** — the facet's cutting angle off the girdle plane. You
  can type a plain number (`41.5`) or a small calculation (`41.5+0.3`,
  `(90-41)/2`); the app works it out and keeps the result. Start the text
  with `=` and the angle is not a fixed number any more but **follows other
  tiers** — see "Relations Between Tiers," below. With the cursor in the
  field, **Up** and **Down** change a plain number by 0.1°, with **Shift**
  by 1° and with **Ctrl** by 0.01°. The new text is worked out by the app and
  written with two decimals and a decimal point, the same on every computer.
  A blank field steps from 0. On text that is not a plain number (a
  calculation, or a relation starting with `=`) the keys do nothing, so they
  never overwrite what you typed. On an existing tier the change applies when you
  press Enter or leave the field; there is no Save Tier button. A slider and a
  Typical menu sit under the field (below).
- **Meets** — a segment (Vertex, Facets, Center, Scale, Depth, Girdle, Table; Scale only
  in Advanced) with seven choices that decide how the facet's
  depth is worked out (the full names below are what a screen reader announces):
  - **Unspecified Vertex** — the facet is cut until its plane meets some
    vertex of the surrounding geometry, with no vertex named. Use this for
    a straightforward meet where nothing needs to be spelled out (a first
    culet facet, a simple meet against whatever's already there).
  - **Named Facet(s)** — the facet is cut until its plane meets a vertex
    defined together with specific other facets, which you type into the
    field that appears (comma-separated facet names, e.g. `P1, P2, G1`).
    Type the names as the tier list shows them. A tier without a name, or
    with an old-style label such as 1 or A from a design file, is listed
    under its code (P1, C1), and that code is what the field accepts and
    shows for it. A name of its own always comes first: if one tier is
    named P2, `P2` means that tier.
  - **Center Point** (the segment **Center**) — the facets of this tier are
    cut until they meet in one point on the stone's axis, the way a pavilion
    or a crown is started. It needs no number, so the form shows no value
    field. The program places the tier, and where it places it changes
    nothing about the stone. A crown or pavilion block whose only anchors are
    Center Point tiers is placed by the program: its first Center Point tier
    (in tier order) is put at a fixed place on the axis, and every further
    Center Point tier of the block passes through the same point. When
    another tier of the same block states a depth (an Exact Scale Value, a
    Cut to Depth, a girdle thickness or a table width), that tier is the
    block's anchor and the Center Point tiers follow from their meets
    instead, exactly like **Unspecified Vertex**. Two cases are refused with
    a message that says what to do: a crown and a pavilion that are both
    placed this way, with no girdle thickness stated on any tier ("crown and
    pavilion are both cut to a center point -- give one tier a girdle
    thickness, so the two halves have a distance"), and Center Point on a
    girdle tier, a table or a culet (an angle of 0 or 90 degrees), which has
    no slope to meet on the axis.
  - **Exact Scale Value** — you type a real number directly: an authored
    dimension, not a derived one. This is how you set an **anchor** (see
    Chapter 3). The field's own hint reads "a real dimension, e.g. girdle
    half-width." A small calculation works here too (`0.5+0.15`).
  - **Cut to Depth (mm)**, **Girdle Thickness**, **Table Width** —
    the three real-world **targets**: depth in millimeters, girdle thickness
    and table width in millimeters or in percent of the stone's width (the
    **mm | %** switch beside the value) — see "Targets: Cut to Depth, Girdle
    Thickness, Table Width," below.

  The Simple interface leaves **Exact Scale Value** out of this list, because
  an anchor is an authoring tool most designs never need. **Center Point**
  shows in both interfaces. A tier that
  already uses Exact Scale Value still shows it (and so does the **Girdle
  Facet Preset** button's result), so nothing is ever hidden from a tier that
  depends on it. The **QUICK ADD** items (Table, Girdle, Culet) and a row's
  **Add Anchor** menu item still make anchors in the Simple interface. Switch
  to Advanced to pick Exact Scale Value for any tier.
- **Meet Point** — under the facet names, for a saved tier while Meets is
  **Unspecified Vertex** or **Named Facet(s)**: which corner of the stone the
  facet is cut to. It reads **Chosen by the solver** (Vertex) or **Shallowest
  of the names** (Facets) until you pick a corner, with a **Pick in View**
  button that starts the pick in the Solid view (Chapter 13, "Picking a Meet
  Point"). Once a corner is picked, the row shows the names of the three
  tiers that meet there (for example `P1 · P2 · G1`) and two buttons:
  **Pick…** to choose another corner and **Clear** to forget it. While the
  pick is running the row says **Picking in the view…** and the button is
  **Cancel Pick**. "How the Meets Modes Choose a Corner," below, says what
  the row means.
- **Name** — the last field of the form: the facet's name, referenced by other
  tiers' "Named Facet(s)" field and shown in the tier list and cutting instructions.
  A name cannot repeat another tier's name, nor the code another tier is listed
  under. For a tier that is listed under its code, the field shows that code;
  leaving it there keeps the label the tier has in its design file, and typing
  another name renames the tier.
- **Indices** — which index position(s) on the gear this tier occupies.
  A single value for one facet, several for a symmetric family (e.g.
  `0, 12, 24, 36, 48, 60, 72, 84` for an 8-fold family on a 96-tooth gear).
  Separate the values with commas, spaces or semicolons. Hover the label
  for a reminder.

  The index wheel is a ring, so the valid range runs from `0` up to **and
  including** the gear's tooth count. On a 96-tooth gear, `96` is allowed
  and means the same position as `0` (the app keeps the number exactly as
  you typed it, so a file that writes `96` still saves as `96`). A number
  above the tooth count, or below `0`, is refused with a message that
  names the range ("Indices run from 0 to 96 on this gear."). Listing the
  same position twice is refused as well, and `0, 96` counts as a repeat
  because both name one position.

  Two shorthands save typing. `start:step:stop` counts from `start` in
  steps of `step` and stops before `stop`, so `0:12:96` gives the eight
  values `0, 12, 24, 36, 48, 60, 72, 84`. A number followed by `xN` spreads
  `N` evenly spaced copies around the wheel, so `12 x8` gives
  `12, 24, 36, 48, 60, 72, 84, 0`. Values the shorthands generate wrap
  around the wheel, so they never run off the end.

When a save is refused, the message appears directly under the field it is
about (Angle, the Meets value, Name or Indices), and that field gets a red
border. Start typing in the field and the message clears. A message that
belongs to no single field appears at the bottom of the form.

A **Girdle Facet Preset (90°, Scale = 1)** button sits with the form
fields. Click it to fill Angle, Meets, and the scale value in one step —
`90`, **Exact Scale Value**, and `1` — the exact combination Chapter 7's
worked example sets by hand for its own girdle tier. It only fills the
form; you still type the Name and Indices and click **Add This Tier** yourself.
Use it any time you are about to author a girdle anchor and want the
three number fields right on the first try, rather than typing `90` and
remembering that the girdle's own scale convention is a half-width, so `1`
is a natural starting value.

The tab's title reads "Add Tier" when you are creating a new row, or "Tier
#N" when editing an existing one (click a row, or select it any other
way — Chapter 3 — to load it here). A new tier is only written when you click
**Add This Tier** at the bottom of the form. An existing tier has no save button:
each field applies when you press Enter or leave it, and an edit that changes
nothing spends no undo step. A **New** button clears the form back to add-mode
without touching the tier list.

A new tier can also be started without the form: the Solid viewport's
**Slice** mode lets you draw a line across the stone and adds the tier it
defines, snapped to the index wheel, in one undo step (Chapter 13, "Slicing a
New Facet with the Mouse").

**Editing does not re-solve.** Applying a tier edit (or Add This Tier, or Remove,
or Apply Preform) updates the tier list's angles and index positions
immediately, but deliberately does *not* run a fresh solve — that is
Chapter 5's job, and it can take real time on a large design. Instead the
state marks of the rows change to the amber triangle ("Not solved yet"), and the
status strip is marked visibly stale,
until you click **Solve** (or until auto-solve runs, if you turned it on).
Undo and Redo follow the same rule; their exact behaviour is under "Undo and
Redo," below.

For an already-saved tier, the Tier tab also shows a read-only **Solved**
section once you have loaded that row: its mast, its block, its solve
method (with the same one-line explanation the row's state mark shows on
hover), its margin over the critical angle, its orbit shape, which other
tiers it actually meets (by name, e.g. "meets tier 3 (C1)"), and its own
manufacturability warning, if it has one.

## How the Meets Modes Choose a Corner

A cutter often asks: "How does the solver choose a vertex, and can I pick
one?" A facet's plane has to stop somewhere, and the stone cut so far usually
has more than one corner it could stop at. The three modes that point at
corners decide it differently:

- **Unspecified Vertex.** You name nothing, so the solver decides. It looks
  at the corners of the stone cut so far, cuts the facet in past the point
  where it first touches the stone, and stops at the first corner it reaches
  after that. A first culet facet or a simple meet against whatever is there
  needs nothing more.
- **Named Facet(s).** You name the facets, for example `P1, P2, G1`. The
  facet is cut until its plane reaches a corner where the named facets meet.
  When those facets meet in only one corner, that is the answer. When they
  meet in more than one (a symmetric set of facets often does), the solver
  takes the **shallowest** of them, the one nearest the outside of the stone.
- **A picked corner.** You click the corner in the Solid view. The facet is
  then cut until its plane passes through exactly that corner, whatever the
  shallowest rule would have chosen. Picking works with either of the two
  modes above and moves Meets to **Named Facet(s)**, filling the names field
  with the three tiers of the corner.

So yes, you can pick one: use **Pick in View** on the **Meet Point** row, the
**Pick Meet** pill in the viewport's **Show** menu, or the **M** key
(Chapter 13, "Picking a Meet Point").

A pick is stored as the three facets of the corner, not as a depth. If you
later change the angle of one of those facets, the corner moves and the tier
follows it. If the corner stops existing (one of its tiers is removed, or its
facets no longer meet in one point), the row says **corner lost**, the tier
goes back to the shallowest-of-the-names rule, and **Undo** brings the pick
back. If an earlier tier cuts the corner away, the row says **corner cut
away**: the tier still passes through that point, but there is no corner to
stop at, and the cutting sheet says so (Chapter 11). **Pick Again** chooses
another corner and **Clear** forgets the pick. Changing the Meets segment or
the facet names in the form also clears the pick, in the same undo step. A
duplicated or mirrored tier starts with no pick.

Some tiers cannot take a pick: nothing is cut before the tier, it is the tier
that sets the stone's size, or it is the only tier that sets the size of its
block. **Pick Meet** is then unavailable, and its tooltip says which of
these applies.

## The Angle Slider and the Typical Menu

Under the **Angle (deg)** field, a pavilion or crown tier has a slider and a
**Typical** menu. They are a quicker way to fill in the same field. The field
stays: you can still type or calculate in it, and the slider follows whatever
the field says. You get both in the Simple and in the Advanced interface.

- **Dragging.** The slider runs from 30° to 55° for a pavilion and from 15° to
  55° for a crown. A drag snaps to 0.05° and lands on a mark when it passes
  close to one; marks are drawn every 0.5°. Hold **Shift** while you drag for
  fine mode: the slider moves ten times slower and snaps to 0.01°. Pressing on
  the rail away from the round handle jumps the handle there.
- **Keyboard.** Click the slider (or Tab to it). The arrow keys then move the
  angle by 0.05°, **Shift** with an arrow by 0.01°, **Page Up** and
  **Page Down** by 0.5°, and **Home** and **End** to the two ends.
- **The green band.** On a pavilion the slider marks a green band from 1° to
  6° over the stone's critical angle. The critical angle comes from the
  design's refractive index, which is the material you chose in the Stone tab
  (Chapter 6). A line under the slider gives the numbers, for example
  "Green band: 41.4° to 46.4°". A high-index stone such as diamond has its band
  below 30°, so the slider then starts lower, at 25° for diamond, to show the
  whole band. On a crown, the line under the slider gives the usual crown
  range for that kind of stone instead.
- **Typical.** The menu lists common angles, each with a one-line reason.
  For a pavilion it offers **Standard for** your material (the middle of the
  published range for that kind of stone, raised when that would leave less
  than 2° over the critical angle), **Critical Angle + 2° (Bright, Safe)** (the
  lowest angle the margin bar calls Safe) and **Critical Angle + 4° (Extra
  Margin)**. For a crown it offers **Standard for** your material, **Low
  Crown** (25°), **Medium Crown** (32°) and **High Crown** (40°). Choosing an
  entry only fills in the Angle field. An entry that gives the same angle as an
  earlier one is left out.

Dragging the slider or choosing a preset changes the
form exactly as typing does: the margin bar under the field follows along, and
the angle applies as one undoable edit when you let go (or **Add This Tier**
commits a new tier). The
slider writes plain numbers with two decimals. If the field holds a pavilion
angle as a plain number, the margin bar reads it as a pavilion angle, so the
bar is right whether you drag, type or choose a preset.

A tier has no slider when its angle is not a free number: a girdle tier (90°),
a flat tier (the table and the culet), and a tier whose angle follows other
tiers (its Angle field starts with `=`; see "Relations Between Tiers"). The
slider dims and stops reacting while the field holds text it cannot show, such
as `41.5+` typed half way. A calculation that works out, such as `41.5+0.3`, is
shown at its result, and dragging then replaces it with a plain number.

A new tier counts as a pavilion when its Name starts with P (the rule Add This Tier
uses), so you type just the plain angle; a minus sign typed in front of the
angle does the same. Otherwise the slider treats it as a crown. The tier table
then shows the angle as a plain positive number with its side in the letter of
the tier's code.

## Losing an Unsaved Draft

If the form holds a change to an existing tier that you have not applied yet
and you pick another row in the tier table (a click, the keyboard or the row
menu), click a facet in the 3D view or the diagram, or press **+ Add Tier**
(or its menu entries for a concave tier or the girdle preset), the change is
applied first, in one undo step, exactly as Enter would apply it. Then the
form shows the tier you asked for, and nothing interrupts you.

The form asks in these cases, and it never throws your draft away without
asking. It also asks when the selection moves without a pick of yours (Undo or
Redo, Load Selected, Escape, a click on empty space, or the Table, Girdle and
Culet quick-add entries). A small amber notice appears in the Tier tab with two buttons,
**Keep Draft** (leaves your typed values exactly as they are; the table's
highlight may already show a different row, but the form still shows your
draft) and **Discard Draft, ...** (loads the new selection, discarding what
you typed):

- A new tier has not been added yet. A new tier's draft is never added by
  moving on; the notice reads "You have unsaved changes to the new tier
  draft."
- The design cannot take the change you typed, for example an angle beyond 90
  degrees. The notice reads "Your change to Tier #N cannot be applied (see the
  marked field)." and the field that was refused is marked.

## Per-Facet Editing

Once you have an existing tier loaded, the Tier tab shows a row of small
chips below the form fields, one per index position the tier occupies. If
the tier has more positions than fit, the row scrolls sideways. Each chip
carries small buttons, each at least 20 pixels square, with a hover
tip (the Simple interface keeps only the cross):

- The broken-chain button detaches *that one facet* from its symmetric
  family, leaving the rest of the tier's indices exactly as they were. Once
  detached, the chip shows a whole chain instead, and clicking it
  reattaches the facet. This is separate from, and more precise than, the
  whole-tier Detach/Reattach button below. The Simple interface leaves
  this button out.
- The snowflake button (Advanced interface) frosts or polishes *that one
  facet*; see "Frosting a Tier," below. A frosted chip is tinted.
- The cross button removes just that one facet from the tier.

The whole row of chips is **one Tab stop**, so Tab does not have to walk past
every chip to reach the fields below. With the row focused, **Left** and
**Right** move along the chips (**Home** and **End** jump to the first and the
last), **Enter** detaches or reattaches the chosen facet (Advanced only), and
**Delete** removes it. The chosen chip gets a colored frame while the row
has the keyboard, and a screen reader announces the row as a list with the
chosen facet.

Below the chip row there are two rows of controls:

- A **position** field plus **+ Add** adds one more index position to the
  tier, together with the other facets that go with it in the stone's
  symmetry. **Mirror** reflects every one of the tier's indices about
  position 0.
- (Advanced) A **teeth** field and two **Rotate** buttons turn every one of the
  tier's indices around the gear by that many teeth. The button with the
  counter-clockwise arrow moves them up to higher index numbers; the one
  with the clockwise arrow moves them down to lower ones. Hover a button to
  see which is which. The Simple interface leaves this row out.

The position field and the teeth field take a plain number or a small
calculation (`24`, `96/4`, `(2+1)*2`), worked out by the app the same way as
the Angle field. If the text cannot be read, a message in the corner says why
and nothing changes. Pressing **Enter** in the position field is the same as
clicking **+ Add**.

None of these touch the design until you act on them — unlike the
Angle/Meets/Name fields above, they apply immediately as their own undoable
edit, one action at a time.

## Frosting a Tier

A frosted facet is cut with a matte, light-scattering finish instead of a polished
one. Below the chip rows the Tier tab has a **Finish** row with a **Frosted** tick
box: tick it to frost every facet of the loaded tier, clear it to polish them
again. To frost only some facets, use the snowflake button on their chips
(Advanced interface); the tick box then stays clear and a note reads "Some facets
of this tier are frosted; they are marked on the facet chips." Each change applies
at once as one undoable edit. The tier table marks a frosted tier with a small
frost icon in its row (Chapter 3). The renders show the frosting, the cutting
sheet says so, and it is saved in the design file and in a Gem Cut Studio export
(Chapter 11). The tilt curves follow it too (Chapter 14); the live Checks numbers
and the optimizer's scores still treat every facet as polished. The Stone tab's
**Frosted Girdle** switch (Chapter 2) is a separate, stone-wide setting for the
girdle band.

A frosted facet is a **Ground** facet (roughness 0.45), and the tier table's right-click **Surface Finish** menu offers the finer and coarser grains **Ground (Fine)** and **Ground (Coarse)** next to the polish grades **Mirror**, **Fine**, **Commercial** and **Prepolish** (Chapter 26).

## Detach and Reattach

When a tier's Indices list names more than one position, the app treats
those positions as one symmetric family (an orbit — Chapter 3). By default,
editing that tier (applying a field) is meant to move the *whole*
family together, keeping the design symmetric.

The **Detach** button (in the row's Tier Actions) exempts every one of that tier's
positions from this automatic orbit-consistency handling — the button then
reads **Reattach**, letting you put it all back. Use it when you genuinely
want a deliberately asymmetric design; leaving a tier attached is the
correct default for anything meant to stay symmetric. For detaching a
*single* facet out of an otherwise-attached tier, use the per-facet chip
controls above instead.

Editing a detached tier's other fields rebuilds the
tier from the form and clears the Detach flag back to attached. Only the
dedicated Detach/Reattach button itself preserves the flag across other
edits — if you need a tier to stay detached, re-detach it after any such
tier edit.

**In the Simple interface** the Detach/Reattach button on a row, the per-facet
detach buttons on the chips, the Cheater Offset row and the imported-meet
details are hidden, not removed. Nothing about the design changes when you
switch between Simple and Advanced. When the tier you are looking at is
detached, has a cheater offset or has an imported meet, the Tier tab says
"Some advanced settings are in use. Switch to Advanced to see them." and the
table's toolbar says the same when any tier is detached.

## Preform, Proportions, and Yield

The inspector's **Preform** tab holds three groups, none of them tied to
any one selected tier — they describe the whole design. The Simple interface
keeps the shape, Half-Width, Length / Width, Depth, the proportions and the
Girdle Width; it hides the Girdle Y-Offset, the Specific Gravity Override,
the line naming where the effective RI came from and the Specific Gravity the
estimate used. They keep their values, and a line reads "Some advanced
settings are in use. Switch to Advanced to see them." when the Y-Offset or the
override holds one.

- **Preform** — the rough's shape (Block or Cylinder, or the planned piece
  described below), Half-Width, Length /
  Width, Depth and the Girdle Y-Offset, with an **Apply Preform** button.
  Every number field takes a number or a small calculation (`1.2+0.1`,
  `3/2`), and each of the four has a slider under it:

  | Field | Slider range |
  | --- | --- |
  | Half-Width | 1 to 3 |
  | Length / Width | 1 to 2.5 |
  | Depth | 1 to 3.5 |
  | Girdle Y-Offset (mm) | plus and minus half the Depth, in millimeters |

  The stone's girdle half-width is 1 in these units, so a rough is never
  narrower than 1. Block and Cylinder roughs use the same ranges, because both
  have to enclose the same stone. The sliders move in steps of 0.05 (0.01 with
  **Shift**) and take the same keys as the angle slider (see "The Angle Slider
  and the Typical Menu"). The Y-Offset slider works only once a **Girdle
  Width (mm)** is set in the Yield group, because its range is in
  millimeters; until then it is dimmed and says so. A slider only fills its
  field in and marks the tab "not applied yet" (the **Apply Preform** button is
  highlighted and shows an asterisk); nothing changes in the design until you
  click **Apply Preform**. A slider dims when its field holds text that is not a number.

  **A planned piece.** A design opened with **Open in Editor** from the Rough
  Planner (Chapter 15) can carry a third kind of rough: the *planned piece*. It is
  the sawn piece of rough that the planner's first stone of that design comes from,
  clipped by the rough's own outline where that outline reaches into the piece,
  and turned and scaled into the design's own frame. Unlike a Block or a Cylinder
  it can have any number of flat sides, as long as the piece is convex. The tab
  shows it by its bounding box in the number fields, and a note under the shape
  box says where it came from, for example: "Planned piece from the Rough Planner:
  Saved plan "Aqua pebble", result 3, stone 1 (14 planes). The fields show its
  bounding box; Apply Preform replaces it with the shape above." Until you click
  **Apply Preform**, the piece stays as it is. The Cut slider's left end (Chapter 13),
  the yield figures, the rough-fit warning (Chapter 5) and the rendered rough all
  use the piece itself, not its bounding box. **Apply
  Preform** replaces the piece with the Block or Cylinder chosen in the shape box,
  at the size in the fields, as one undoable edit. From then on the sliders and
  fields describe that replacement. The piece is saved in the design file, so the
  design opens with it again.
- **Proportions** — the figures a cutter actually quotes, worked out from
  the last Solve: table size and length-to-width on one line, then Crown
  Height, Pavilion Depth, and Total Depth each on their own line. Every one
  of these reads "-" rather than a misleading zero whenever the design does
  not currently solve, or has no girdle plane to measure a depth from.

  Table %, Crown Angle, Pavilion Angle, Total Depth %, and Girdle % each
  carry a small **verdict chip** next to the number — **Within**, **Near**,
  or **Outside** a reference window, with a one-line reason on hover. The
  windows depend on the design's own shape (only a round-brilliant-family
  schedule gets a dedicated window today — anything else falls back to the
  same generic range) and material band (diamond's own tighter AGS/GIA
  "Excellent" round-brilliant ranges above RI 1.8; a wider, widely published
  lapidary rule-of-thumb range — 40-43° pavilion, 30-40° crown — below it).
  These are guidance, not a grading report: a chip reading Outside is a
  prompt to look closer, not a verdict on the design's worth. No chip is
  shown at all when there is nothing to judge yet (the design does not
  currently solve/close).

  The figures here are read-only. A line under them says where the girdle
  thickness is set: on the Tier tab, with **Girdle** in a tier's **Meets**
  row (see "Setting the Girdle Size").
- **Yield** — the effective-RI readout and its source, Girdle Width
  (mm; the same value as the Stone tab's Girdle width, so editing either changes both), a Specific Gravity Override for the carat estimate (blank uses the
  specific gravity of the material set in the Stone tab — Chapter 6; both
  fields take a number or a small calculation, such as `6.5+0.25`, and have no
  slider because they are measured or looked up, not tuned). The fields say
  "Enter applies": a value applies when you press Enter or leave the field (there is
  no Apply Yield Inputs button now). The group also shows the resulting
  Volumetric Yield, Est. Carat Weight, and Specific Gravity Used, each
  blank until the next Solve.

## Inline Angle Editing

The angle cell of each tier-list row is itself editable — you don't have to load a
tier into the Tier tab just to nudge its angle. A single click on the angle
cell **selects that row**, the same as clicking anywhere else in it (see
"Selecting a Tier" in Chapter 3). To edit the value in place,
**double-click** the cell (or select the row and press **F2**): it turns
into a text field, and you type a new number, then either press **Enter**
(commits) or click elsewhere to move focus away (also commits). Press
**Escape** to back out without changing anything.

Typing something that isn't a valid number is rejected with a toast and the
cell reverts to the tier's real angle — it never silently keeps invalid
text on screen. Committing the exact same value the tier already has is a
silent no-op: it doesn't spend an undo step.

The cell takes the same kinds of text as the form's Angle field: a number,
a small calculation (`41+0.5`), or a calculation that names another tier
(`P1-2` means "the angle of P1, minus 2", worked out once). Text that starts
with `=` (`=P1-2`) makes the angle *follow* P1 instead — see "Relations
Between Tiers."

A tier whose angle follows a relation shows a small link icon in this cell,
and its tooltip reads "Angle follows: P1 - 2." Double-click and F2 do not
open an editor on such a cell — they show the hint "This angle follows a
relation. Edit it in the Tier form." instead.

Every commit here is a real, undoable edit — press **Undo** to step it back
like any other change — and, like every other tier edit, it marks the
design stale (the rows' state marks and the status strip) until you next click Solve, or
until auto-solve picks it up if it's turned on (Chapter 5).

## Nudging an Angle with the Keyboard or Scroll Wheel

With the inline angle cell open for editing (or with focus in the tier
form's own **Angle (deg)** field), the arrow keys step the value without
retyping it:

| Keys | Step |
| --- | --- |
| Up / Down | ±0.1° |
| Shift+Up / Shift+Down | ±1° |
| Ctrl+Up / Ctrl+Down | ±0.01° |

In the tier list the arrows change the number the angle cell shows: Up makes it
bigger and Down makes it smaller, for a crown tier and a pavilion tier alike. A
pavilion tier's angle is stored as a negative number, but the list prints it
without the minus sign (the letter of the tier's code says which side it is on), and the
arrows follow what you see; the minus sign stays. A tier stops at 0° on its own
side instead of crossing into the other block.

The scroll wheel over the tier list's inline angle cell does the same
±0.1° step, but **only** while that cell is already open for editing, or
while you hold **Ctrl**. An ordinary scroll over the angle cell otherwise
just scrolls the tier list, like scrolling over any other cell.

**Inline cell vs. the form field.** A nudge on the tier list's inline
angle cell applies immediately as a real, undoable edit against that tier
— exactly like committing a typed value. A nudge on the Tier tab's own
Angle field, by contrast, only adjusts the form's scratch text; on an existing
tier it applies when you press Enter or leave the field, and a brand-new "Add
Tier" draft that doesn't exist in the design yet stays local until you click
**Add This Tier**.

Nudging the same tier repeatedly in quick succession (within about half a
second between keystrokes/scroll ticks) collapses into a single undo step,
so pressing Undo once after a burst of nudges reverts the whole burst, not
just the last step.

You can also change a tier's angle by dragging a handle on its facet in the
Solid viewport, with snapping and live feedback; see Chapter 13, "Dragging a
Facet: The Angle, Depth and Index Handles".

## Duplicating a Tier

Choose **Duplicate** in the "..." menu of a tier's row (**Actions for Tier N**), or select a
row and press **Ctrl+D**, to insert a copy of it right after it in the tier
list. The copy keeps the same angle, indices, and constraint, gets the same
name with a trailing apostrophe (e.g. `P1` → `P1'`), and the tier list's
selection moves to the new copy so you can immediately start editing it.
Duplicating is one undoable `Add Tier` edit, like typing a new tier by hand
and clicking Add This Tier.

## Facets Cut to a Meet Point

Four commands build a change that Design Paths (Chapter 31) also builds, so that you can make it by hand: **Add Culet Facets…**, **Add Break Facets…**, **Split Tier…** and **Merge with…**. They differ from **+ Add Tier**, which gives you a tier with a depth you set yourself. These commands never leave a new tier with a free depth: each new facet is cut to a corner that the stone cut so far offers (Chapter 11, "Meet Points on the Sheet"), and the whole result must pass the same check that Paths uses. The check needs a closed stone, a level girdle when yours is level, a girdle band not thinner than four fifths of yours, no facet too small to polish or vanishing, indices on the gear and complete around the symmetry, safe angles, and no tier meeting a tier that is cut later. They need no weakness to be found first, and they do not need the Paths view.

**Where they are.** **Add Culet Facets…** and **Add Break Facets…** are in the Add Tier Menu, under their own caption **TO A MEET POINT**, after the Girdle Facet Preset. (The QUICK ADD item **Culet** adds a single flat culet tier; the new command adds facets near the culet that are cut to a meet point.) **Split Tier…** and **Merge with…** are in the "..." menu of a tier's row. The command palette (Chapter 19) has **Add Culet Facets**, **Add Break Facets**, **Split Selected Tier** and **Merge Selected Tier With Another**. A guided lesson that locks Add Tier locks them too.

Each command opens a small window beside the stone. The window does not close when you click elsewhere, so you can turn and click the stone while it is open. **Cancel**, the apply button, **Esc** in the angle field, a change to the design, or starting another command closes it.

**The ghost.** While a window is open, the stone shows the result of the choices as a ghost, the same way an Optimize candidate previews. Nothing in the design changes until you press the apply button. The apply button is one undo step: a single Ctrl+Z puts everything back, and a message says what was added, for example "Added culet facets as P4. Undo takes them back."

### Add Culet Facets…

"New facets near the culet, cut to a meet point after P2. Shown as a ghost on the stone." The fields:

- **Index Set** — the sets the gear and the symmetry allow, at most six, such as "0, 16, 32, 48, 64 (as P1)": the index sets of existing tiers of the pavilion, the positions halfway between neighboring facets, and those shifted by one tooth.
- **Angle** — the cutting angle, in the app's angle field: a plain number in degrees, Up and Down step it by 0.1° (Shift 1°, Ctrl 0.01°). It starts at the first angle the builder tries, a few degrees below the lowest pavilion angle. The hint beside it reads, for example, "at least 36.3°": the critical angle of the material plus 2°. It takes no calculation and no relation, only one number.
- **Meet At** — the corners of the stone cut so far that the new facets can reach, named by their facets, for example "P1 · P2 corner". The facets must stay near the culet.
- **Cancel** and **Add**.

### Add Break Facets…

"New facets between the girdle and the main facets, cut to a meet point on the girdle line. Shown as a ghost on the stone." It has the same fields, and a **Side** row, **Pavilion** or **Crown**. The window opens on the pavilion side; if no break can be built there but can be built on the crown side, it opens on the crown side. The meet is a corner on the girdle line, so the girdle stays level.

### Split Tier…

Only a pavilion tier can be split. "Each P1 facet becomes two, turned apart by the tooth offset; both keep P1's meet." The fields are **Tooth Offset** (**±1**, **±2**, **±3**: how many gear teeth the two new tiers turn to either side) and **Angle** (starting at the tier's own angle, with the hint "for both new tiers"). A line under them says what results, for example "P1 becomes two tiers of 5 facets, 1 tooth either side." The buttons are **Cancel** and **Split**.

### Merge with…

The tiers of the same side that the command can merge with are listed under **WITHIN 2.5°**, each with its angle ("P3 · 44.40°"): neighbors within 2.5° whose index sets interleave. Choose one: "The tier you choose is merged into P1: one tier with both index sets and the mean angle. Shown as a ghost on the stone." A line under the list says what results ("P1 and P3 become one tier of 10 facets at 44.50°."). The buttons are **Cancel** and **Merge**. A tier that meets the removed one by name gets its constraint rewritten. When no neighbor qualifies, the menu item is dimmed and its tooltip reads "No neighbouring tier of this block is within 2.5° on interleaving indices."

### When a Command Refuses

A command refuses where the check refuses. In the window the apply button is dimmed and a sentence stands under the field it is about, in the words of the failed rule, for example:

- "No meet point for these facets on the stone as cut." — and **Meet At** is dimmed and reads "No corner on the stone as cut".
- "A pavilion facet must be at least 36.3°, 2° above the critical angle." — under the angle field, which is marked invalid, as it is for text that is not a number.
- "The angle must be below 41.20°, the lowest pavilion angle."
- "The girdle would not stay level." / "A facet would be too small to polish." / "The index set would not repeat evenly around the stone."
- "Only a pavilion tier can be split." / "This side has no wide main tier that reaches the girdle."

If the design changed while the window was open, it says "The design changed while this window was open. Open it again." If the design does not solve yet, "The design does not solve yet, so the stone cannot be read." The command palette opens the same window, so a refusal reads the same there.

## Reordering Tiers

**Move Up** and **Move Down** in the "..." menu of a tier's row, or **Alt+Up** / **Alt+Down** on the
keyboard-selected row, swap that tier with its neighbour in the table. Each
swap is its own undoable edit. The table order decides the cutting order
inside each side of the stone: the pavilion and girdle tiers are cut first, in
table order, then the crown tiers, and the table tier last, wherever it sits in
the list. A tier that meets a facet further down its side of the list is still
cut after that facet: the cutting sheet puts it just after the last facet it
meets (Chapter 11).

## Keyboard Navigation in the Tier List

Click anywhere in the tier list to give it keyboard focus, then:

| Key | Action |
| --- | --- |
| Up / Down | Select the previous/next row (this *is* a real selection — see below — not just a cursor) |
| Home / End | Select the first/last row |
| Page Up / Page Down | Select 10 rows back/forward |
| Enter | Select the highlighted row (redundant with Up/Down, kept for habit) |
| Delete | Remove the highlighted row (Backspace does **not** do this — it is left free for text fields) |
| Ctrl+D | Duplicate the highlighted row |
| Alt+Up / Alt+Down | Move the highlighted row up/down in the table (and so in the cutting order of its side of the stone) |
| F2 | Open the highlighted row's angle cell for inline editing |
| Space | Add/remove the highlighted row from the multi-select group (the keyboard twin of Ctrl+click) |
| Ctrl+click a row | Add/remove that row from a multi-select group |
| Shift+click a row | Select the whole range from the last-selected row to this one |
| Tab | Move on to the buttons of the highlighted row, then out of the list |

Up/Down/Home/End/Page Up/Page Down select immediately; there is no separate
"keyboard cursor" that needs Enter to load the row. The window's other global
shortcuts (Ctrl+Z/Y/S, Ctrl+F, Ctrl+E, Ctrl+1/2/3, F5, Escape — Appendix B) still
work while the tier list has keyboard focus.

The whole list is **one Tab stop**, so a long list does not put a Tab stop on
every button of every row between the list and the rest of the window. Tab
from the list walks the buttons of the row you are on (Adopt, Pin, Detach,
Anchor, the move arrows, Duplicate and Remove, as far as the interface shows
them); the other rows' buttons are not Tab stops, though a mouse or a screen
reader still reaches them. Every button has a hover tip, a colored ring while
it has the keyboard, and answers Space and Enter. A screen reader announces the
list as "Tiers" and each row with its name, angle and state. In the Simple
interface (Chapter 17) the Adopt, Pin, Complete Orbit and Detach / Reattach
items of the "..." menu, Adopt All and the Steps / Mirror tools are left out.

## Selecting Several Tiers for a Batched Nudge

Ctrl+click a tier row to add it to a multi-select group (Ctrl+click again
to remove it) — selected rows get a cyan outline, and a small bar above the
table shows "N selected" with **Clear** and **Delete** buttons once two or
more are selected (Chapter 3).

Shift+click a row to select the whole range between it and whichever row
you selected last, inclusive of both ends, the spreadsheet convention.
Unlike Ctrl+click, which only ever adds or removes one row, a Shift+click
always replaces the current selection with the new range. If no row has
been selected yet in this session, Shift+click just selects that one row;
there is nothing yet to range from.

With two or more tiers selected, nudging
*any one of them* (inline cell arrows/wheel, not the form's field) moves
every selected tier's angle together, by the same step, as a single
undoable edit — one Undo reverts the whole group's nudge at once. Delete on
the "N selected" bar removes every selected tier as one Undo step per tier.

The bar also has an **Offset** box and button that move the whole group by a
number of degrees you type. Like the arrows, it moves the angles the list shows:
a positive number makes every selected angle bigger, crown and pavilion tiers
alike. The box takes a plain number or a small
calculation (`0.5`, `-0.25`, `1/4`, `0.3+0.2`), worked out by the app the same
way as the Angle field, with a decimal point on every computer. If the text
is empty or cannot be read, a message in the corner says so and nothing
changes. The offset moves every ticked tier; you do not have to click a row
first. Like any nudge it is one undoable edit.

## Removing a Tier

Click the **×** button on a tier's row, or select it and press **Delete**,
to remove it. Like every other edit in this list, removing a tier marks the
design stale; click Solve afterwards to see whether it still closes.

## Undo and Redo

The **Undo** and **Redo** buttons step backward and forward through your
edit history (adding, saving, removing, detaching, reordering, and
per-facet editing of tiers; applying a preform; adopting a meet; a
Retarget; applying an Optimize result). They are grayed out when there is
nothing to undo or redo in that direction, and their hover text (and the
Edit menu) says exactly what they will do — "Undo: Set P1 angle to
41.0 degrees," for instance — instead of a bare "Undo."

What Undo and Redo do, step by step, and what they leave for you:

- **They do not run Solve.** The design is put back exactly as it was, but
  the numbers that come from a solve are not recomputed. The rows'
  state marks, the solved readout in the Tier tab and the status strip
  are marked stale, the same way they are after a tier edit. A Deep Solve or
  Optimize result that is still on screen is marked "Stale: Design
  Changed". Click **Solve** to bring them up to date; if you turned
  auto-solve on (Chapter 5), it starts by itself after a short pause, and
  only on a design small enough for your chosen time limit.
- **The 3D preview is rebuilt at once.** The Solid viewport shows the
  restored design straight away, so the picture can be ahead of the numbers
  for a moment.
- **Your selection stays if it can.** The selected row stays selected when
  its row number still exists after the step, and its form is filled in again
  from the restored design. If the step added or removed a tier above it, that
  row number now shows a different tier. When the row number no longer exists
  (undoing an Add Tier on the last row, for instance), nothing is selected and
  the Tier tab goes back to "Add Tier". Tiers you ticked for a group (Select)
  follow their tiers when the rows shift, and drop out when their tier goes.
- **A draft is not silently lost.** If you were typing into the form and the
  step changes the tier you are editing, the Tier tab shows a notice ("Tier #N
  changed in the design after you started this draft") with **Reload From
  Design** and **Keep Draft**; if the selection moves to another tier, the
  change is applied first, and "Losing an Unsaved Draft," above, says when the
  form asks instead.
- **One step at a time.** Each press moves exactly one entry of the history;
  the History tab (Chapter 18) can jump several at once.

To see every step at once, with a small picture of the design at each one,
and to go straight back to the one that looked good instead of pressing
Undo over and over, open the inspector's **History** tab (Chapter 18).

## Row Identity and Cheater Offsets

Every row in the tier table carries a stable identity of its own
(`TierId`, `pleochroma-cut-core/src/design/tier_id.rs`) that survives
add/remove/move/undo — a manufacturability warning badges the row it is
about directly, instead of the badge silently drifting onto the wrong row
if you insert or remove a tier above it before reading the warning.

A cheater/azimuth offset you record on a tier (the same field the cut sheet
prints) rotates that tier's own facet plane(s)
about the vertical axis before the solid, the tracer and the diagram build
from it — a positive offset rotates counter-clockwise about the vertical
axis.

## Setting the Girdle Size

"Girdle size" can mean two things, and each is set in its own place:

- **How thick the girdle is.** Select the girdle tier (the tier at 90°) in
  the tier table, open the **Tier** tab, and pick **Girdle** in the **Meets**
  row. Type the thickness in the value field, then choose **mm** or **%** on
  the switch beside it: millimeters, or a share of the stone's width (2 % on a
  7 mm stone is 0.14 mm). Solve, and the program moves that tier until the
  whole girdle is as thick as you typed. The Preform tab's **Girdle
  thickness** line and its **G/W** figure show the result. A millimeter value
  needs the stone's diameter (below); a percentage does not. The details are
  in "Targets: Cut to Depth, Girdle Thickness, Table Width" below.
- **How wide the stone is** (its girdle width). Type it in millimeters in
  **Girdle Width (mm)** in the Preform tab's Yield group, or in **Girdle
  width** on the Stone tab; they are the same value. It sets the stone's
  real size for the carat estimate, the color depth and every millimeter
  figure. It does not change the stone's shape.

## Targets: Cut to Depth, Girdle Thickness, Table Width

A tier can carry an authoring-level **target** instead of a raw scale
value — three of the Meets combo's choices (Depth, Girdle and Table; Center
Point, which carries no number, is described with the Meets list above):

- **Cut to Depth (mm)** — the facet's own plane offset, stated directly in
  millimeters rather than the model-unit scale value **Exact Scale Value**
  uses. Converts through the design's own mm-per-unit scale in one pass: the
  design is solved once with this tier bootstrapped at mast `0.0` to measure
  its own width, the millimeter figure you typed is converted to a mast
  through that measurement, and that mast becomes the tier's real scale
  reference.
- **Girdle Thickness** — searches (bisects) this tier's own mast until
  the *whole design's* girdle is as thick as the figure you typed (millimeters
  or a share of the stone's width, see below),
  measured at the girdle line: the corners where girdle facets meet and the
  ends of level edges, the same figure the Preform tab's Girdle Thickness
  readout shows. On a girdle that is not level it is the thinnest point of
  the line. The V-shaped scallops that break facets cut into the girdle
  facets between those corners do not count. A design with no girdle line
  is measured over the girdle facets' full height, as before. Put it on the
  girdle tier: moving the girdle in or out changes its thickness all round.
  On a crown or pavilion tier the search moves only that tier, and a crown or
  pavilion facet can only make the girdle thinner than the other tiers leave
  it. When another tier with an exact scale value also reaches the girdle
  (the crown facets between this tier's, say), a thicker girdle is out of
  reach (see below).
- **Table Width** — searches (bisects) this tier's own mast until the
  table facet's own measured width matches the figure you typed
  (millimeters or a share of the stone's width).

**Millimeters or a share.** Girdle Thickness and Table Width take their value
in millimeters or in percent of the stone's width. A **mm | %** switch (the
labels **Millimeters** and **Percent of the Stone Width**) sits beside the
value field; the field holds the number only, and its accessible label reads
**Value in Millimeters** or **Value in Percent of the Stone Width**. When you
pick Girdle or Table for a tier that had another choice, the switch starts on
**%** if the design has no stone size (no Girdle Width) and on **mm**
otherwise. A share and the millimeter value that equals it give the same
stone: 2 % on a 7 mm stone is 0.14 mm. A share needs no stone size, while a
millimeter value does. Cut to Depth stays in millimeters.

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
Solved section of the Tier tab shows the *resolved* scale reference once the
design has solved, the same as for any other tier. Changing the Meets combo away from a target
kind and saving clears the target — the tier goes back to being an ordinary
meet/scale-reference tier, exactly as if the target had never been set.

### When a Target Cannot Be Resolved

Three things can stop a target from resolving into a real mast; each
surfaces as the status strip's (and the Solve toast's) problem text, the same
way a missing anchor does:

- **No girdle width set.** *"a millimeter target needs a girdle width — set
  Girdle Width (mm) on the Preform tab."* This is raised only for a
  millimeter target.
  Remedy: set **Girdle Width (mm)** on the Preform tab's Yield group,
  then Solve again, or state a girdle thickness or table width in percent,
  which needs no stone size.
- **The bisection search could not bracket the target.** *"tier N's target
  could not be bracketed — widen or remove it."* This means the millimeter
  figure you typed is outside what the design can physically produce (for
  example, a table width wider than the preform itself allows). Remedy:
  type a more plausible figure, or clear the target and author an ordinary
  **Exact Scale Value** instead.
- **A girdle thickness a crown or pavilion tier cannot reach.** *"tier N's
  girdle thickness of 3% is out of reach: moving tier N gives 1.4% at most."*
  Every position of the tier left the girdle thinner than you asked for: the
  other tiers that reach the girdle hold it there, and this tier can only cut
  it thinner. The figure after "gives" is the thickest girdle the search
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
Undo button reads "Undo: Set P2 = P1 - 2" or "Undo: Clear relation for P2."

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
Solid viewport its **angle handle is
hidden** — only the depth and index handles are drawn — and the hint line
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

The **Steps / Mirror** panel above the tier list generates a ladder of step
cuts. Tick **Keep Linked** before **Generate** and every tier after the first
gets a relation to the first (`Step1 + 2`, `Step1 + 4`, and so on), so
"later changes to the first tier move the others by the same steps."
Without the tick the ladder is made of ordinary tiers, as before.

### Saving and Exporting

Relations are saved with the design (Chapter 11 describes the file version).
An `.asc` file has no way to say "follows," so exporting one writes each
tier's current angle as a plain number.

### Numbers Elsewhere

The same small calculations work in the other number fields of the Tiers tab:
the Exact Scale Value, the Cheater Offset, the Preform Half-Width, Length /
Width, Depth and Y-offset, the Girdle Width and Specific Gravity Override
of the Yield group, the gear reference angle and the Symmetry Order (which
must work out to a whole number), the multi-select **Offset** box, and the
position box of **+ Add** and the teeth box of **Rotate** in the Tier tab.
Hover the Angle, scale value, Cheater Offset, Offset or a Preform label for a
reminder.

## Next Steps

Continue to Chapter 5 to solve the design and read what its status
messages mean.
