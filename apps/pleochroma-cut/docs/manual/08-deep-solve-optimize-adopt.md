# 8. Deep Solve, Optimize, Adopt, and Apply

## What You Will Do

This chapter covers the editor's four more advanced tools: verifying a
solve against the catalog's own printed proportions (Deep Solve),
searching for better tier angles (Optimize), converting an imported tier
back to real meet geometry (Adopt), and committing an Optimize result
(Apply). It also covers why an imported tier's "mast error" blocks
Optimize, and how to fix it.

## Why Every Imported Tier Starts Pinned

When you load a real `.asc` file into the editor (Chapter 3), the app pins
**every** tier to its exact recorded depth — even a tier whose file
actually said "meets facets P1, P2." This is deliberate: it reproduces the
source file's geometry exactly, with no risk of a re-solve drifting from
the original the moment you open it. Trusting meet-point geometry alone would move the geometry of roughly nine
designs in ten on the first Solve (only about 11% of designs have every
meet-derived tier within 10% of its recorded mast), so pinning avoids that
risk. The cost is that a freshly loaded
design has **zero free tiers** — nothing the solver derives, and nothing
Optimize can move on its own — until you tell the app to trust a tier's
real geometric meaning instead of its pinned number. That is what Adopt is
for. (Optimize can also turn pinned tiers about their girdle edges when you
tick **Vary Anchored Tiers**; see "Optimize," below.)

## Adopt

The **Adopt** button in the ACTIONS group at the end of a tier's row
(Chapter 3) appears whenever
the source file's meet instruction is still recoverable and the tier is not
the last one of its block that is pinned to a depth (see "One Fixed Depth
for Every Block" below). The app keeps that
instruction (internally `imported_meet`) next to the pinned value, so it can
be offered back one tier at a time. Click it to convert that one tier from
"pinned depth" back to the file's actual geometric intent (for example,
"meets P1, P2" instead of an exact number). Its tooltip reads: "File says
this tier ‹meets ...›. Click Adopt to switch to it so the solver and
Optimize can move this facet. A message then says how far the meet lands
from the pinned depth."

Two more buttons adopt several tiers at once, both as a single Undo step:

- **Adopt All** — adopts every tier in the design that still has a
  recoverable imported meet. Tooltip: "Adopt every tier's imported meet at
  once, as one Undo step."
- **Adopt Sel.** — adopts only the tiers currently selected (Ctrl-click or
  Shift-click, Chapter 4). Tooltip: "Adopt the imported meet of every
  selected tier, as one Undo step."

**Adopt solves the design again.** Every adopted tier gets its depth from
its meet instead of from the pinned number, so each of the three Adopt
actions starts a solve right away, in the background for a design too large
to solve at once. The status strip shows the result.

### One Fixed Depth for Every Block

The solver needs one tier with an exact depth in each block (crown,
pavilion and girdle) to hang the other depths on; a block without one does
not solve (Chapter 5). Adopt trades pinned depths for meets, so it never
takes the last one:

- A row offers **Adopt** only while another tier of its block is still
  pinned. The last pinned tier of a block has no Adopt button, and a block
  with a single tier never has one.
- **Adopt All** and **Adopt Sel.** leave the first tier of a block pinned
  where they would otherwise switch every pinned tier of that block. The
  message after adopting names the tiers that stayed pinned.

To adopt the meet of a tier that stayed pinned, pin another tier of the
same block first (**Pin**, Chapter 3): its Adopt button comes back.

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

Lengths are in millimetres when the design has a girdle width, otherwise
a percentage of the stone's size. A move within the tolerance of a meet
(0.005 % of the stone's size, half a micrometre at 10 mm) counts as "on":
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
authoritative: the tier's constraint becomes a real meet ("meets P1, P2"
or an unspecified vertex), so the solver derives its mast
from where that facet's plane actually meets its neighbours,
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
  derived from its neighbours rather than pinned, any later edit to a
  neighbouring tier's angle, indices, or constraint — including adopting
  or optimizing a *different* nearby tier — can change where that meet
  vertex actually lands, and so change the adopted tier's live mast. This
  is real geometry moving, not noise: it is the whole point of adopting a
  tier, so the solver and Optimize are free to move it.

If you want a tier to stop moving again once you like where it landed,
use **Pin** (Chapter 3) to freeze its current solved mast back into an
exact scale-reference anchor — the reverse of Adopt.

## Trusting the SOLVE Column, and Fixing "Mast Errors"

Chapter 3's "Trusting the SOLVE Column" table lists every label this
column can show. Two of them —**Least-squares est.** and **FAILED
(untrusted)**, both shown in bold amber — are what this chapter means by a
tier having a "mast error": the solver either had to fall back to a
per-block estimate because no real meet-vertex candidate existed, or could
not produce even that. A tier in either state, or still showing **not
solved** / **blocked** / **no anchor yet**, has an *uncertain* solve
strategy, and Optimize will not move it (see below) until it is fixed.

To fix an uncertain tier:

- **No anchor yet** — its own block has no anchor tier at all. For a crown or
  a pavilion, set one of its tiers to **Center Point** (Chapter 4), which
  needs no number. Otherwise use the row's **Add Anchor** button (Chapter 3)
  or Chapter 4's Girdle Facet Preset, then Solve.
- **Blocked** — a *different* block is missing its anchor. Fix that block
  first; this tier needs nothing done to it directly.
- **Least-squares est. / FAILED** — the tier's own **Meets** constraint
  does not resolve to a real vertex: a **Named Facet(s)** reference names
  a facet that does not actually intersect this one where you expect, or
  the tier's angle/indices put its plane somewhere with no usable meet at
  all. Open the Tier tab (Chapter 4), check the facet names and angle, and
  correct them — or, if you are confident in the current solved position,
  **Pin** it as an exact anchor instead of chasing a meet.

## Deep Solve

**Deep Solve** is a separate, much slower, external verification pass — it
answers "does this design's geometry actually reproduce the proportions
printed in the catalog?" rather than "does this design close?"

- It compares candidate mast solutions against the design's own printed
  proportions from the catalog: **Vol/W³** (volume over width cubed),
  **L/W** (length/width), **C/W** (crown/width), **P/W** (pavilion/width),
  and **H/W** (height/width) — the same five figures a Deep Solve run's
  own log prints, e.g. "Vol/W3 0.6013".
- It reports a verdict plus a report of exactly what it changed:

  | Field | Meaning |
  |---|---|
  | Initial score | Combined deviation from the printed proportions before any repair. |
  | Score after calibration | Deviation after a coarse anchor-calibration pass (equal to the initial score if nothing adjustable was found). |
  | Final score | Deviation of the configuration actually returned. |
  | Accepted | Whether the final score is within verification tolerance — a real pass/fail. |
  | Overrides applied | How many individual vertex-level decisions the search changed. |
  | Anchor moves applied | How many anchor (scale-reference) values the search adjusted, counted separately from overrides. |
  | Pipeline runs | How many full solves the search tried in total (1 means the plain solve was already accepted, or nothing was found worth trying). |

  The verdict line itself reads either "**ACCEPTED** — reproduces the
  printed figures to verification accuracy (not a correctness proof, only
  a strong external signal)" or "**not accepted** — still deviates from
  the printed figures."
- **It never changes the design on its own.** Deep Solve is a read-only
  diagnostic; it reports and suggests, and nothing it finds is written
  back to the tier list unless you separately make the same change
  yourself, or use Pin (below).
- It runs off the main thread and can take real time — a mean of roughly
  68 solves per design on the app's own reference corpus, which can mean
  minutes on a large design.
- **Clicking Cancel abandons only the on-screen wait.** The background
  computation keeps running to completion regardless; you simply stop
  waiting for its result, which is then discarded rather than shown.
- **The traced picture holds still while it runs.** The status pill of a
  Path-Traced or Ray-Traced picture reads "Paused while Deep Solve runs" and the
  render goes on when the run ends.

Deep Solve grays itself out, with the specific reason shown right on the
button when you hover it, in these four cases:

1. **No printed proportions to check against** — a brand-new design, or
   one loaded from a reconstructed schedule with no catalog proportions:
   "Deep Solve needs this design's printed proportions. Enter the figures
   from its published source."
2. **No usable figure** — the printed proportions are all empty, or one of
   them is not a finite positive number: "Enter at least one finite
   positive printed proportion from the source."
3. **No valid schedule** — the design has no tiers or no positive index
   gear: "Add valid tiers and a positive index gear before Deep Solve."
4. **Nothing to repair** — every tier is already pinned to its recorded
   mast (nothing has been Adopted yet): "Every tier is pinned. Use Adopt on
   an imported meet before Deep Solve has anything to repair."

A design with **concave tiers** is not one of these cases. Deep Solve
verifies the **flat stone** (the planar solve from the flat tiers): that is
what printed proportions describe, and the concave tools are not part of
them. The hint says so, and the verdict line adds "(flat stone; N concave
tiers are not part of the printed proportions)" (or "tier is" for a single one). A pass therefore says
the flat facets reproduce the printed figures; it does not check the
carved stone. If you type figures you measured on the carved stone into
the Printed Proportions form, Deep Solve will report "not accepted" for a
correct design, because it compares them with the flat stone.

If the design was edited since it was loaded, the log also appends a
caveat that the printed-proportion targets "may no longer describe the
design you are holding" — worth rereading before trusting an old verdict
against a design you have since changed.

### Pin to Verified Mast

Once Deep Solve has run, its Details popup lists any tier whose mast it
adjusted, each with its own small **Pin** button. Clicking it converts
that one tier's constraint to an exact scale-reference anchor at Deep
Solve's own verified mast value — a real, undoable edit, and the tooltip
says so plainly: "Pin this tier to Deep Solve's verified mast, as an exact
scale-reference constraint. A no-op (with an explanatory toast) once this
run is stale." If the design has changed since that Deep Solve run
finished, clicking Pin does nothing but tell you to re-run Deep Solve
first — it never pins a value that might no longer be the right one.

## Optimize

![The Optimize tab with the Objective list open.](../../../../assets/optimizer_1.png)

**Optimize** is a coordinate search over the angles of the tiers it is
allowed to move. It looks for a few different good designs, ranks them, and
shows you each one next to the design you started with. Nothing changes in
your design until you click **Apply**.

Everything is on the inspector's own **Optimize** tab, from top to bottom:
choose what to favor, say what may change, run, and pick a result. A small
**?** button at the right of the tab row opens this section.

**In the Simple interface** (Chapter 17) the tab shows only what most designs
need: the **Objective** list (the seven presets and **Lively**; **Custom** appears only when it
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

**Keep the Design's Look** makes Optimize fine-tune the angles only. Every
facet keeps its place and its size within a fifth, the rows keep their order,
and the table, the crown and the pavilion stay close to the design. The search
may still turn a tier a little, but it never reshapes the stone. Turn the
switch off to let Optimize reshape the design.

- **Share** is how much of the stone's surface one tier covers: its facets'
  area as a fraction of the crown, the pavilion or the girdle zone it belongs
  to. The crown and the pavilion are measured as seen from the top, the way the
  stone looks face-up; the girdle uses its true area. A tier's share may change
  by at most a fifth of itself, with a small allowance for tiers that cover very
  little.
- **Row order** is which of two tiers of a zone is the steeper. Two tiers that
  differ by more than a twentieth of a degree must stay in the same order;
  tiers that are equal must stay equal.

The switch starts **on** in the Simple interface and **off** in the Advanced
interface, and it is **on** in the browser and on Android. It keeps its setting
for the rest of the session. With it on, a candidate that breaks any of these
limits is thrown away before it can be ranked, and the search does not relax a
meet to find one.

### Objective

The **Objective** list picks what the search should favor. Each choice sets
the same four weights; they only differ in which one counts most. One line
under the list says what the chosen entry favors.

| Objective | Windowing | Extinction | Tilt Brilliance | Yield | Tone |
|---|---|---|---|---|---|
| Balanced | 1 | 1 | 1 | 0 | - |
| Brilliance | 1 | 1 | 4 | 0 | - |
| Low Windowing | 4 | 1 | 1 | 0 | - |
| Low Extinction | 1 | 4 | 1 | 0 | - |
| Keep Weight | 1 | 1 | 1 | 3 | - |
| Lighten Dark Rough | 1 | 1 | 1 | 0 | 3 lighter |
| Intensify Pale Rough | 1 | 1 | 1 | 0 | 3 deeper |

Windowing and extinction score lower-is-better; tilt brilliance scores
higher-is-better. The blended **Score** the candidate lists show is
higher-is-better too: it is 100 minus the weighted windowing, extinction,
brilliance and yield shortfall, so 100 is best and 0 is worst. **Keep
Weight** also makes the weight of the finished stone count, so the search prefers angles that leave less of the rough
behind (the same "how much of the preform is being thrown away" figure the
Preform tab's Volumetric Yield reports).

The last entry, **Custom**, shows the three weight fields, the **Yield
Weight** slider (`0` to `3`) and the **Tone** slider (`-3` to `3`: left pulls
the face-up color lighter, right deeper and stronger, `0` leaves the color
out) so you can set them yourself. A weight is any
positive number, and higher matters more relative to the others. The fields
accept a calculation such as `1 + 0.5`. Choosing a preset first and then
**Custom** starts you from that preset's numbers.

#### Lively

**Lively** is the Balanced objective plus one more term, which looks at the pattern of the face and not only at the three figures. It keeps the center from going flat or mirroring the viewer: while the search tries angles, each try is also rocked a few degrees, and a try that leaves the center mirroring the viewer, one-note, static or short of sparkle scores worse (the weaknesses of Chapter 31, "What the App Sees"). Its hint reads "Keeps the center from going flat or mirroring the viewer. Slower: each try also rocks the stone." The line under the list says "Lively: Balanced, plus a pattern term: keeps the center from going flat or mirroring the viewer."

Because every try is also rocked, a Lively run takes longer than the other objectives. The estimate says so: "Estimated time: about 40 seconds (each try also rocks the stone)." Like every other term it is rated under the Grading tray. It is in the Objective list in the Simple and the Advanced interface. In **Custom** it is one more weight, **Lively** (a slider; 0 leaves the pattern out and is the same as not using the term). Retarget's objective list has no Lively, and the Android app does not list it.

#### Lightening Dark Rough and Intensifying Pale Rough

The face-up **tone** is the color of the light that comes back out of the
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

A stone's color depends on its size, so set the **Girdle width** on
the Stone tab (or the Preform tab): the search sizes the body color by it, like the traced
picture does. A line under the objective says which size is used, or that none is set
(the color is then worked out for a 7 mm stone).
A material with no body color gives the objective nothing to do, and the same
line says so. Tone does not see color zones yet (Chapter 24): on a stone with a
color pattern the objective rates the base color only, and the note under the
slider says so.

The candidate list gains a **Tone** column (a dot in the predicted color and
the lightness `L*`), and the picked candidate shows two tone rows and a before
and after swatch pair. Green marks the figure the chosen goal pulls on. The
limits: the tone is measured table-up only, and the physical color editor's
recipes work the same way but are not needed.

### What May Change

Four tick boxes decide what the search may move and how far.

- **Keep the Design's Look (Angles Only)** — the first tick; see "Keep the
  Design's Look," above. With it on, the search fine-tunes the angles and
  leaves the shape of the stone alone.
- **Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)** — a tier pinned
  to a scale value normally stays put (Chapter 3). With this ticked, the
  search may turn a pinned tier too, about the edge where that facet meets
  the girdle, so the girdle outline stays the same while the angle
  changes. The tick starts **on** for a design where every tier is pinned,
  which is every freshly imported design, and **off** for a design that
  already has free tiers. Once you tick or untick it yourself, the app
  stops choosing for you.
- **Keep the Girdle (at Least Half Its Thickness)** — on by default. A
  candidate whose girdle would become thinner than half of the girdle you
  started with, or that would lose the table facet, is thrown away before
  it can be ranked.
- **Only Selected Tiers** — off by default. When it is on *and* at least
  one tier is selected in the tier list, only the selected tiers may move.
  With the box ticked but nothing selected, Optimize moves every tier it
  could move, the same as with the box unticked.

A tier whose angle follows a relation (Chapter 4, "Relations Between
Tiers," for example `P1 - 2`) is never moved by the search itself. It goes
along with the tier it follows: every candidate is scored with the relations
worked out, and applying a candidate moves the followers too.

A horizontal tier (the table, the culet) and a vertical one (the girdle) are
never moved: at or beyond about 89.5° a facet is vertical by definition, so
there is nothing to optimize on it.

### Angle Ranges

Each tier the search may move can change by `5°` either way, never past
`0.5°` or `89.5°`. Press **Angle Ranges...** (it reads **Hide Angle Ranges** while the table is open) to see them. The table lists
the tier number, its name, its current angle and two fields, **MIN** and
**MAX**. Type your own limits to make a range narrower or wider; **Reset
Ranges** puts the defaults back.

- Write the angles the way the tier list shows them: plain positive numbers,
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
  search may move changes (you tick **Vary Anchored Tiers**, add a tier, or
  load another design), the table starts again from the defaults.

### Run

- **Budget** — the evaluation budget, `800` by default. A blank field means
  `800`. It accepts a calculation such as `100 * 4`, and the largest budget
  is `100000`.
- **Starts** — how many different starting arrangements the search tries,
  `1` to `32`, `8` by default. A blank field means `8`; `1` is the plain
  single search. See "Several Starting Points," below.
- **Seed** — the search seed, `0` by default, for a reproducible run: the
  same seed on the same design gives the same result. A blank field means
  `0`. It must be a whole number, `0` or more.
- **Candidates** — how many different good designs to keep, `1` to `5`,
  `3` by default. Each extra candidate costs one more full-fidelity scoring
  at the end (see "How Fast Is It," below).
- **Polish** — a checkbox, on by default. Leaves the search's second
  (simplex) stage enabled; see "How the Search Runs," below. Turning it
  off disables that stage entirely.

Under the fields a line gives **Estimated time**. Before your first run on a
design it is a rough guess from the number of tiers; after a run it is
worked out from how fast that run actually went, so the next estimate gets
better.

**Optimize** starts the run and **Cancel** appears beside it while it
goes. A thin bar under the buttons shows how far the search has got. A text
in a budget, seed or range field that cannot be read stops the run before it
starts, with a message naming the field.

While a run with several starts goes, the status line says which start it is
on and the best score so far, for example "start 3 of 8, best 87.59, 412 of
~983 evaluations". While the app is choosing its starting points it says
"screening starting points" first. When the run ends, the status line names
how many starts ran and which one gave the best result ("across 8 starts (the
best came from start 4)"); start 1 is the search from your own design.

**There is no Fast/Full "fidelity" control in the UI.** The search always
uses a fast, single-pose evaluation internally while it searches, and
always brackets the whole run with one slow, full-fidelity evaluation
before and one after — see "How Fast Is It," below. This split is fixed
and not something you choose.

### How the Search Runs

The first stage is a coordinate search: it moves one free tier's angle at
a time, scored under a fixed canonical light pose (not necessarily the
light pose the viewport currently shows — drag the light and these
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
rather than improving, and **Polish** is checked, a second, deterministic
simplex pass takes over and moves every free tier's angle at once,
following exactly that kind of ridge. The polish pass never discards a
genuine improvement from the first stage — it only replaces the result if
it actually finds something better — and it never touches a pinned tier
either, same as the coordinate search.

### Several Starting Points

A coordinate search walks downhill from where it starts, so it can settle in
a good-but-not-best arrangement. With **Starts** above 1 the search first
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
with **Starts** at 1 the search is exactly the single search, as before. The
web app always runs a single start.

### How Fast Is It

Every candidate evaluated during the search itself is scored at a single,
canonical camera pose (table-up) — about 2 ms on a small design. The
report you see before and after the run, by contrast, is always scored at
full fidelity: the same 4-axis, 181-point tilt sweep the Tilt Performance
dialog uses (724 sample points total, all tilts to ±90°), which takes over a second on its
own. The Tilt Average Range preference (Chapter 17) does not change it: Optimize always
rates all tilts to ±90°. On a small 12-tier fixture an evaluation takes about 7 ms, so a
200-evaluation budget finishes in roughly a second and a half, plus the two
full-fidelity report evaluations bracketing it. With the default budget of
800, and the evaluations of several starts running side by side, a default
run takes a few seconds on that fixture. On a large, heavily
meet-derived design (over a
hundred tiers), each evaluation re-solves the whole schedule and can cost
several seconds, so a 200-evaluation budget can take minutes — 200
evaluations at roughly 6 seconds each is on the order of twenty minutes on
the app's own large reference fixture; with the default budget, lower
**Budget** or **Starts** for such a design. There is no cheap incremental
resolve to fall back on once tiers are genuinely free; every evaluation
pays for a real solve.

Each candidate you ask for adds one more full-fidelity scoring (about 1.3
seconds), once, at the end of the run. The **Estimated time** line under
the run fields adds all of this up: the budget, the size of the design, the
candidates and the two bracketing scorings. It starts as a rough guess and
is replaced by the speed of your last run on the same design.

Optimize runs off the main thread with real progress and a real Cancel —
unlike Deep Solve's Cancel, this one really does stop the search close to
mid-run (within about one evaluation's latency), and a cancelled run still
shows the best partial result found up to that point, clearly marked as
partial. While it runs, the status line names whichever phase is actually
underway: "scoring the starting point at full fidelity" before the search
proper begins, "screening starting points" while a several-start run chooses
its starts, "N of ~M evaluations" during the coordinate search (with "start
K of S, best X" in front when there are several starts),
"(polish) N of ~M evaluations" during the polish pass, and "scoring the
result at full fidelity" at the very end. The traced picture holds still while the run
lasts, so the search has the processor: its status pill reads "Paused while Optimize
runs", and the render goes on when the run ends. The Angle Sweep holds the render
the same way ("Paused while the Angle Sweep runs").

### Why Optimize Can Be Disabled Outright, and What "Nothing Free to Move" Means

Unlike Deep Solve, which stays clickable with a caveat, Optimize's button
is genuinely disabled the moment there is nothing for it to do: with zero
free tiers, a run would move nothing and use zero evaluations. Hovering
the disabled button explains why, in these words (the app's own
`optimize_hint`, roughly quoted):

> Every tier is currently pinned as a scale reference -- a freshly
> imported design starts this way, and that is correct, not broken.
> Optimize has nothing free to move until you adopt at least one tier's
> real meet constraint (the tier list's Adopt action) or author one by
> hand.

This is the same situation "Why Every Imported Tier Starts Pinned" (above)
describes: nothing is wrong with the design, it simply has not had any
tier Adopted yet. There are two ways out. Adopt at least one tier, or tick
**Vary Anchored Tiers** on the Optimize tab to let the search turn the
pinned tiers about their girdle edges instead; with that box ticked the
button is available, and its hint says how many tiers it will turn. (For an
imported design the box starts ticked.) Once at least one tier can move, the
button explains what it *will* do — the number of tiers it can move, the
per-evaluation cost estimate above, and that it runs off the UI thread and
can be cancelled.

If a run starts and no tier turns out to be free, the status line says
"Nothing could be changed with these settings" and suggests checking **Only
Selected Tiers** and the angle ranges, rather than reporting an empty
result.

### Reading the Candidates

![The Optimize tab after a run, with the best candidate picked.](../../../../assets/optimizer_2.png)

When a run finishes, the status line says what it found, and the
**Candidates** list shows the results ranked best first. The first row,
**Start**, is the design you started with, so you always have something to
compare against. Each candidate row shows:

- **#** — the rank, 1 for the best.
- **Score** — the blended score of the four weights, from 0 (worst) to 100
  (best). Higher is better.
- **Wind.**, **Bril.**, **Ext.** — windowing, tilt brilliance and extinction
  as percentages.
- **Yield** — the share of the rough that is thrown away.
- **Tone** — the face-up lightness `L*` of the light the stone returns, with a
  dot in its predicted color. 100 is colorless.
- **Tiers** — how many tiers the candidate changes. A tier that follows a
  relation counts when it moves along.

A figure is **green** when it beats the starting design's and **red** when it
is worse, so a trade-off (better windowing for a little less brilliance, say)
is visible at a glance instead of being hidden in one number. The candidates
are kept apart on purpose: each differs from the others by at least half a
degree on some tier, so a later row is not just the first one with a tier
nudged slightly.

Click a row to pick it. The picked candidate's before and after figures
(each of the three objective components, the yield and the combined score)
appear under the list, followed by a "Tiers This Would Change" table that
names each tier with its from and to angles. Picking a row also turns on
**Preview**, which shows that candidate in the main editor renderer
without touching the real design; clicking **Start**, or unticking
**Preview**, goes back to the live design. **Compare...** shows the
before/after comparison in the main viewport (Chapter 14), with the Optimize
controls still beside it. Close returns to the renderer; Discard Preview also
turns the candidate preview off. Neither action applies the candidate.

The candidate list is **one Tab stop**. With it focused, **Up** and **Down** move
through **Start** and the candidates, and the row you land on is picked and
previewed exactly as if you had clicked it. A colored frame shows the row the
keyboard is on, and a screen reader announces each row as "Starting stone" or
"Candidate 2" with its score.

If nothing could be improved, the status line says so plainly ("No better
arrangement found ... nothing was changed"), the list shows only the **Start**
row, and there is nothing to apply. With **Keep the Design's Look** on, the line
reads "No better design keeps this look" instead, with the number of
evaluations, and says to turn the switch off to let Optimize reshape the
design; no meets were relaxed. When it does find something, the line ends
"The best changes 3 tiers and keeps the design's look." A run that was
cancelled still lists the best candidates found up to that point, and the
status line says the result is partial.

**The look badge.** A run with the switch off judges every candidate against
the same limits and marks it with a small badge in its row. **Look kept** means
every facet keeps its share within a fifth and the rows keep their order.
**Look changed** means something moved further; hover the badge for the
largest changes, at most three, the worst first:

- a tier whose share changed, for example "Girdle Main: share +46 %";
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

- **Contrast** — the face's Contrast (Chapter 2, "How the Face-Up Figures Are Measured").
- **Viewer's reflection (center)** — the share of the center that mirrors the viewer. Lower is better.
- **Static area (center)** — the share of the center that looks the same in every pose of a small rock. Lower is better.
- **Light mix (center)** — how many different directions the center returns light from, 0 (one) to 100 (even). Higher is better.

Under the rows a line reads "Pattern rows are rated table up and rocked under the grading tray." They are measured after you pick a candidate, a moment later than the other figures and off the main thread, once for the starting design and once for each candidate you pick. The row's own change is read as "same" inside a small band. A design whose material is a custom one from your library gets no pattern rows. The tilt rows of the result do not change: they stay the mean over every tilt to ±90°.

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

Applying clears the list, because it described the design as it was before.
Run Optimize again if you want a fresh search from the new design.

After Apply, treat the design as any other edit: click **Solve** again to
confirm it still closes, and check the manufacturability warnings.

Retarget's own Optimize stage (Chapter 6) runs this exact same search, seeded
from a material-shifted starting point, so everything above about staging,
free tiers, and the two-stage search applies there too.

## Tune: Improving a Design by Hand

At the top of the Optimize tab two pills read **Search | Tune**. **Search** is
everything above: the automatic search. **Tune** is its hand-driven partner. It
takes the tiers one at a time, in the order an experienced cutter would work, and
keeps the figures in front of you while you move each angle. Nothing is searched
for you; every change is yours, and every change is a normal, undoable edit.

The top of the Tune view shows the same **Baseline** label and **Set as Baseline**
button as the strip under the tabs (Chapter 5), so you can see what the figures are
measured against and set a new starting point where you work. Watch the strip under
the tabs while you tune: it shows the change of every figure, in gray when the
change is within the noise threshold.

<!-- figure: optimizer_tune -->

**Tiers (Tuning Order).** The list holds every tier with an angle, in the order a
cutter usually works: the pavilion main first, then the crown main, then the other
crown tiers, then the other pavilion tiers, then the girdle tiers. Each row shows the
tier's code and name, its angle, and, when it differs from the Baseline, the change
("40.75 -> 41.25"). A tick marks a tier you have accepted this session. A tier whose
angle follows another one (a relation such as P2 = P1 - 2) and a girdle tier are listed
grayed with a note and cannot be picked; change the tier they follow instead. In the
Advanced interface **Up** and **Dn** on a row change the tuning order; the order is
kept for the session.

**The selected tier.** Click a tier. The panel names it ("PAVILION MAIN (P1) 41.25°")
and offers, under **Angle (Degrees)**:

- **-0.5**, **-0.1**, **+0.1**, **+0.5** nudge the angle (negative is flatter,
  positive is steeper) and the angle box takes a typed value. Each is one undo step.
- The **strip** under the tabs updates a moment after the design is solved again.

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
threshold (the plateau, Chapter 14): anywhere in the shaded stretch is as good as
the star. Move the pointer over the chart to read an angle off; a **click sets that
angle on the tier**, as one undo step. The chart carries **Out of Date** when another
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

**Simple and Advanced.** The Simple interface shows the tier list, the nudges, the
angle box, the Baseline label with Set as Baseline, and Accept, Revert This Tier and
Next Tier. The mini sweep, Figure, Jump to Best, Pair With and the order buttons are
Advanced. If the order was changed or the chart shows a figure other than Brilliance
while you are in Simple, the tab says "Some advanced settings are in use. Switch to
Advanced to see them."

A sensible hand-tuning session: set the Baseline (it is set for you when the design
opens), start with the pavilion main, read the chart for the plateau, move the angle to
the middle of it, **Accept**, and go to the next tier. If the star moved after you
changed another tier, redraw it. Use Pair With when two tiers seem to fight. The chart
and the strip use the same scoring as Optimize and the Angle Sweep, under the Grading
tray lighting, so their numbers agree.

## Putting It Together

A typical improvement workflow after loading a catalog design:

1. **Load** the design (Chapter 3) — everything starts pinned.
2. **Adopt** the tiers you want the solver (and Optimize) to be free to
   move — typically the ones you actually intend to refine. Use **Adopt
   All** or **Adopt Sel.** if you want several at once.
3. **Solve** to confirm it still closes with those tiers meet-derived.
4. Optionally run **Deep Solve** to check the result still matches the
   catalog's printed proportions, and **Pin** any tier it corrects.
5. Run **Optimize** with the Objective that reflects what you care about
   most.
6. Compare the candidates with the **Start** row, then **Apply** the one
   that looks like a real improvement.
7. **Solve** once more and re-check manufacturability warnings before
   exporting.

## Next Steps

Chapter 31 covers Design Paths, which tries the changes that Optimize cannot make. Continue to Chapter 9 for rendering and export, Chapter 11 for saving and
file formats, or Chapter 14 for the Baseline, Compare to Baseline and the
tilt-curve persistence rule.
