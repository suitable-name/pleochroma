# 35. Retargeting a Design to Another Material

## What You Will Do

- Let the program propose angles for another material.
- Read its verdict, its risks and its figures.
- Do the same work by hand.

Click **Retarget...** on the command bar (Chapter 3) to open
a dialog that proposes new pavilion and crown angles for a different
material, for you to review before anything is applied.

![The Retarget for Material dialog with the proposal compared side by side, path traced.](../../../../assets/retarget_dialog.png)

- **Target Material** -- a combo of built-in and custom materials, plus a
  **Custom n_D** field for a typed refractive index. It starts on the
  design's own current material. A readout below shows exactly what the
  picker resolves to: the material's name, its n_D, and its critical
  angle.
- **Stage** -- a two-button choice, **1. Shift** and **2. Optimize**; the next
  section explains the two in plain words.
  - **1. Shift** (the default) -- a deterministic move that makes the
    pavilion just steep enough to stay safe in the target material: every
    pavilion tier ends with 2 degrees of margin over the critical angle, or
    the margin it had if that was less. A material with a higher index needs
    no angle to move. Always available, and instant.
  - **2. Optimize** -- starts from the Shift result and searches every crown and
    pavilion angle, inside a range you choose, for the best score in the
    target material. It runs only when you press **Search for Better
    Angles**, in the background, and offers up to three valid candidates.
- **Crown Handling** (Advanced) -- how the crown tiers follow the
  pavilion. There are three rules. **Crown Follows the Pavilion (Keeps the Silhouette)** is the
  default: a steeper or shallower pavilion makes the stone deeper or
  shallower, and every crown angle is scaled by the same vertical stretch,
  so the stone keeps its silhouette (the crown height against the pavilion
  depth) and its table size. Switch it off to use a **Fraction of Shift**
  slider instead (the crown moves by that share of the pavilion's change in
  critical angle; 0% leaves the crown untouched). **Scale Crown by Ratio
  Instead** scales every crown tier's own angle by the ratio of the two
  materials' critical angles; it wins over the other two rules.
- **The proposal table.** One row per crown and pavilion tier: its
  block, name, old angle, new angle, margin, and risk badge, so you can see
  exactly what would change and whether it still reads Safe before
  committing to anything. What the table does and does not show is
  explained in the next sections.

## Step 1: Shift, Then Step 2: Optimize

Retarget starts at **1. Shift**. Pick the target material and inspect the shifted
proposal. **2. Optimize** searches from that shift without applying it to the design.
Its comparison keeps the shifted stone on the left even before an optimized
candidate is selected; the right asks you to select a candidate. An invalid Shift is
labeled with its verdict, or an explicit unavailable message if it has no geometry.
Optimize can still try to repair it. The original design stays unchanged until Apply.

The Shift is a formula that looks after safety and nothing else. A pavilion
facet is safe while it is steeper than the material's critical angle; what it
has over that angle is its margin. When the target material has a larger
critical angle (a lower refractive index), every pavilion facet gets steeper by
the same amount: just enough that each of them has 2 degrees of margin again,
or the margin it had before if that was less. That is never more than the
change in the critical angle between the two materials, and usually less. The
crown follows the pavilion's stretch unless you choose another rule in Crown
Handling. A note at the end of the dialog says how far the pavilion moves, and
why no further.

When the target material has a smaller critical angle (a higher refractive
index), every margin only grows, so no angle has to move. The table then shows
the same angle under Old and New in every row, a note says "No angle has to
move: ‹why›. The Shift changes the material only; Optimize looks for more
brilliance.", and Apply changes the material and nothing else (the history entry
reads "Set material to" and its name). More margin than safety asks for is a
question of brilliance, and that is what Optimize looks for.

Shift is instant and always gives the same answer. Its limit is that it does
not look at what the new angles do to the stone: for a large change of
material, or a stone with little room to spare, the result can be **Not
valid** (the girdle disappears, a facet is lost). The dialog then adds one line
to the verdict: "Shift alone is not valid here. Use Optimize: it also adjusts the crown and pavilion angles within a range you choose." Corners of the
design that are closer together than 0.03 % of the stone's size (0.003 mm on a
10 mm stone) count as one meet: no cutter can cut or see an edge that short, so
a result need not keep it.

**Optimize** starts from the Shift result and then lets every crown and
pavilion angle move on its own, looking for the best score in the target
material. It can do two things Shift cannot: find a valid stone when the
formula's result is not valid, and give you a more brilliant stone than the
formula does, because it traces what the angles do to the light, where Shift
only keeps the pavilion safe. When Shift has no angle to move, the search
starts from the design as it is.

*What Optimize may change.* Every crown and pavilion angle, inside the **Range**
you pick in the Advanced interface (3, 6, 10 or 15 degrees either side of its Shift angle; 6 is the
default). An angle never crosses the horizontal and never goes steeper than
89.5 degrees (Shift keeps the same limits: a shifted angle is held between 1 and 89.5 degrees on its own side of the horizontal). The facet heights that go with the new angles change too, because
each facet turns about the edge it shares with the girdle, exactly as Shift
does. *What it never changes:* the angle of the table or the culet, the
girdle, and any tier whose angle follows a relation (see "What Retarget Changes,
and What It Never Touches"). It also keeps at least half the girdle thickness the design
has now. The table and culet heights move with the new angles, so that every
facet keeps the corners it met; with Keep the Design's Look the table is held
close to its size. A pavilion angle never drops below the target's
critical angle plus the margin the design has now (at most 2 degrees of it), so
the search cannot buy brilliance with a window. It is the same floor Shift
moves the pavilion up to.

*Keep the Design's Look.* In the Advanced interface the Optimize settings have a switch,
on by default. While it is on, the search only accepts stones that look like
yours: every facet row keeps its share of the crown, the pavilion or the girdle
within a fifth of what it is now, and the rows keep their order of steepness.
Every candidate (and the Shift start it is compared with) is also scored with a
penalty for drifting from the table size and the crown-to-pavilion ratio the
design has now; the verdict quotes the stone's depth and the crown-to-pavilion
ratio next to the old ones. When the Shift result itself changes the look and
the search finds no stone that keeps it, the search starts again from the
largest part of the Shift change that keeps the look; the first note says so
and, when a listed candidate that changes the look scores higher, quotes the score
of the first candidate next to the best score among those that change it, so you
see what keeping the look costs; the Shift result is listed after the candidates that keep the look. When no
valid candidate keeps the look even then, the search runs once more without the
first limit and a note says so. So a search takes its steps once when all goes
well and up to three times when it does not. A candidate that
changes the look is marked **Look changed** in the list and comes after the
ones that keep it; pick it and its details name the largest change. The Shift
result is read the same way, so a Shift that changes the look says so in its
details too. Switch it off and the candidates are ranked by the optical score and
the yield alone; a changed look is still marked.

*Allow a thicker girdle.* In the Advanced interface the dialog has a switch, **Allow a
Thicker Girdle (up to +10 %)**, on by default. When the new angles would pinch
the girdle at its corners, Retarget thickens the girdle band by 5 % and then by
10 % (never thinner) before giving up, so a change that was **Not valid** only
because of the girdle can become valid. It is only tried after a girdle
failure; a change that is valid as it is stays exactly as it was. The plan view,
the table and culet size and the crown-to-pavilion ratio are kept, and only the
total depth grows by the girdle change. The result text says which step was
used. Switch it off to keep the girdle band exactly as it is.

*The scoring light.* The Optimize search and the dialog's optical comparison
score the stone under the **Grading tray** (the evenly lit hemisphere with a head
shadow), whatever lighting the picture shows, so the candidates are ranked by the
standard light-return figures.

*The settings.* In the Advanced interface you can set three things. **Objective** says what the search favors (Balanced weighs
windowing, extinction and brilliance equally; Brilliance, Low windowing, Low
extinction and Keep weight lean one way, and the line under the box says
which). **Range** is described above. **Effort** is how many trial stones the
search may score: Quick 100, Normal 300, Thorough 800. A trial stone is a
*step*.

*How long it takes.* Before you press Search the dialog times one step on your
own design and tells you, for example "Up to 335 steps, about 12 s at 40 ms a
step, plus a few seconds to score the results." A small design finishes in
seconds; a large one at Thorough effort can take minutes. While it runs, a line
under the Search button names the stage (trying angles, fine-tuning, scoring
the results), the step count and, once there is enough to go on, the most time
that is left. **Cancel** stops the search without closing the dialog. The
search is seeded, not random: the same design, settings and target give the
same candidates every time.

*The candidates.* When the search ends, up to three candidates are listed. With
**Keep the Design's Look** on, the ones that keep the look come first and the
ones marked **Look changed** after them; each group is listed best score first
(higher is better, 100 is best). Each shows its score, windowing, brilliance,
extinction, the share of the rough the finished stone gives up (**Yield
Loss**), and **Valid**. Only valid candidates are listed: every result of the
search goes through the same checks as a Shift result (see "The Verdict: Valid or Not Valid") against the design as it is now, and a result that fails is dropped. A
note under the summary says how many were dropped and why. If the Shift result
itself was not valid, the search starts from the largest part of the Shift
change that is valid and the first note says so. If Shift has no angle to move,
the search starts from the design as it is, the first note says so, and only
stones that score higher than it are listed. If the search finds nothing
better than where it started, the note says that too, and what to try (a wider
range, another objective, more steps).

*Picking one.* Click a candidate and the table, the verdict, the optical
comparison and the comparison pane all switch to it, so you can look before you
decide. Nothing is applied by searching or by picking. Apply stays disabled
until a candidate is picked, and then commits that candidate as one undo step.

## What Retarget Changes, and What It Never Touches

- **The table and the culet never change.** A flat facet has no slope, so
  there is nothing for a critical angle to say about it; tilting one is
  what would push the table through zero and onto the pavilion side.
  Both are still listed, grayed out and marked **Not changed**, so you can
  see that they stay put. Their height may still be adjusted (see below),
  but never their angle.
- **The girdle is not listed at all.** Its facets are vertical and
  structural, not optical.
- **A tier that follows a relation is never changed on its own.** If a tier's
  angle is set by a relation such as `P1 - 2` (Chapter 34, "Relations Between
  Tiers"), its row shows the relation in parentheses after the margin, for
  example `+2.00° (= P1 - 3)`.
  It moves exactly as far as the tiers it reads, in both modes: Shift works
  out the new angle from the relation after the others have moved, and
  Optimize leaves it out of the search and works it out again for every
  candidate. If the relation cannot hold after the change (the result would not
  be a facet angle), the change is **Not valid** and the reason says so.
  Applying keeps the relation true in the same undo step.
- **A shifted angle never crosses the horizontal.** A new angle always stays
  on the side of the old one (crown stays crown, pavilion stays pavilion) and is
  held between 1 and 89.5 degrees. A row that would have gone beyond a limit
  is held at the limit, shows **(held)** after its new angle, and a note
  under the table says which row and why.

## How the Facets Move: They Turn About the Girdle

Changing a facet's angle alone is not enough: every facet is also cut to a
height (its mast), and leaving the height alone while the angle changes
swings the facet around a point deep inside the stone. A steeper crown or
pavilion then pushes out past the girdle, or eats it. That is how a retarget
could make the girdle disappear.

Retarget therefore turns each facet about the edge it shares with the
girdle, so the girdle keeps its outline and its thickness (unless the thicker-girdle
allowance had to thicken it, see above). Where one facet
sits next to another that also moves (a main next to a break facet), it
follows its neighbor's new position. The table and the culet then get a new
height so they keep their size even though the facets around them tilted.
The line under the verdict says how the heights were chosen.

Putting the stone back on the corners it met can turn a facet a little away
from the angle the formula gave it, usually by a few thousandths of a degree.
A pavilion facet that Shift puts exactly 2 degrees over the critical angle
could then end just under it and read Marginal. So when the check finds a
pavilion facet under the margin Shift guards, it asks for that facet again,
that much steeper, until the checked stone holds the margin (or the steeper
request is no longer valid, in which case the last valid stone stands). When
the check has finished, the table at the Shift stage shows the angles, margins
and risks of the checked stone, which is exactly what Apply commits, and a note
says so whenever the check turned a facet by more than the table's last digit.

## The Verdict: Valid or Not Valid

Under the table the dialog judges the retargeted stone and says so in one
line, for example `Valid: girdle 2.1 % (was 2.3 %), thinnest point 0.40 % (was 0.50 %), table 56 % (was 56 %)`. The girdle figure is its overall
thickness; the thinnest point is the narrowest the girdle band gets, which on a
faceted girdle is at its corners. The thinnest-point part appears only when it
differs from the overall figure. The line ends with the stone's total depth,
for example `depth 61 % (was 58 %)`.
It shows **Checking...** while it works (a moment, in the background; the
dialog stays usable) and re-checks every time you change the target material
or the crown handling.

A change is **Not valid** when the stone would no longer be a sound design.
The reasons are listed in plain English, and Apply is disabled until you
change the settings so it is valid again:

- the facets no longer close into a stone;
- the girdle disappears, or becomes less than half as thick as it was, either
  overall or at its thinnest point (a stone whose girdle closes to a knife edge
  at its corners is refused even if the overall thickness is unchanged), after
  the thicker-girdle allowance above has had its two tries;
- the table would sit below the top of the girdle, or the culet above the
  bottom of it;
- an original corner of the stone would come apart, an original facet or edge
  would vanish, or the outline would change by more than the facets' own turn
  about the girdle accounts for (each facet may move only as far as its turn
  implies, and the allowance is measured on the angles you asked for, not on
  anything the check repaired afterwards);
- a tier loses all or some of its facets;
- facets become too small to cut;
- a tier that follows a relation can no longer follow it.

At the Shift stage the verdict is worked out for the formula's result. At the
Optimize stage it is the verdict of the candidate you picked, and the candidates are
always valid. The comparison pane beside the table keeps working on a change that
is not valid, so you can look at what goes wrong; it only waits while the check
is running. If the current
design itself does not solve, the check cannot compare anything: the dialog
says "Could not check this change. The current design has a problem: ‹why›", and Apply stays dimmed: there is no
checked stone to apply. Fix the design first, then retarget it.

## The Risk Column and Its Margin

The margin is measured in degrees on the safe side of the target material's
critical angle, and it means different things per block (hover the **Margin**
header for a reminder):

- **Pavilion rows.** They show the plain margin for light entering through the
  table: **Safe** at 2 degrees or more, **Marginal** from 0 to 2,
  **Windows** below 0 (light leaks out of the back).
- **Crown rows.** They show an estimate, suffixed **est.**, of the same margin for
  light entering through that crown facet, read against the main pavilion
  angle of the *retargeted* design (the same estimate the tier table shows,
  see Chapter 6, "The Margin Mark on a Tier Row"). A crown facet is never judged
  with the pavilion formula. The estimate follows a single ray through that crown facet and onto
  the main pavilion facet on the same side of the stone, and nothing else:
  light that wanders to other facets is not counted. Read it as a guide, not
  a measurement. The dialog repeats this in a note whenever crown estimates
  are shown.
- **The table and the culet.** These show **Not changed** and no margin. A row with
  nothing to measure against (a crown row in a design with no pavilion) shows
  a dash.

## The Optical Comparison

Below the verdict a small table compares three stones on the same three
numbers (windowing and extinction as parts of the face, brilliance as light that
comes back through the stone, all in percent and measured with the table up under
the Grading tray): the *current*
design in its current material, the *current* design unchanged in the
*target* material, and the *retargeted* design in the target material. It
shows what the material change costs the stone as it is and what the
retarget wins back. It is a fast estimate for comparing these three columns
with each other, not a replacement for a full tilt sweep (Chapter 32, "Reading the Tilt Chart"). A column
that cannot be measured reads **n/a** (for example the first one when the
design names no material).

## Errors That Stop a Proposal, and Apply

A design that does not close cannot be retargeted at all: the verdict says that
the change could not be checked, **Apply** stays disabled, and a search says it
needs a design that solves first. Optimize works on imported designs whose tiers are all pinned
to a depth (Chapter 8): it moves them about the girdle edge, so you
need not adopt anything first.

Click **Apply** to commit the whole proposal as *one* undoable edit --
the new angles, the adjusted facet heights and the material change
together, so a single Undo reverts all of it at once (the history entry
reads "Retarget for" and the material's name). A Shift that has no angle to
move commits the material change alone. At the Optimize stage that is the
candidate you picked. Applying re-solves the design; check the status strip
afterward the same as any other edit. The comparison is inline: it sits beside
the proposal in the dialog, and **Apply** is the only button that commits it.
The Return key obeys the same rules as the button: a change that is still being
checked, or is not valid, or an Optimize stage with no candidate picked, is refused
with a message. Hover the dimmed **Apply** to read why.

Chapter 14 covers two related tools that live in the same part of the
command bar: **Set as Baseline** and **Compare...** in the **Baseline** menu (Advanced interface), for diffing
your current angles against an earlier point in the same session, and the
tilt-curve persistence rule for a design that is not in your library.

## Doing It by Hand

Retarget's Shift stage already automates the mechanical part of this, but
understanding the reasoning is worth knowing, and the margin
mark on each tier row is what you would watch either way:

1. Load the design and note its current pavilion main angle(s) and its
   refractive index (the **RI** chip of the Stone tab).
2. Work out the critical angle for the target material (critical angle =
   arcsin(1 / RI), measured from the facet's normal). A higher RI gives a
   smaller critical angle; a lower RI gives a larger one.
3. Set the Stone tab's Material combo to the target material
   (or type a Custom RI; Chapter 6). Watch the margin marks in the tier table: any pavilion
   tier that turns red windows at the new RI.
4. On the inspector's Tier tab (Chapter 4), select each red or amber
   pavilion tier in turn and edit its **Angle (deg)** field so its margin
   mark reads green again, then press Enter.
5. Click **Solve** (Chapter 5) and check the status strip still reads
   "Closed solid."
6. The picture already shows your
   target material (unless you are in a Preview As... session, Chapter 6; press Back to Design) -- check the windowing and extinction readouts
   (Chapter 32) at a range of tilt angles using the tilt chart.
   Iterate on the crown and pavilion angles until performance looks right.
7. Optionally, once at least one tier is a free (meet-based) tier rather
   than pinned to a depth (see Adopt, Chapter 8), run **Optimize** to
   fine-tune angles for windowing/extinction/tilt-brilliance under the
   design's own material -- Optimize resolves the SAME material (built-ins,
   custom materials, and any RI override) the picture and tilt
   curve use, so there is no separate *which material did Optimize actually
   score against* question.

## Next Steps

Continue to Chapter 8 for Deep Solve and Optimize, or Chapter 14 to compare the result with the Baseline.
