# 8. Deep Solve, Optimize, Adopt, and Apply

## What You Will Do

This chapter covers the editor's four more advanced tools: verifying a
solve against the proportions printed for the design (Deep Solve),
searching for better tier angles (Optimize), converting an imported tier
back to real meet geometry (Adopt), and committing an Optimize result
(Apply). It also covers why Optimize leaves an uncertain tier alone, and how to fix one.

**Which interface.** **Adopt**, **Adopt All**, **Adopt Sel.**, **Pin** and **Deep Solve** belong to the Advanced interface. In the
Simple interface they are not on the screen. Chapter 17, "Simple and Advanced", shows how to switch.

## Why Every Imported Tier Starts Pinned

When you load a real `.asc` file into the editor (Chapter 3), the app pins
*every* tier to its exact recorded depth — even a tier whose file
actually said *meets facets P1, P2.* This is deliberate: it reproduces the
source file's geometry exactly, with no risk of a re-solve drifting from
the original the moment you open it. Trusting meet-point geometry alone would move the geometry of roughly nine
designs in ten on the first Solve (only about 11% of designs have every
meet-derived tier within 10% of its recorded mast), so pinning avoids that
risk. The cost is that a freshly loaded
design has *zero free tiers* — nothing the solver derives, and nothing
Optimize can move on its own — until you tell the app to trust a tier's
real geometric meaning instead of its pinned number. That is what Adopt is
for. (Optimize can also turn pinned tiers about their girdle edges when you
use the tick for the anchored tiers; see "Optimize".)

## Adopt

**Adopt** is an item of a tier's **...** menu, at the end of the tier's row
in the tier table; a right-click on the row opens the same menu (Chapter 3).
It needs the Advanced interface. The menu holds the item while the tier is
pinned, the file's meet instruction can still be read back, and another tier
of the same block is pinned too (see "One Fixed Depth for Every Block"). The
app keeps that instruction next to the pinned
value, so it can be offered back one tier at a time. Choose the item to
convert that one tier from *pinned depth* back to the file's actual geometric
intent (for example,
*meets P1, P2* instead of an exact number). Its tooltip reads: "File says
this tier ‹meets ...›. Click Adopt to switch to it so the solver and
Optimize can move this facet. A message then says how far the meet lands
from the pinned depth."

Two more commands adopt several tiers at once, each as a single Undo step:

- **Adopt All**, in the **...** menu above the tier table, adopts every tier that still has a readable imported meet.
- **Adopt Sel.**, in the bar that appears above the tier table while two or more tiers are selected, adopts only those (Chapter 4).

**Adopt solves the design again.** Every adopted tier gets its depth from
its meet instead of from the pinned number, so each of the three Adopt
actions starts a solve right away, in the background. The status strip
shows the result.

### One Fixed Depth for Every Block

The solver needs one tier with an exact depth in each block (crown,
pavilion and girdle) to hang the other depths on; a block without one does
not solve (Chapter 5). Adopt trades pinned depths for meets, so it never
takes the last one:

- In the Advanced interface a row's **...** menu offers **Adopt** only while
  another tier of its block is still pinned. The last pinned tier of a block
  has no **Adopt** item, and a tier that is alone in its block never has one.
- **Adopt All** and **Adopt Sel.** leave the first tier of a block pinned
  where they would otherwise switch every pinned tier of that block. The
  message after adopting names the tiers that stayed pinned.

To adopt the meet of a tier that stayed pinned, pin another tier of the
same block first (**Pin** in that tier's **...** menu): the **Adopt** item
comes back.

### The Message After Adopting

When that solve is in, a message says how far each adopted tier's meet
lands from the depth the tier was pinned to:

- One tier: "P3's meet lands on its pinned depth." or "P3's meet lands
  0.31 mm deeper than its pinned depth."
- Several tiers, after "Adopted 12 imported meets.": "All 12 meets land on
  their pinned depths." or "2 of 12 meets land off their pinned depths: P3
  0.31 mm deeper, C2 0.050 mm shallower." At most three tiers are named,
  the largest move first; the rest are counted.
- Tiers that stayed pinned as the fixed depth of their block: "P1, G1 and
  C1 stay pinned, because every block needs one fixed depth."

Lengths are in millimeters when the design has a girdle width, otherwise
a percentage of the stone's size. A move within the tolerance of a meet
(0.005 % of the stone's size, half a micrometer at 10 mm) counts as "on":
the five decimals of a file's depths round within it. The message is amber
when a tier moved by more than 0.1 % of the stone's size (0.01 mm at
10 mm), or when an adopted tier has no exact solve.

A tier that lands off its pinned depth means the file's meet text and the
file's depth do not describe the same stone, or the solver chose another
corner than the designer did. Nothing is corrected silently: Undo brings
the pinned depth back, and Pick Meet lets you choose the corner the tier is
cut to.

### Why a Mast May Differ from the File's After Adopting

Before you adopt a tier, its mast is a stored number — read straight from
the file, byte for byte. The moment you adopt it, that number stops being
authoritative: the tier's constraint becomes a real meet (*meets P1, P2*
or an unspecified vertex), so the solver derives its mast
from where that facet's plane actually meets its neighbors,
the same as any other free tier. Three things follow from that:

- **Another meet point.** A meet instruction names facets, not a point.
  Where several corners fit it, the solver takes the shallowest one, which
  need not be the corner the file's depth was cut to. The message after
  adopting gives the difference.
- **Floating-point differences.** A freshly solved meet-vertex value is a
  different numeric pathway than reading the file's own recorded mast
  field verbatim, so the two can differ at the level of rounding even when
  nothing else about the design has changed.
- **Genuine geometric drift.** Because the adopted tier's mast is
  derived from its neighbors rather than pinned, any later edit to a
  neighboring tier's angle, indices, or constraint — including adopting
  or optimizing a *different* nearby tier — can change where that meet
  vertex actually lands, and so change the adopted tier's live mast. This
  is real geometry moving, not noise: it is the whole point of adopting a
  tier, so the solver and Optimize are free to move it.

If you want a tier to stop moving again once you like where it landed,
use **Pin** in the tier's **...** menu (Advanced interface; Chapter 3) to
freeze its current solved mast back into an
anchor at an exact scale value — the reverse of Adopt.

## When a Tier's Strategy Cannot Be Trusted

Every solved tier has a strategy: the way its depth was found. The state mark
at the right end of the tier's row tells you whether to trust it: a green tick,
or an amber triangle whose reason shows when you point at it. In the Advanced
interface the **Solved** part of the Tier tab also names it, in the line
**Strategy**. The table in Chapter 3, "Trusting the Strategy", explains every
name. Two of them mean that the depth is not real geometry: "Least-squares est."
(an estimate for the whole block) and "FAILED (untrusted)" (not even that). A
tier in either state, or one that reads "not solved", "blocked" or "no anchor
yet", is uncertain, and Optimize does not move it until it is fixed.

To fix an uncertain tier:

- **No anchor yet.** The tier's own block has no anchor. For the crown or the
  pavilion set **Meets** of one of its tiers to **Center** (Chapter 4), which
  needs no number. Otherwise choose **Add Anchor** in the row's **...** menu
  (Chapter 3), or add a girdle tier with **Girdle Facet Preset** (Chapter 4).
  Then solve.
- **Blocked.** Another block is missing its anchor. Fix that block first; this
  tier needs nothing done to it.
- **Least-squares est. or FAILED.** The tier's **Meets** leads to no real
  corner: a name under **Facets** belongs to a facet that does not cross this
  one where you expect, or the angle and the positions put its plane where
  nothing meets. Open the Tier tab (Chapter 4) and correct them. If you trust
  the depth the tier has now, choose **Scale** under **Meets** and press
  **Use Solved** (Advanced interface): the tier becomes an exact anchor at that
  depth. The row menu does not offer **Pin** for an uncertain tier.

## Deep Solve

**Deep Solve** (Advanced interface) is a separate, much slower, external verification pass — it
answers whether the geometry of the design reproduces the proportions
printed for it, not whether the design closes.

- It compares candidate mast solutions against the design's own printed
  proportions: **Vol/W³** (volume over width cubed),
  **L/W** (length/width), **C/W** (crown/width), **P/W** (pavilion/width),
  and **H/W** (height/width) — the same five figures a Deep Solve run's
  own log prints, e.g. "Vol/W³ 0.6013".
- It reports a verdict plus a report of exactly what it changed:

  | Field | Meaning |
  |---|---|
  | Initial score | Combined deviation from the printed proportions before any repair. |
  | Score after calibration | Deviation after a coarse anchor-calibration pass (equal to the initial score if nothing adjustable was found). |
  | Final score | Deviation of the configuration actually returned. |
  | Accepted | Whether the final score is within verification tolerance — a real pass/fail. |
  | Overrides applied | How many individual vertex-level decisions the search changed. |
  | Anchor moves applied | How many anchor values the search adjusted, counted separately from overrides. |
  | Pipeline runs | How many full solves the search tried in total (1 means the plain solve was already accepted, or nothing was found worth trying). |

  The verdict line itself reads either "ACCEPTED -- reproduces the
  printed figures to verification accuracy (not a correctness proof, only
  a strong external signal)" or "not accepted -- still deviates from
  the printed figures".
- **It never changes the design on its own.** Deep Solve is a read-only
  diagnostic; it reports and suggests, and nothing it finds is written
  back to the tier table unless you separately make the same change
  yourself, or use Pin (below).
- It runs off the main thread and can take real time — a mean of roughly
  68 solves per design on the app's own reference corpus, which can mean
  minutes on a large design.
- **Clicking Cancel stops the search.** The running search checks the
  cancel request inside each pipeline run, so it stops within milliseconds
  rather than when the run finishes. A cancelled run gives no result of its
  own. If an earlier run of this design was complete, its verdict and its table
  come back, and its **Pin** buttons work.
- **The traced picture holds still while it runs.** The status pill of a
  Path-Traced or Ray-Traced picture reads "Paused while Deep Solve runs" and the
  render goes on when the run ends.

Deep Solve grays itself out, with the specific reason shown right on the
button when you hover it, in these four cases:

1. **No printed proportions to check against.** A brand-new design, or
   one rebuilt from its angle table, with no printed proportions:
   "Deep Solve needs this design's printed proportions. Enter the figures
   from its published source."
2. **No usable figure.** The printed proportions are all empty, or one of
   them is not a finite positive number: "Enter at least one finite
   positive printed proportion from the source."
3. **No valid tiers.** The design has no tiers or no positive index
   gear: "Add valid tiers and a positive index gear before Deep Solve."
4. **Nothing to repair.** Every tier is already pinned to its recorded
   mast (nothing has been Adopted yet): "Every tier is pinned. Use Adopt on
   an imported meet before Deep Solve has anything to repair."

A design with concave tiers is not one of these cases. Deep Solve
verifies the *flat stone* (the planar solve from the flat tiers): that is
what printed proportions describe, and the concave tools are not part of
them. The hint says so, and the verdict line adds "(flat stone; N concave
tiers are not part of the printed proportions)" (or "tier is" for a single one). A pass therefore says
the flat facets reproduce the printed figures; it does not check the
carved stone. If you type figures you measured on the carved stone into
the Printed Proportions form, Deep Solve will report "not accepted -- still deviates from the printed figures" for a
correct design, because it compares them with the flat stone.

If the design was edited since it was loaded, the log also appends a
caveat: "Note: this design has been edited since it was loaded -- these targets
may no longer describe the design you are holding." It is worth rereading before trusting an old verdict
against a design you have since changed.

### Pin to Verified Mast

Once Deep Solve has run, its Details popup lists any tier whose mast it
adjusted, each with its own small **Pin** button (Advanced interface). Clicking it converts
that one tier's constraint to an anchor at the exact depth Deep
Solve verified — a real, undoable edit, and the tooltip
says so plainly: "Pin this tier to the value Deep Solve verified, as an exact
scale value." A target or a picked corner of the tier goes with the same step;
**Undo** brings it back.
You can pin several rows of one run, one after another.
After any other change of the design the rows are out of date, and **Pin** tells
you to run Deep Solve again.

## Optimize

![The Optimize tab: the tiles under AIM FOR and the Optimize button.](../../../../assets/optimizer_1.png)

**Optimize** is a coordinate search over the angles of the tiers it is
allowed to move. It looks for a few different good designs, ranks them, and
shows you each one next to the design you started with. Nothing changes in
your design until you click **Apply**.

Everything is on the inspector's own **Optimize** tab, from top to bottom:
choose what to favor, say what may change, run, and pick a result. A small
**?** button at the right of the tab row opens this section.

In the Simple interface (Chapter 17) the tab shows only what most designs
need: the tiles under **AIM FOR** (the seven presets and **Lively**; **Custom** only when it
is already chosen), the **Optimize** and **Cancel** buttons with the time
estimate and progress bar, and the whole candidate list with **Preview**,
**Compare** and **Apply**. The "What May Change" ticks, the angle ranges, the
Budget, Starts, Seed and Candidates fields and Polish are hidden, not removed: they
keep their values, the search uses them, and nothing about a run changes. When
any of them is not at its default, the tab says "Some advanced settings are in
use. Switch to Advanced to see them." The rest of this section describes the
Advanced tab. The switch **Keep the Design's Look (Angles Only)**, described
next, is shown in both interfaces: in Simple it is a row of its own above the
**Optimize** button.

### Keep the Design's Look

**Keep the Design's Look (Angles Only)** makes Optimize fine-tune the angles only. Every
facet keeps its place and its size within a fifth, the rows keep their order,
and the table, the crown and the pavilion stay close to the design. The search
may still turn a tier a little, but it never reshapes the stone. Turn the
switch off to let Optimize reshape the design.

- **Share.** How much of the stone's surface one tier covers: its facets'
  area as a fraction of the crown, the pavilion or the girdle zone it belongs
  to. The crown and the pavilion are measured as seen from the top, the way the
  stone looks face-up; the girdle uses its true area. A tier's share may change
  by at most a fifth of itself, with a small allowance for tiers that cover very
  little.
- **Row order.** Which of two tiers of a zone is the steeper. Two tiers that
  differ by more than a twentieth of a degree must stay in the same order;
  tiers that are equal must stay equal.

The switch starts **on** in the Simple interface and **off** in the Advanced
interface, and it is **on** in the browser and on Android. It keeps its setting
for the rest of the session. With it on, a candidate that breaks any of these
limits is thrown away before it can be ranked, and the search does not relax a
meet to find one.

### Objective

The tiles under **AIM FOR** pick what the search should favor. Each choice sets
the same five weights; they only differ in which one counts most. A line
under the tiles says what the chosen one favors.

| Objective | Windowing | Extinction | Tilt Brilliance | Yield | Tone |
|---|---|---|---|---|---|
| Balanced | 1 | 1 | 1 | 0 | — |
| Brilliance | 1 | 1 | 4 | 0 | — |
| Low Windowing | 4 | 1 | 1 | 0 | — |
| Low Extinction | 1 | 4 | 1 | 0 | — |
| Keep Weight | 1 | 1 | 1 | 3 | — |
| Lighten Dark Rough | 1 | 1 | 1 | 0 | 3 lighter |
| Intensify Pale Rough | 1 | 1 | 1 | 0 | 3 deeper |

Windowing and extinction score lower-is-better; tilt brilliance scores
higher-is-better. The blended **Score** the candidate lists show is
higher-is-better too: it is 100 minus the weighted windowing, extinction,
brilliance and yield shortfall, so 100 is best and 0 is worst. **Keep
Weight** also makes the weight of the finished stone count, so the search prefers angles that leave less of the rough
behind (the same *how much of the preform is being thrown away* figure the
Preform tab's Volumetric Yield reports).

While it searches, Optimize measures on a coarser grid; every candidate in the
list is measured again on the grid, under the light and by the method of the
figures cards. In the windowing, extinction and tilt brilliance of the score,
which are means over the tilts, views near face-up count most: each view is
weighted by the square of the cosine of its tilt, so a view tilted by 60° counts
a quarter of the face-up view. The list's figures are therefore not the card's
table-up figures. The **Tilt average** of the figures card and Compare is a
plain mean, in which every tilt counts the same (Chapter 17).

The last tile, **Custom**, shows the three weight fields, the **Yield
Weight** slider (`0` to `3`) and the **Tone** slider (`-3` to `3`: left pulls
the face-up color lighter, right deeper and stronger, `0` leaves the color
out) so you can set them yourself. A weight is zero or any positive number;
zero leaves the figure out, and a higher number matters more relative to the others. The fields
accept a calculation such as `1 + 0.5`. Choosing a preset first and then
**Custom** starts you from that preset's numbers.

#### Lively

**Lively** is the Balanced objective plus one more term, which looks at the pattern of the face and not only at the three figures. It keeps the center from going flat or mirroring the viewer: while the search tries angles, each try is also rocked a few degrees, and a try that leaves the center mirroring the viewer, one-note, static or short of sparkle scores worse (the weaknesses of Chapter 31, "What the App Sees"). Its hint reads "Keeps the center from going flat or mirroring the viewer. Slower: each try also rocks the stone." The line under the tiles says "Lively: Balanced, plus a pattern term: keeps the center from going flat or mirroring the viewer."

Because every try is also rocked, a Lively run takes longer than the other objectives. The estimate says so: "Estimated time: about 40 seconds (each try also rocks the stone)." Like every other term it is rated under the Grading tray. Its tile is there in both interfaces. In **Custom** it is one more weight, **Lively** (a slider; 0 leaves the pattern out and is the same as not using the term). Retarget's objective list has no Lively, and the Android app does not list it.

#### Lightening Dark Rough and Intensifying Pale Rough

The face-up *tone* is the color of the light that comes back out of the
table, looking straight down at the stone. It is worked out from the body
color in the Stone tab and how far the light travels through it, under the
**Grading tray**, the light every optimization rates with (whatever rig the
picture shows). The swatch is that light's color as your screen shows it.

- **Lighten Dark Rough** looks for the angles that return the lightest color
  (higher `L*`). Pick it when the rough is so dark that the stone looks black.
- **Intensify Pale Rough** looks for the angles that return the strongest
  color (higher `C*`). Pick it for pale material such as aquamarine.
- In **Custom**, the **Tone** slider mixes either goal in with the other
  weights.

A stone's color depends on its size, so set the **Girdle Width** on
the Stone tab (or the Preform tab): the search sizes the body color by it, like the traced
picture does. A line under the objective says which size is used, or that none is set
(the color is then worked out for a 7 mm stone).
A material with no body color gives the objective nothing to do, and the same
line says so. Tone does not see color zones (Chapter 29, "Color Patterns"): on a stone with a
color pattern the objective rates the base color only, and the note under the
slider says so.

The cards gain a **Tone** figure (a dot in the predicted color and
the lightness `L*`), and the picked candidate shows two tone rows and a before
and after swatch pair. Green marks the figure the chosen goal pulls on. The
tone is measured with the table up only.

### What May Change

Four tick boxes decide what the search may move and how far. The Simple interface shows only the first; the other three are in the Advanced interface.

- **Keep the Design's Look (Angles Only)** — the first tick; see "Keep the
  Design's Look". With it on, the search fine-tunes the angles and
  leaves the shape of the stone alone.
- **Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)** — a tier pinned
  to a scale value normally stays put (Chapter 3). With this ticked, the
  search may turn a pinned tier too, about the edge where that facet meets
  the girdle, so the girdle outline stays the same while the angle
  changes. Its limits: a pinned tier needs a girdle edge to turn about, a tier
  with an explicit dimensional target (a size in millimeters or a share of the
  width) and a girdle tier stay locked, a tier that follows a relation keeps its
  relation-owned angle, and with **Only Selected Tiers** the unselected tiers
  stay put. The tick starts **on** for a design where every tier is pinned,
  which is every freshly imported design, and **off** for a design that
  already has free tiers. Once you tick or untick it yourself, the app
  stops choosing for you.
- **Keep the Girdle (at Least Half Its Thickness)** — on by default. A
  candidate whose girdle would become thinner than half of the girdle you
  started with, or that would lose the table facet, is thrown away before
  it can be ranked.
- **Only Selected Tiers** — off by default. With it on, only the tiers selected
  in the tier table may move. While no tier is selected, the **Optimize** button
  is off and says "Only Selected Tiers is ticked and no tier is selected. Select
  tiers in the tier table, or untick it."

A tier whose angle follows a relation (Chapter 34, "Relations Between
Tiers," for example `P1 - 2`) is never moved by the search itself. It goes
along with the tier it follows: every candidate is scored with the relations
worked out, and applying a candidate moves the followers too.

The table and the culet are never turned.
With Vary Anchored Tiers on, their depth can follow the meets.
That needs a depth pinned to a scale value, and with **Only Selected Tiers**
on, the tier has to be selected. The girdle stays: at or beyond about 89.5° a
facet is vertical by definition, so there is nothing to optimize on it.

### Angle Ranges

The table of the ranges is in the Advanced interface. Each tier the search may move can change by `5°` either way, never past
`0.5°` or `89.5°`. The line under **ANGLE RANGES** sums up the ranges. Press
**Edit...** beside it to open the table; **Hide** closes it. The table lists
the tier number, its name, its current angle and two fields, **MIN** and
**MAX**. Type your own limits to make a range narrower or wider; **Reset
Ranges** puts the defaults back.

- Write the angles the way the tier table shows them: plain positive numbers,
  flattest first (`36` to `46` for a pavilion tier at 41°, which is also how
  the table starts). The sign is optional, because a tier stays on its side
  of the girdle: `40` and `-40` mean the same for a pavilion tier.
- The fields accept a calculation such as `41.5 + 0.5`. Text that is not a
  number stops the run with a message naming the tier and the field.
- The two ends may be typed in either order. A range that would leave the
  tier's current angle outside it is widened to include it.
- A tier that follows a relation is listed with "follows a relation" and no
  fields. The line above the table counts how many tiers can change and
  how many follow a relation.
- The ranges you typed belong to the tiers shown. If the list of tiers the
  search may move changes (you change the tick for the anchored tiers, add a tier, or
  load another design), the table starts again from the defaults.

### Run

These settings are in the Advanced interface. The search has five settings that are rarely changed. They are folded into one line, **Run**, which shows their values. Click it to open the fields:

- **Budget** — the evaluation budget, `800` by default. A blank field means
  `800`. It accepts a calculation such as `100 * 4`, and the largest budget
  is `100000`.
- **Starts** — how many different starting arrangements the search tries,
  `1` to `32`, `8` by default. A blank field means `8`; `1` is the plain
  single search. See "Several Starting Points".
- **Seed** — the search seed, `0` by default, for a reproducible run: the
  same seed on the same design gives the same result. A blank field means
  `0`. It must be a whole number, `0` or more.
- **Candidates** — how many different good designs to keep, `1` to `5`,
  `3` by default. Each extra candidate costs one more full-fidelity scoring
  at the end (see "How Fast Is It").
- **Polish** — a checkbox, on by default. Leaves the search's second
  (simplex) stage enabled; see "How the Search Runs". Turning it
  off disables that stage entirely.

A line under the **Optimize** button gives the estimated time. Before your first run on a
design it is a rough guess from the number of tiers; after a run it is
worked out from how fast that run actually went, so the next estimate gets
better. It counts the tiers this run may move, so it changes with **Only
Selected Tiers** and the selection.

**Optimize** starts the run and **Cancel** appears beside it while it
goes. A thin bar under the buttons shows how far the search has got. A text
in a budget, seed or range field that cannot be read stops the run before it
starts, with a message naming the field.

While a run with several starts goes, the status line says which start it is
on and the best score so far, for example `start 3 of 8, best 87.59, 412 of
~983 evaluations`. While the app is choosing its starting points it says
"screening starting points" first. When the run ends, the status line names
how many starts ran and which one gave the best result ("across 8 starts (the
best came from start 4)"); start 1 is the search from your own design.

**No choice of precision.** The search always uses a fast evaluation of a
single pose while it runs, and one slow, full evaluation before and after it
(see "How Fast Is It").

### How the Search Runs

The first stage is a coordinate search: it moves one free tier's angle at
a time, scored under a fixed canonical light pose (not necessarily the
light the picture shows — drag the light and these
figures can disagree with what you see until you re-run Optimize).
Every optimization rates under the same light: the **Grading tray** (the
evenly lit hemisphere with a head shadow), the standard light-return definition:
brilliance counts every direction the sky lights, whatever the design. Optimize,
Retarget and Angle Sweep all use it, whatever lighting rig the picture shows,
so their figures compare directly. Some
designs have a ridge where two angles (a crown break and a pavilion main,
say) have to move *together* to hold a critical-angle relation — a search
that only ever moves one angle at a time can grind to a halt on a ridge
like that without reaching the real best point. Once the coordinate
search's own step has shrunk small enough that it's clearly grinding
rather than improving, and **Polish** (Advanced interface) is checked, a second, deterministic
simplex pass takes over and moves every free tier's angle at once,
following exactly that kind of ridge. The polish pass never discards a
genuine improvement from the first stage — it only replaces the result if
it actually finds something better — and it never touches a pinned tier
either, same as the coordinate search.

### Several Starting Points

A coordinate search walks downhill from where it starts, so it can settle in
a good-but-not-best arrangement. With **Starts** (Advanced interface) above 1 the search first
tries a spread of trial arrangements (a quick screening, counted in the
budget), keeps the best of them that differ clearly from each other, and runs
the same search from each. Your own design is always start 1, so the result is
never worse than a single search from it. The starts share the budget, and
the run stops early when extra rounds stop improving anything. Only the
best few starts (as many as **Candidates**) get the polish stage and the
full-fidelity scoring. The starts run side by side on several processor
cores, and the result does not depend on how many cores your computer has: the
same design, settings and seed give the same options. A budget too small to
give every start a few sweeps of the free tiers quietly uses fewer starts;
with **Starts** at 1 the search is exactly the single search. The
web app always runs a single start.

### How Fast Is It

Every candidate evaluated during the search itself is scored at a single,
canonical camera pose (table-up), on a coarser grid of 24 by 24 spots. The
report you see before and after the run, by contrast, is always scored at
full fidelity: the same 4-axis tilt sweep the Tilt Performance dialog uses
(721 views, all tilts to ±90°), on the figures' grid of 48 by 48 spots. A full
tilt sweep took about 29.5 seconds on the 16-thread Linux reference system, so
one such scoring costs far more than one evaluation of the search. The Tilt Average
Range preference (Chapter 17) does not change it: Optimize always rates all
tilts to ±90°. With several starts, the evaluations run side by side. On a
large, heavily meet-derived design (over a hundred tiers), each evaluation
re-solves the whole design and costs much more, so a run can take minutes;
lower **Budget** or **Starts** (Advanced interface) for such a design. There is no cheap incremental
resolve to fall back on once tiers are genuinely free; every evaluation pays
for a real solve.

The estimate under **Optimize** allows one full-fidelity score for the baseline
and one per requested candidate. The actual number of scores can differ when a
candidate is rechecked or rejected. The estimate combines the search budget with
the last usable measured rate when available. Otherwise it uses a rough rate
based on the design size.

On the 16-thread Linux reference system, the **Balanced** objective on a
12-tier round brilliant in rutile took about 171.5 seconds with Fast search,
polish and Full scoring. The run used one start, requested three candidates,
and completed 195 logical evaluations with a budget of 200.

Optimize runs off the main thread with real progress and a real Cancel —
it stops the search close to mid-run (within about one evaluation's
latency), and a cancelled run still shows the best partial result found up to
that point, clearly marked as partial. While it runs, the status line names whichever phase is actually
underway: "scoring the starting point at full fidelity" before the search
proper begins, "screening starting points" while a several-start run chooses
its starts, `N of ~M evaluations` during the coordinate search (with `start
K of S, best X` in front when there are several starts),
`(polish) N of ~M evaluations` during the polish pass, and "scoring the
result at full fidelity" at the very end. The traced picture holds still while the run
lasts, so the search has the processor: its status pill reads "Paused while Optimize
runs", and the render goes on when the run ends. The Angle Sweep holds the render
the same way ("Paused while the Angle Sweep runs").

### Why Optimize Can Be Disabled Outright, and What "Nothing Free to Move" Means

Like **Deep Solve** (Advanced interface), the **Optimize** button is off while
there is nothing it could do: with no tier free to move, a run would change
nothing. Point at the button to read why.

For a design you have just imported, with the tick for the anchored tiers off, it reads:

> Every available angle is pinned. Turn on "Vary Anchored Tiers", or adopt a meet.

Nothing is wrong with such a design: every tier still has the depth of the file
(see "Why Every Imported Tier Starts Pinned"). You have two ways out, both in the
Advanced interface: adopt at least one tier, or use the tick for the anchored tiers,
which lets the search turn the pinned tiers about their girdle edges. For an
imported design the box starts ticked. Other reasons name the selection, the
angle ranges, a depth target or a missing hinge.

When the button is on, its hint says how many tier angles can vary, how many
pinned tiers turn about a hinge, that every try is rated under the grading tray,
and how many evaluations the run may use.

If a run starts and no tier turns out to be free, the status line does not
report an empty result. It says that nothing could be changed with these settings
and suggests checking **Only Selected Tiers** and the angle ranges.

### Reading the Candidates

![The Optimize tab after a run, with the best candidate picked.](../../../../assets/optimizer_2.png)

When a run finishes, the results stand under **RESULTS**, best first. The first
card, **Start**, is the design you started with. **Details** beside the heading
opens the report of a run that found something; every other ending (stopped,
nothing found, no gain, failed) shows without it. A card gives its rank, 1 for
the best, and how many tiers it changes ("3 tiers changed"); a tier that follows
a relation counts when it moves along. Under that stand its figures, from left to
right:

- **Score** — the blended score of the weights, from 0 (worst) to 100 (best).
- The look badge, after a run that did not keep the look (described below).
- **Bril.** — tilt brilliance, **Wind.** — windowing, and **Ext.** — extinction,
  as percentages: the weighted means over the tilts (see "Objective").
- **Yield** — the share of the rough that is thrown away.
- **Tone** — the face-up lightness `L*` of the light the stone returns, with a
  dot in its predicted color, 100 being colorless. It is there only after a run
  whose objective uses the tone.

A green ▲ marks a figure that beats the starting design, a red ▼ one that is
worse, so a trade-off (better windowing for a little less brilliance, say) is
visible at a glance. The candidates are kept apart on purpose: each differs from
the others by at least half a degree on some tier, so a later card is not just
the first one with a tier nudged slightly.

Click a card to pick it. The picked candidate's before and after figures
(each of the three objective components, the yield and the combined score)
appear under the list, followed by a "Tiers This Would Change" table that
names each tier with its from and to angles. Picking a card also turns on
**Preview**, which shows that candidate in the main editor renderer
without touching the real design; clicking **Start**, or unticking
**Preview**, goes back to the live design. **Compare...** shows the
before/after comparison in the picture (Chapter 14), with the Optimize
controls still beside it. Close returns to the renderer; Discard Preview also
turns the candidate preview off. Neither action applies the candidate.

The cards are *one Tab stop*. With the keyboard on them, the Up and Down arrow keys move
through **Start** and the candidates, and the card you land on is picked and
previewed exactly as if you had clicked it. A colored frame shows the card the
keyboard is on, and a screen reader announces each card as "Starting Stone" or
"Candidate 2" with its score.

If nothing could be improved, the status line says so plainly (*No better
arrangement found*, and that nothing was changed), only the **Start**
card is shown, and there is nothing to apply. With **Keep the Design's Look (Angles Only)** on, the line
says that no better design keeps this look instead, with the number of
evaluations, and says to turn the switch off to let Optimize reshape the
design; no meets were relaxed. When it does find something, the line ends
"The best changes 3 tiers and keeps the design's look." A run that was
cancelled still lists the best candidates found up to that point, and the
status line says the result is partial.

**The look badge.** A run with the switch off judges every candidate against
the same limits and marks it with a small badge on its card. **Look kept** means
every facet keeps its share within a fifth and the rows keep their order.
**Look changed** means something moved further; hover the badge for the
largest changes, at most three, the worst first:

- a tier whose share changed, for example `Girdle Main: share +46 %`;
- two tiers that swapped order, "Rows reordered: Break and Main";
- the table, the crown, the pavilion or the girdle moved more than the
  limit, for example "Table +9 points" or "Crown height +6.1 % of width";
- the length-to-width ratio, "Length/width ratio +0.08", or the meets moving,
  "Meets moved 8 % of the stone".

The badge is a report, not a rule: a candidate marked **Look changed** can
still be picked, previewed and applied. A run with the switch on shows no
badges, because every candidate in it already keeps the look.

### Pattern Rows

A run can raise brilliance by flattening the pattern of the face, so the picked candidate also shows four rows, under the figures and the tone rows, each with the starting value, the value for the candidate, the change and a word (better, worse or same):

- **Contrast** — the face's Contrast (Chapter 32).
- **Viewer's reflection (center)** — the share of the center that mirrors the viewer. Lower is better.
- **Static area (center)** — the share of the center that looks the same in every pose of a small rock. Lower is better.
- **Light mix (center)** — how many different directions the center returns light from, 0 (one) to 100 (even). Higher is better.

Under the rows a line reads "Pattern rows are rated table up and rocked under the grading tray." They are measured after you pick a candidate, a moment later than the other figures and off the main thread, once for the starting design and once for each candidate you pick. Each value is rounded to whole points before the change is worked out. A change of 30 points or less reads "same" on these four result rows. The band is for reading the result after selection. The search uses its own scoring. A design whose material is a custom one from your library gets no pattern rows. The tilt rows of the result do not change: they stay the mean over every tilt to ±90°.

### The Explore Paths Offer

When a run ends with no better angles, with a best candidate that changes no tier by much, or with only a small gain, the result ends in a box that says so ("Optimize found no better angles." or "Optimize found only a small gain: 0.20 points.") with a link, **Explore Paths**. Its tooltip reads "Tries structural changes the Optimize search cannot make, and keeps the ones that can be cut." The link opens the Paths view (Chapter 31). A cancelled run and a stale result show no offer.

### A Result Is Only a Report Until You Click Apply

Nothing in the list changes the design on its own. Click **Apply This
Candidate** to commit the picked candidate as one real, undoable edit — this
is the only thing that turns an Optimize run into an actual change. The edit
sets the new angles, moves each turned tier's mast, and re-works every
relation, so tiers that follow a changed tier move with it, all in the same
undo step. One **Undo** puts the whole design back.

Apply is only available while:

- you have picked a candidate, and
- the design has not been edited since that result was computed. If it has,
  the list stays on screen for reference with a note ("The design changed
  after this run. Run Optimize again to apply a candidate."), and Apply
  stays off. Nothing is applied against a design the result no longer
  describes.

Applying clears the list, because it described the design before that edit.
Run Optimize again if you want a fresh search from the new design.

After Apply, treat the design as any other edit: click **Solve** again to
confirm it still closes, and check the manufacturability warnings.

Retarget's own Optimize stage (Chapter 35) runs this exact same search, seeded
from a material-shifted starting point, so everything above about staging,
free tiers, and the two-stage search applies there too.

## Tune: Improving a Design by Hand

In the Advanced interface the Optimize tab has three views: **Search**, **Tune** and **Paths**. **Search** is everything above: the automatic search.
**Paths** looks for changes that no angle can bring, such as an added or a merged tier (Chapter 31). The Simple interface shows Search alone and
opens Paths with the button **Explore Paths...** under **Optimize**.

**Tune** is the hand-driven partner of the search. It
takes the tiers one at a time, in the order an experienced cutter would work, and
keeps the figures in front of you while you move each angle. Nothing is searched
for you; every change is yours, and every change is a normal, undoable edit.

The top of the Tune view shows **against:** with the Baseline's label, and a **Set as
Baseline** button, so you can see what the figures are measured against and set a new
starting point where you work. Watch the figures card over the picture (Chapter 5)
while you tune: it shows the change of every figure, with a gray dash when the change
is within the noise threshold.

![The Tune view of the Optimize tab with the pavilion main selected.](../../../../assets/optimizer_tune.png)

**Tiers (Tuning Order).** The list holds every tier with an angle, in the order a
cutter usually works: the pavilion main first, then the crown main, then the other
crown tiers, then the other pavilion tiers, then the girdle tiers. Each row shows the
tier's code and name, its angle, and, when it differs from the Baseline, the change
(`40.75 -> 41.25`). A tick marks a tier you have accepted this session. A tier whose
angle follows another one (a relation such as P2 = P1 - 2) and a girdle tier are listed
grayed with a note and cannot be picked; change the tier they follow instead. In the
Advanced interface **Up** and **Dn** on a row change the tuning order; the order is
kept for the session.

**The selected tier.** Click a tier. The panel names it (`PAVILION MAIN (P1) 41.25°`)
and offers, under **Angle (Degrees)**:

- **-0.5**, **-0.1**, **+0.1**, **+0.5** nudge the angle (negative is flatter,
  positive is steeper) and the angle box takes a typed value. Each is one undo step.
- The figures card over the picture updates a moment after the design is solved
  again.

**The mini sweep (Advanced interface).** When a tier is selected, a small chart is
drawn in the background: that one tier's angle over a stretch of about two degrees
either side of where it is now, in steps of a quarter of a degree, with every other
tier left as it is. Choose the figure to optimize in the **Objective** list. Colored
toggles show or hide Brilliance, Windowing, Extinction, Fire and Scintillation together,
so a proposed angle's effects on other figures are visible. Each curve is independently
scaled to its measured range, shown with its units in the legend: compare their shapes,
not their heights. Hover readouts give the actual values. Visibility changes reuse the
same sweep and do not change the objective or the design. The chart marks
the current angle with a ring and the best angle with a star, and shades the
stretches whose angles are as good as the best one within that figure's noise
threshold (the plateau; Chapter 21, "Two Tiers: Crown Against Pavilion"): anywhere in the shaded stretch is as good as
the star. Move the pointer over the chart to read an angle off; a *click sets that
angle on the tier*, as one undo step. The chart carries **Out of Date** when another
tier has changed since it was drawn; it is drawn again when the design settles, or
press **Recompute**. If no angle in the range gives a stone, the chart says so.
**Jump to Best** sets the best angle on the chart (one undo step).

**Pair With (Advanced interface).** Two tiers often interact, so the best angle for
one depends on the other. **Pair With...** lists the other tiers; choose one and the
Angle Sweep opens in Two Tiers mode, already filled in for the two tiers around their
current angles (Chapter 21).

**Accept, Revert This Tier and Next Tier.**

- **Accept** keeps the design as it is now as a trial (see the History tab's
  Trials view, Chapter 18) and ticks this tier as tuned.
- **Revert This Tier** puts the tier back to the angle it has in the Baseline, as one
  undo step.
- **Next Tier** selects the next tier in the tuning order that is not accepted yet.

A sensible hand-tuning session: set the Baseline (it is set for you when the design
opens), start with the pavilion main, read the chart for the plateau, move the angle to
the middle of it, **Accept**, and go to the next tier. If the star moved after you
changed another tier, redraw it. Use Pair With when two tiers seem to fight. The chart
and the figures card use the same scoring as Optimize and the Angle Sweep, under the Grading
tray lighting, so their numbers agree.

## Putting It Together

A typical improvement workflow after loading a library design:

1. Load the design (Chapter 3) — everything starts pinned.
2. **Adopt** (Advanced interface) the tiers you want the solver (and Optimize)
   to be free to move — typically the ones you actually intend to refine. Use **Adopt
   All** or **Adopt Sel.** if you want several at once.
3. **Solve** to confirm it still closes with those tiers meet-derived.
4. Optionally run **Deep Solve** (Advanced interface) to check the result still matches the
   proportions printed for the design, and **Pin** any tier it corrects.
5. Run **Optimize** with the Objective that reflects what you care about
   most.
6. Compare the candidates with the **Start** card, then **Apply** the one
   that looks like a real improvement.
7. **Solve** once more and re-check manufacturability warnings before
   exporting.

## Next Steps

Chapter 31 covers Design Paths, which tries the changes that Optimize cannot make. Continue to Chapter 9 for rendering and export, Chapter 11 for saving and
file formats, or Chapter 14 for the Baseline, Compare to Baseline and the
tilt-curve persistence rule.
