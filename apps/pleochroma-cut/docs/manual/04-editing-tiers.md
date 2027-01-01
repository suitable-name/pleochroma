# 4. Editing Tiers

## What You Will Do

This chapter covers the inspector's Tier tab: adding a new facet tier,
editing an existing one, detaching a tier (or a single facet within it)
from its symmetric family, reordering and removing tiers, and undo/redo.
It also covers the tier table's faster paths — inline angle editing,
keyboard nudging, duplicating a tier, and navigating the table from the
keyboard — for when you're adjusting angles on an already-built design
rather than typing a whole tier from scratch.

## The Inspector

Below the tier table, a resizable, collapsible inspector has four tabs:
**Tier**, **Preform**, **Optimize** and **History**. The cut order is on the
Cutting Instructions place (Chapter 3). The inspector sits in the **Tiers** tab
of the side panel. Clicking a tab pill also re-expands the panel if
it was collapsed. The tier table collapses the same way, through the arrow on its
*TIERS* header; the inspector then takes all the space the table gave up. This
chapter covers the Tier tab in full and the Preform tab's proportions/yield
fields; Optimize is Chapter 8 and History is Chapter 18.

**The tier table.** The table shows the tiers flat, in true cutting order, with
block stripes and headings, the step number and the full indices of each tier. A
mark on each row says its state (a tick or a triangle), with marks for frost and
links. The **...** button at the end of a row (a right-click opens the same menu)
holds **Adopt**, **Pin**, **Complete Orbit**, **Detach** or **Reattach** (these
five in the Advanced interface), **Add Anchor**, **Move Up**, **Move Down**,
**Duplicate**, **Add to Selection** or **Remove from Selection** (see "Selecting
Several Tiers for a Batched Nudge"), **Surface Finish**, **Split Tier...**,
**Merge with...** and **Delete**. Above the table, **+ Add Tier** adds a new
tier and the menu of the arrow beside it (announced as More Ways to Add a Tier) holds Tier,
Concave Tier, the QUICK ADD items Table, Girdle and Culet, the Girdle Facet
Preset, and under the caption TO A MEET POINT, Add Culet Facets... and Add Break
Facets... (see Chapter 34, "Facets Cut to a Meet Point"); the **...** menu beside the filter box holds **Adopt All** and **Select**.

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
  with `=` and the angle is not a fixed number any more but *follows other
  tiers* — see Chapter 34, "Relations Between Tiers". With the cursor in the
  field, Up and Down change a plain number by 0.1°, with Shift
  by 1° and with Ctrl by 0.01°. The new text is worked out by the app and
  written with two decimals and a decimal point, the same on every computer.
  A blank field steps from 0. On text that is not a plain number (a
  calculation, or a relation starting with `=`) the keys do nothing, so they
  never overwrite what you typed. On an existing tier the change applies when you
  press Enter or leave the field. A slider and a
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
    Type the names as the tier table shows them. A tier without a name, or
    with an old-style label such as 1 or A from a design file, is listed
    under its code (P1, C1), and that code is what the field accepts and
    shows for it. A name of its own always comes first: if one tier is
    named P2, `P2` means that tier.
  - **Center** (announced as Center Point) — the facets of this tier are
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
    Chapter 3). The number is an offset along the facet's normal in the
    design's own units, in which half the girdle width is 1. A small calculation works here too (`0.5+0.15`). For a tier that
    is solved, **Use Solved** beside the field puts its solved mast in as the scale
    value and applies it, as one undo step.
  - **Depth**, **Girdle** and **Table** (announced as Cut to Depth (mm), Girdle Thickness and Table Width) —
    the three real-world *targets*: depth in millimeters, girdle thickness
    and table width in millimeters or in percent of the stone's width (the
    **mm | %** switch beside the value) — see Chapter 34, "Targets: Cut to Depth, Girdle
    Thickness, Table Width".

  The Simple interface leaves **Exact Scale Value** out of this list, because
  an anchor is an authoring tool most designs never need. **Center**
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
  **Pick...** to choose another corner and **Clear** to forget it. While the
  pick is running the row says **Picking in the view...** and the button is
  **Cancel Pick**. "How the Meets Modes Choose a Corner," below, says what
  the row means.
- **Name** — the last field of the form: the facet's name, referenced by other
  tiers' "Named Facet(s)" field and shown in the tier table and cutting instructions.
  A name cannot repeat another tier's name, nor the code another tier is listed
  under. For a tier that is listed under its code, the field shows that code;
  leaving it there keeps the label the tier has in its design file, and typing
  another name renames the tier.
- **Indices** — which index position(s) on the gear this tier occupies.
  A single value for one facet, several for a symmetric family (e.g.
  `0, 12, 24, 36, 48, 60, 72, 84` for an 8-fold family on a 96-tooth gear).
  Separate the values with commas, spaces or semicolons. Hover the label
  for a reminder.

  The index wheel is a ring, so the valid range runs from `0` up to *and
  including* the gear's tooth count. On a 96-tooth gear, `96` is allowed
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
- **Note** — your own remark for this tier, for example *check meet here*. The
  field shows for a tier that is already in the design. It applies on Enter or
  when you leave it, and is saved with the design; an .asc file cannot hold it.
  The cutting sheet and the Cutting Instructions print it after the tier's own
  instruction (Chapter 36), and Cutting Mode shows it with the step (Chapter 20).
  **Clear** beside it removes the note.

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

The form's title reads "New Tier" while you write a new row. For an existing
tier it is the tier's name, or "Tier ‹N›" when it has none (click a row, or
select it any other way, Chapter 3, to load it here). A new tier is only written when you click
**Add This Tier** at the bottom of the form. An existing tier has no save button:
each field applies when you press Enter or leave it, and an edit that changes
nothing spends no undo step. **+ Add Tier** above the tier table empties the
form for a new tier. A change to the tier in the form is applied first, and a new
tier you have started to fill in stays there (see "Losing an Unsaved Draft").

A new tier can also be started without the form: the **Slice** mode of
the Solid view lets you draw a line across the stone and adds the tier it
defines, snapped to the index wheel, in one undo step (Chapter 13, "Slicing a
New Facet with the Mouse").

**Editing does not re-solve.** Applying a tier edit (or Add This Tier, or Remove,
or Apply Preform) updates the tier table's angles and index positions
immediately, but deliberately does *not* run a fresh solve — that is
Chapter 5's job, and it can take real time on a large design. Instead the
state marks of the rows change to the amber triangle ("Not solved yet"), and the
status strip is marked visibly stale,
until you click **Solve** (or until auto-solve runs, if you turned it on).
Undo and Redo follow the same rule; their exact behavior is under "Undo and
Redo," below.

For an already-saved tier, the Tier tab also shows a read-only **Solved**
section once you have loaded that row: its mast, its block, its
strategy (with the same one-line explanation the row's state mark shows on
hover), its margin over the critical angle, its orbit shape, which other
tiers it actually meets (by name, e.g. "meets tier 3 (C1)"), and its own
manufacturability warning, if it has one.

## How the Meets Modes Choose a Corner

A cutter often asks: *How does the solver choose a vertex, and can I pick
one?* A facet's plane has to stop somewhere, and the stone cut so far usually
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
  takes the *shallowest* of them, the one nearest the outside of the stone.
- **A picked corner.** You click the corner in the Solid view. The facet is
  then cut until its plane passes through exactly that corner, whatever the
  shallowest rule would have chosen. Picking works with either of the two
  modes above and moves Meets to **Named Facet(s)**, filling the names field
  with the three tiers of the corner.

So yes, you can pick one: use **Pick in View** on the **Meet Point** row, the
**Pick Meet** pill in the Solid view's **Show** menu, or the **M** key
(Chapter 13, "Picking a Meet Point").

A pick is stored as the three facets of the corner, not as a depth. If you
later change the angle of one of those facets, the corner moves and the tier
follows it. If the corner stops existing (one of its tiers is removed, or its
facets no longer meet in one point), the row says **corner lost**, the tier
goes back to the shallowest-of-the-names rule, and **Undo** brings the pick
back. If an earlier tier cuts the corner away, the row says **corner cut
away**: the tier still passes through that point, but there is no corner to
stop at, and the cutting sheet says so (Chapter 36). **Pick Again** chooses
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
  close to one; marks are drawn every 0.5°. Hold Shift while you drag for
  fine mode: the slider moves ten times slower and snaps to 0.01°. Pressing on
  the rail away from the round handle jumps the handle there.
- **Keyboard.** Click the slider (or Tab to it). The arrow keys then move the
  angle by 0.05°, Shift with an arrow by 0.01°, Page Up and
  Page Down by 0.5°, and Home and End to the two ends.
- **The green band.** On a pavilion the slider marks a green band from 1° to
  6° over the stone's critical angle. The critical angle comes from the
  design's refractive index, which is the material you chose in the Stone tab
  (Chapter 6). A line under the slider gives the numbers, for example
  *Green band: 41.4° to 46.4°*. A high-index stone such as diamond has its band
  below 30°, so the slider then starts lower, at 25° for diamond, to show the
  whole band. On a crown, the line under the slider gives the usual crown
  range for that kind of stone instead.
- **Typical.** The menu lists common angles, each with a one-line reason.
  For a pavilion it offers **Standard for ‹material›** with your material (the middle of the
  published range for that kind of stone, raised when that would leave less
  than 2° over the critical angle), **Critical Angle + 2° (Bright, Safe)** (the
  lowest angle the margin bar calls Safe) and **Critical Angle + 4° (Extra
  Margin)**. For a crown it offers **Standard for ‹material›**, **Low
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
tiers (its Angle field starts with `=`; see Chapter 34, "Relations Between Tiers"). The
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
menu), click a facet in the picture, or press **+ Add Tier**
(or its menu entries for a concave tier or the girdle preset), the change is
applied first, in one undo step, exactly as Enter would apply it. Then the
form shows the tier you asked for, and nothing interrupts you.

The form asks in these cases, and it never throws your draft away without
asking. It also asks when the selection moves without a pick of yours (Undo or
Redo, Load Selected, Escape, a click on empty space, or the Table, Girdle and
Culet quick-add entries). A small amber notice appears in the Tier tab with two buttons,
**Keep Draft** (leaves your typed values exactly as they are; the table's
highlight may already show a different row, but the form still shows your
draft) and **Discard Draft, Load #‹N›** (loads the new selection, discarding what
you typed):

- A new tier has not been added yet. A new tier's draft is never added by
  moving on; the notice reads "You have unsaved changes to the new tier
  draft."
- The design cannot take the change you typed, for example an angle beyond 90
  degrees. The notice reads *Your change to Tier #N cannot be applied (see the
  marked field).* and the field that was refused is marked.

## Per-Facet Editing

Once you have an existing tier loaded, the Tier tab shows a row of small
chips below the form fields, one per index position the tier occupies. The
chips wrap to more rows; past three rows the strip scrolls up and down. Each chip
carries small buttons, each at least 20 pixels square, with a hover
tip (the Simple interface keeps only the cross):

- The broken-chain button detaches *that one facet* from its symmetric
  family, leaving the rest of the tier's indices exactly as they were. Once
  detached, the chip shows a whole chain instead, and clicking it
  reattaches the facet. This is separate from, and more precise than,
  **Detach** in the row's **...** menu (Advanced interface), which takes the
  whole tier. The Simple interface leaves this button out.
- The snowflake button (Advanced interface) frosts or polishes *that one
  facet*; see "Frosting a Tier," below. A frosted chip is tinted.
- The cross button removes just that one facet from the tier.

The whole strip of chips is *one Tab stop*, so Tab does not have to walk past
every chip to reach the fields below. With the strip focused, **Left** and
**Right** move along the chips (Home and End jump to the first and the
last), **Enter** detaches or reattaches the chosen facet (Advanced only),
**F** frosts or polishes it (Advanced only), and
**Delete** removes it. The chosen chip gets a colored frame while the strip
has the keyboard, and a screen reader announces the strip as a list with the
chosen facet.

Below the chips there are two rows of controls:

- A *position* field plus **+ Add** adds one more index position to the
  tier, together with the other facets that go with it in the stone's
  symmetry. **Mirror** reflects every one of the tier's indices about
  position 0.
- (Advanced) A **teeth** field and two buttons turn every one of the
  tier's indices around the gear by that many teeth. **Rotate Up**, with the
  clockwise arrow, moves them to higher index numbers; **Rotate Down**, with
  the counter-clockwise arrow, moves them to lower ones. The arrows show the
  turn as seen from above the table. The Simple interface leaves this row out.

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
one. Below the chips the Tier tab has a **Finish** switch with **Polished** and
**Frosted**. **Frosted** frosts every facet of the loaded tier, **Polished**
polishes them again. To frost only some facets, use the snowflake button on
their chips (Advanced interface); the switch then stays on **Polished**, and a
note says "Some facets of this tier are frosted; they are marked on the facet
chips." A tier that you ground with **Surface Finish** in the row's **...**
menu lights neither part, and a note names its grain. Each change applies
at once as one undoable edit. The tier table marks a frosted tier with a small
frost icon in its row (Chapter 3). The renders show the frosting, the cutting
sheet says so, and it is saved in the design file and in a Gem Cut Studio export
(Chapters 11 and 36). The figures, the verdict, the tilt curves (Chapter 14) and the
scores of Optimize count a frosted facet as one that scatters light, as the
picture does (Chapter 5, "What the Figures Ignore"). The Stone tab's
**Frosted Girdle** switch (Chapter 33) is a separate, stone-wide setting for the
girdle band.

A frosted facet has a ground surface with a roughness of 0.45. **Surface Finish**
in the row's **...** menu offers finer and coarser grains and the polish grades:
**Ideal**, **Mirror**, **Fine**, **Commercial**, **Prepolish**, **Ground (Fine)**,
**Ground (Coarse)** and **Custom...** (Chapter 26).

## Detach and Reattach

When a tier's Indices list names more than one position, the app treats
those positions as one symmetric family (an orbit — Chapter 3). By default,
editing that tier (applying a field) is meant to move the *whole*
family together, keeping the design symmetric.

**Detach** in the **...** menu of a tier's row (Advanced interface) exempts every
one of that tier's positions from this automatic orbit-consistency handling; the
item then reads **Reattach**, which puts it all back. Use it when you genuinely
want a deliberately asymmetric design; leaving a tier attached is the
correct default for anything meant to stay symmetric. For detaching a
*single* facet out of an otherwise-attached tier, use the per-facet chip
controls above instead.

Editing a detached tier's other fields keeps the mark. A position you take out
of its Indices field loses its mark, and **Reattach** clears all the marks of
the tier.

In the Simple interface the **Detach** and **Reattach** items of the row menu,
the per-facet detach buttons on the chips, the Cheater Offset row and the
imported-meet details are hidden, not removed. Nothing about the design changes when you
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
  Shift) and take the same keys as the angle slider (see "The Angle Slider
  and the Typical Menu"). The Y-Offset slider works only once a **Girdle
  Width (mm)** is set in the Yield group, because its range is in
  millimeters; until then it is dimmed and says so. A slider only fills its
  field in and marks the tab as not applied yet (the **Apply Preform** button is
  highlighted and shows an asterisk); nothing changes in the design until you
  click **Apply Preform**. A slider dims when its field holds text that is not a number.

  **A planned piece.** A design opened with **Open in Editor** from the Rough
  Planner (Chapter 15) can carry a third kind of rough: the *planned piece*. It is
  the sawn piece of rough that the planner's first stone of that design comes from,
  clipped by the rough's own outline where that outline reaches into the piece,
  and turned and scaled into the design's own frame. Unlike a Block or a Cylinder
  it can have any number of flat sides, as long as the piece is convex. The tab
  shows it by its bounding box in the number fields, and a note under the shape
  box says where it came from, for example: *Planned piece from the Rough Planner:
  Saved plan Aqua pebble, layout 3, stone 1 (14 planes). The fields show its
  bounding box; Apply Preform replaces it with the shape above.* Until you click
  **Apply Preform**, the piece stays as it is. The left end of the Cut To slider (Chapter 13),
  the yield figures, the rough-fit warning (Chapter 5) and the rendered rough all
  use the piece itself, not its bounding box. **Apply
  Preform** replaces the piece with the Block or Cylinder chosen in the shape box,
  at the size in the fields, as one undoable edit. From then on the sliders and
  fields describe that replacement. The piece is saved in the design file, so the
  design opens with it again.
- **Proportions** — the figures a cutter actually quotes, worked out from
  the last Solve: table size and length-to-width on one line, then Crown
  Height, Pavilion Depth, and Total Depth each on their own line. Every one
  of these reads `-` rather than a misleading zero whenever the design does
  not currently solve, or has no girdle plane to measure a depth from.

  Table %, Crown Angle, Pavilion Angle, Total Depth %, and Girdle % each
  carry a small *verdict chip* next to the number — **Within**, **Near**,
  or **Outside** a reference window, with a one-line reason on hover. The
  windows depend on the design's own shape (a design of the round-brilliant
  family has windows of its own, every other shape uses one general range) and
  on the material band (diamond's own tighter AGS/GIA
  *Excellent* round-brilliant ranges above RI 1.8; a wider, widely published
  lapidary rule-of-thumb range — 40-43° pavilion, 30-40° crown — below it).
  These are guidance, not a grading report: a chip reading Outside is a
  prompt to look closer, not a verdict on the design's worth. No chip is
  shown at all when there is nothing to judge yet (the design does not
  currently solve/close).

  The figures here are read-only. A line under them says where the girdle
  thickness is set: on the Tier tab, with **Girdle** in a tier's **Meets**
  row (see Chapter 34, "Setting the Girdle Size").
- **Yield** — the effective-RI readout and its source, **Girdle Width (mm)**
  (the same value as on the Stone tab, so editing either changes both), a Specific Gravity Override for the carat estimate (blank uses the
  specific gravity of the material set in the Stone tab — Chapter 6; both
  fields take a number or a small calculation, such as `6.5+0.25`, and have no
  slider because they are measured or looked up, not tuned). The fields say
  "Enter applies": a value applies when you press Enter or leave the field. The group also shows the resulting
  Volumetric Yield, Est. Carat Weight, and Specific Gravity Used, each
  blank until the next Solve.

## Inline Angle Editing

The angle cell of each tier-table row is itself editable — you don't have to load a
tier into the Tier tab just to nudge its angle. A single click on the angle
cell *selects that row*, the same as clicking anywhere else in it (see
Chapter 3, "Selecting a Tier"). To edit the value in place,
*double-click* the cell (or select the row and press **F2**): it turns
into a text field, and you type a new number, then either press **Enter**
(commits) or click elsewhere to move focus away (also commits). Press
Escape to back out without changing anything.

Typing something that isn't a valid number is rejected with a toast and the
cell reverts to the tier's real angle — it never silently keeps invalid
text on screen. Committing the exact same value the tier already has is a
silent no-op: it doesn't spend an undo step.

The cell takes the same kinds of text as the form's Angle field: a number,
a small calculation (`41+0.5`), or a calculation that names another tier
(`P1-2` means "the angle of P1, minus 2", worked out once). Text that starts
with `=` (`=P1-2`) makes the angle *follow* P1 instead — see
Chapter 34, "Relations Between Tiers".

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

In the tier table the arrows change the number the angle cell shows: Up makes it
bigger and Down makes it smaller, for a crown tier and a pavilion tier alike. A
pavilion tier's angle is stored as a negative number, but the table prints it
without the minus sign (the letter of the tier's code says which side it is on), and the
arrows follow what you see; the minus sign stays. A tier stops at 0° on its own
side instead of crossing into the other block.

The scroll wheel over the tier table's inline angle cell does the same
±0.1° step, but *only* while that cell is already open for editing, or
while you hold Ctrl. An ordinary scroll over the angle cell otherwise
just scrolls the tier table, like scrolling over any other cell.

**When a step counts.** While the angle cell is open, the arrow keys and the
wheel change only the text in it; in the Angle field of the Tier tab the arrow
keys do the same. Enter or leaving the field applies the text as one undoable
edit, and Escape in the cell drops it. Ctrl+scroll over an angle cell that is
not open changes the design at once, as a real, undoable edit. The draft of a
new tier stays in the form until you click **Add This Tier**.

Steps on the same tier that follow each other within 1.5 seconds become one
undo step, so one Undo after a burst takes back the whole burst, not just the
last step. Wait longer between two steps to keep them apart.

You can also change a tier's angle by dragging a handle on its facet in the
Solid view, with snapping and live feedback; see Chapter 13, "Dragging a
Facet: The Angle, Depth and Index Handles".

## Duplicating a Tier

Choose **Duplicate** in the **...** menu of a tier's row (announced as "Actions for Tier N"), or select a
row and press **Ctrl+D**, to insert a copy of it right after it in the tier
table. The copy keeps the same angle, indices, and constraint, gets the same
name with the next free number (`P1` → `P1 (2)`; a tier without a name of its
own gets the next free code), and the tier table's
selection moves to the new copy so you can immediately start editing it.
Duplicating is one undoable `Add Tier` edit, like typing a new tier by hand
and clicking Add This Tier.

Adding culet and break facets, splitting and merging tiers: Chapter 34, "Facets Cut to a Meet Point".

## Reordering Tiers

**Move Up** and **Move Down** in the **...** menu of a tier's row, or **Alt+Up** / **Alt+Down** on the
keyboard-selected row, swap that tier with its neighbor in the table. Each
swap is its own undoable edit. The table order decides the cutting order
inside each side of the stone: the pavilion and girdle tiers are cut first, in
table order, then the crown tiers, and the table tier last, wherever it sits in
the table. A tier that meets a facet further down its side of the table is still
cut after that facet: the cutting sheet puts it just after the last facet it
meets (Chapter 36). A warning or a mark always belongs to its tier: it stays
with the tier when you add, remove or move other tiers, or undo.

## Keyboard Navigation in the Tier Table

Click anywhere in the tier table to give it keyboard focus, then:

| Key | Action |
| --- | --- |
| Up / Down | Select the previous/next row (this *is* a real selection — see below — not just a cursor) |
| Home / End | Select the first/last row |
| Page Up / Page Down | Select 10 rows back/forward |
| Enter | Select the highlighted row (redundant with Up/Down, kept for habit) |
| Delete | Remove the highlighted row (Backspace does *not* do this — it is left free for text fields) |
| Ctrl+D | Duplicate the highlighted row |
| Alt+Up / Alt+Down | Move the highlighted row up/down in the table (and so in the cutting order of its side of the stone) |
| F2 | Open the highlighted row's angle cell for inline editing |
| Space | Add/remove the highlighted row from the multi-select group (the keyboard twin of Ctrl+click) |
| Ctrl+click a row | Add/remove that row from a multi-select group |
| Shift+click a row | Select the whole range from the last-selected row to this one |
| Tab | Move on to the **...** button of the highlighted row, then out of the table |

Up/Down/Home/End/Page Up/Page Down select immediately; there is no separate
*keyboard cursor* that needs Enter to load the row. The window's other global
shortcuts (Ctrl+Z/Y/S, Ctrl+F, Ctrl+E, Ctrl+1/2/3, F5, Escape — Appendix B) still
work while the tier table has keyboard focus.

The whole table is *one Tab stop*, so a long table does not put a stop on every
row. Tab from the table goes to the **...** button of the row you are on (and, at
exactly 0 degrees, to its code button first); Space or Enter opens the menu with
all actions of that row. The other rows' buttons are no Tab stops; a mouse or a
screen reader still reaches them. A button shows a colored ring while it has the
keyboard. A screen reader announces the
list as "Tiers" and each row with its name, angle and state. In the Simple
interface (Chapter 17) the Adopt, Pin, Complete Orbit and Detach / Reattach
items of the **...** menu, Adopt All and the Steps / Mirror tools are left out.

## Selecting Several Tiers for a Batched Nudge

Ctrl+click a tier row to add it to a multi-select group (Ctrl+click again
to remove it). A selected row gets an amber outline and an amber tick; cyan
marks the row the keyboard is on. A small bar above the table shows
"‹N› selected" with **Clear** and **Delete** buttons once two or more are
selected (Chapter 3).

Shift+click a row to select the whole range between it and whichever row
you selected last, inclusive of both ends, the spreadsheet convention.
Unlike Ctrl+click, which only ever adds or removes one row, a Shift+click
always replaces the current selection with the new range. If no row has
been selected yet in this session, Shift+click just selects that one row;
there is nothing yet to range from.

With two or more tiers selected, Ctrl+scroll over the angle cell of any one of
them moves every selected tier's angle together, by the same step, as one
undoable edit. **Delete** on the bar removes every selected tier, as one undo
step for the whole group.

The bar also has an **Offset** box and button that move the whole group by a
number of degrees you type. Like the arrows, it moves the angles the table shows:
a positive number makes every selected angle bigger, crown and pavilion tiers
alike. The box takes a plain number or a small
calculation (`0.5`, `-0.25`, `1/4`, `0.3+0.2`), worked out by the app the same
way as the Angle field. A decimal comma counts as a decimal point (`0,5` is
`0.5`); a text with both is refused. If the text
is empty or cannot be read, a message in the corner says so and nothing
changes. The offset moves every ticked tier; you do not have to click a row
first. Each Offset is an Undo step of its own.

## Removing a Tier

Choose **Delete** in the **...** menu of a tier's row, or select the row and press
**Delete**, to remove the tier. Like every other edit of the table, removing a tier marks the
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
- **The 3D preview is rebuilt at once.** The Solid view shows the
  restored design straight away, so the picture can be ahead of the numbers
  for a moment.
- **Your selection stays if it can.** The selected row stays selected when
  its row number still exists after the step, and its form is filled in again
  from the restored design. If the step added or removed a tier above it, that
  row number now shows a different tier. When the row number no longer exists
  (undoing an Add Tier on the last row, for instance), nothing is selected and
  the Tier tab shows "New Tier". Tiers you ticked for a group (Select)
  follow their tiers when the rows shift, and drop out when their tier goes.
- **A draft is not silently lost.** If you were typing into the form and the
  step changes the tier you are editing, the Tier tab shows a notice (*Tier #N
  changed in the design after you started this draft*) with **Reload From
  Design** and **Keep Draft**; if the selection moves to another tier, the
  change is applied first, and "Losing an Unsaved Draft," above, says when the
  form asks instead.
- **One step at a time.** Each press moves exactly one entry of the history;
  the History tab (Chapter 18) can jump several at once.

To see every step at once, with a small picture of the design at each one,
and to go straight back to the one that looked good instead of pressing
Undo over and over, open the inspector's **History** tab (Chapter 18).

## Cheater Offsets

A cheater offset you record on a tier (**Cheater Offset (deg)** in the Tier
tab, Advanced interface; the cutting sheet prints it) turns that tier's own
facets about the vertical axis in the solid, the pictures and the diagram. A
positive offset turns them toward higher index numbers, which is clockwise as
seen from above the table.

The size of the girdle, targets, relations between tiers and a change of the gear: Chapter 34.

## Next Steps

Continue to Chapter 5 to solve the design and read what its status
messages mean.
