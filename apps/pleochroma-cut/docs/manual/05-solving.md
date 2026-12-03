# 5. Solving

## What You Will Do

This chapter explains what Solve actually does, what each status message
means, and how to fix the failures you will actually run into.

## What Solve Does

Click **Solve** (or press **F5**) to run a full, live meet-point solve: the
app works out the mast (solved depth) of every tier from its stated
constraints, and builds the resulting solid to check that it is a real,
closed stone. This can take real time — from under half a second on a
small design to several seconds on a large one (over a hundred tiers).
Every other edit in the app (a tier edit, Remove, Apply Preform, Undo, Redo)
intentionally skips this and just marks the design **stale** instead.

Above 16 tiers, Solve runs in the background rather than freezing the
editor: the same button relabels to **Abandon Solve** (click it to stop
waiting) and the status strip's activity chip ticks forward with elapsed
time, e.g.:

> Solving... (103 tiers) -- 2.3s elapsed

You can keep editing other parts of the design while this runs. If you make
an edit that changes the design before the background solve finishes, its
result is discarded rather than applied over your newer edit — the strip
already shows the correct "not solved" state for what you just changed, and
you can Solve again once you're ready. At 16 tiers or fewer, Solve completes
immediately.

While stale, the status strip reads:

> Not solved -- click Solve to compute masts and validate this design.

and the tier list's MAST/SOLVE columns show placeholders rather than
numbers that might no longer be true.

## Auto-Solve: Skipping the Click on Small and Medium Designs

The **Auto-Solve** menu (the chevron on the right of the Solve split button; its items read Auto-Solve Off / 150 ms / 300 ms /
1 s / 3 s) lets small and medium designs skip the manual Solve click
entirely. Its hover hint explains it in one sentence. After any edit, if this design's *last measured*
solve took less
than the selected budget, a fresh solve is scheduled automatically — after
a short pause (so a burst of keystrokes only triggers one solve, not one
per keystroke) — and the tier list, status strip, and viewport update on
their own once it completes, exactly as if you had clicked Solve.

- **Off** disables this entirely: edits only mark the design stale.
- Any other setting is a *ceiling*, not a guarantee: it is judged against
  THIS design's own last real solve time, which starts unmeasured on a
  fresh or freshly loaded design (auto-solve is tried optimistically until
  the first real measurement comes in) and updates after every solve,
  background or manual.
- Once a design's own solves exceed the selected budget, auto-solve
  switches itself off for that design and says so in the strip:

  > Auto-solve off for this design: last solve took 5.9s.

  Solve still works normally by hand; only the automatic trigger stops.

This setting is remembered across sessions.

## Reading the Status Strip After Solve

One **status strip** runs the width of the Design place: always a single colored
dot plus one line, and a **Details** link at the right that opens every current
message in full. The solver's own state always leads there — see "The
Status Strip's Priority Order" below — so a running or failed solve can
never end up hidden behind something less important.

| Message | Meaning | What to do |
|---|---|---|
| `Closed solid · volume X.XXXX (model units³)` | Success. A finite, watertight stone. The volume figure (in the app's internal model units, cubed) is shown alongside, followed by the stone's proportions (L/W, H/W and so on). | Nothing — proceed to check the Cutting Instructions, run Deep Solve/Optimize, or export. |
| `Crown has no anchor: set one of its tiers to Center Point, or give one a depth or a girdle thickness.` and `Pavilion has no anchor: set one of its tiers to Center Point, or give one a depth or a girdle thickness.` (one such sentence per missing block, e.g. two sentences if both crown and pavilion are missing one) | The crown or the pavilion has no anchor tier at all (Chapter 3). | Set one of that block's tiers to **Center Point** (it needs no number), or give one a depth or a girdle thickness: an **Exact Scale Value**, a **Cut to Depth**, a **Girdle** or a **Table** target. Then Solve again. The **Add Anchor** button the tier table shows on that block's own rows opens the form on Exact Scale Value (Chapter 3). |
| `Girdle has no anchor: add a tier with an exact scale value.` | The girdle has no anchor tier at all (Chapter 3). | Add at least one tier of kind **Exact Scale Value** to the girdle, then Solve again — or use the **Add Anchor** button the tier table shows on the girdle's rows (Chapter 3). |
| `crown and pavilion are both cut to a center point -- give one tier a girdle thickness, so the two halves have a distance` | Both blocks are placed by Center Point and no tier states a girdle thickness, so the two halves have no distance of their own. | Give one tier a girdle thickness (millimeters, or percent of the stone's width), then Solve again. |
| `tier N cannot be cut to a center point: that takes a crown or pavilion tier with an angle between 0 and 90 degrees` | Center Point is set on a girdle tier, a table or a culet (an angle of 0 or 90 degrees). | Pick another Meets choice for that tier. |
| `Degenerate: only N distinct vertex(es), volume <value> (model units³) -- check tier 5 (Girdle), tier 8.` | The facets you have described do bound a region, but it isn't a valid solid — too few real corners, or a volume that comes out zero, negative, or not a finite number. The trailing "check ..." clause, when the app can tell, names the tier(s) most likely responsible. | Check the named tier(s) first; otherwise, two or more facets meeting somewhere they shouldn't, or a wrong angle/constraint, is the usual cause. |
| `Unbounded: tier 3 (P1) never close the solid.` (one tier, or several by name, separated by commas) | One or more facet planes never actually meet enough others to close the stone off in some direction — geometrically, the shape "leaks" to infinity along that plane. In practice this should be rare once every block has an anchor. | Check the named tier(s) — a missing meet partner, or an angle so shallow/steep it fails to intersect its neighbours, is the usual cause. |

A message naming a missing anchor, or reading "Degenerate..." or
"Unbounded..." is shown as a problem (styled in red); "Closed solid" is
shown as success (green).

### The Status Strip's Priority Order

Only one message shows in the strip at a time, in this order — a running
solve or a real problem always wins, so you can never mistake a stale or
broken design for a current, working one just because nothing else
happened to be flagged:

1. **Solving...**, while a background solve is in progress. The activity
   chip shows it (with the elapsed seconds), so the message slot itself
   stays empty rather than repeating it.
2. A real validation problem: a missing anchor, Degenerate, or Unbounded —
   this also covers the plain "Not solved -- click Solve..." staleness
   marker below.
3. Manufacturability warnings, once there is at least one and nothing
   above applies.
4. A rough-fit warning (the design no longer fits its own preform), once
   there is one and nothing above applies.
5. **Closed solid**, once the design genuinely solves and nothing above
   applies.
6. Deep Solve's own in-progress or verdict message (Chapter 8).
7. The catalog material-suggestion banner (Chapter 6), last of all.

Click **Details** at the right of the strip to see every one of these — the
validation message, Deep Solve's status, every manufacturability warning
in full, the rough-fit note, and the material suggestion — at once, rather
than only the single highest-priority line. Nothing the strip has no room
to show is ever unreachable, only one click away.

Everything on the strip can be reached with Tab and pressed with Space or Enter,
and a screen reader hears each piece by name: the solver state, the verdict
badge, the message, Details, and the buttons inside the Details list. Pointing at the
solver state says in a sentence what it means. The **?** at the right end of the
strip opens this section. The Simple interface (Chapter 17) leaves out the
solve-duration figure, and the **Pin** column of Deep Solve's results in the Details
list; the Advanced interface shows both.

## How the Solver Chooses a Corner

Solve works out each tier's depth from what the tier says about itself, in
the order the stone is cut:

1. **A picked corner**, when the tier has one and it still exists: the tier's
   plane goes through the point where the three picked facets meet.
2. **Named Facet(s)**: the plane goes to a corner where the named facets
   meet. When they meet in several corners, the **shallowest** wins.
3. **Unspecified Vertex**: the facet is cut in past the point where it first
   touches the stone and stops at the first corner it reaches after that.
4. **Center Point**: the facets of the tier are cut until they meet in one
   point on the stone's axis. When another tier of the block states a depth,
   the tier follows from its meets; otherwise the program places the block,
   and where it places it changes nothing about the stone (Chapter 4).
5. **Exact Scale Value** and the targets (Chapter 4) are numbers you gave, so
   nothing is chosen.

A design with no picked corner solves exactly as it did before picking
existed, and its file is unchanged. The solver does not check whether a
picked corner is still on the stone when the tier is cut: a corner is often
cut away again by tiers that come later, and only the cutting order knows.
That check happens after the solve and shows as **corner cut away** on the
tier's Meet Point row. When the solver cannot use a pick, the tier's Solved
detail ends with the reason: "picked corner not usable: a picked facet does
not exist", "the picked facets do not meet in one point" or "the picked point
is out of range".

## Manufacturability Warnings

Alongside the status strip, Solve also refreshes a list of
manufacturability warnings — practical cutting problems the geometry check
above does not catch. Every message is prefixed `tier N (name): ...`
(N is the tier's position in the schedule). There are exactly five checks;
the first two only run once the design is a closed solid, the other three
always run:

| Check | Fires when | Exact message |
|---|---|---|
| Vanishing facet | The facet's plane never reaches the solid's surface: usually a later tier's cut removed it entirely, so it contributed nothing to the final shape. | `tier N (name): X/Y facet(s) do not reach the stone's surface` |
| Undersized facet | The surviving facet is smaller than a square about 1% of the stone's width across. The figure is the side of the square that has the facet's area. | `tier N (name): facet is only the size of a square X.XX% of the stone's width across, below the Y.YY% minimum` |
| Index off the gear | The tier's authored index does not land on a real gear tooth. | `tier N (name): index X does not land on a gear tooth; nearest achievable is Y (+Z.ZZZZ deg azimuth error)` |
| Meets a later tier | A **Named Facet(s)** reference points at a tier that is not cut until later in the schedule (or at itself). | `tier N (name): meets tier M (target name), which is not cut until later in the schedule` |
| Meet name not export-safe | A **Named Facet(s)** target's own name contains characters (spaces, commas, semicolons, leading/trailing punctuation) that would not survive a plain `.asc` export/re-import round trip. | `tier N (name): meet target name(s) "..." would not survive a plain .asc export/re-import -- rename without spaces, commas or semicolons, and without leading/trailing punctuation` |

These warnings are informational — they do not block Solve or export — but
they flag rows worth revisiting before you cut the stone for real. Each
warning also badges its own tier's row with a small ⚠ glyph in the tier
table (Chapter 3), so you do not have to open Details to see which rows are
affected. Like the status strip, they go stale (cleared, not left showing
an outdated result) the instant you make another edit, and only reappear
after the next Solve.

## The "This Cut Away" Notice

When an edit makes facets disappear, a small amber notice appears at the top
of the Solid viewport, under the toolbar, as soon as the new solve lands:

> This cut away P2: all 8 of its facets.

The wording follows what happened:

| Notice | When |
|---|---|
| `This cut away P2.` | One tier that has a single facet lost it. |
| `This cut away P2: all 8 of its facets.` | One tier lost every facet. |
| `This cut away 2 of the 8 facets of P2.` | One tier lost some of its facets. |
| `This cut away P2, P3 and P4.` | Two or three tiers were affected. |
| `This cut away P2, P3 and 3 more tiers.` | More than three. |

A tier with no name reads `tier N`. The notice has **Select P2**, which
selects the tier in the tier list, **Undo**, which takes back the edit that
cut it away (Ctrl+Z does the same), and a cross that dismisses it. It also
goes away on the next edit and while the "Not Solved" banner shows. It
appears once at the end of a handle drag, not on every step of the drag, and
a design you have just opened or switched to starts with no notice. The
manufacturability warning "do not reach the stone's surface" (above)
describes the same facets after the fact; the notice tells you at the moment
it happens.

## The Overall Verdict

Right beside the solver state at the left of the status strip sits one small
badge with one word: **Good**, **Check** or **Problem**. It sums up the whole
design, so you do not have to read the strip, the manufacturability list, the
proportion chips and the tier table to learn whether the stone is sound.
Hover over it for the verdict as a plain sentence ("Looks good: closes, no
warnings." or "Check 3 things."); click it, or Tab to it and press Enter, for
the list of reasons behind the word. Esc closes the list, and so does its close
button. The list has its own **?**, which opens this section. A screen reader
reads the badge as "Overall Verdict: Good" (or Check, or Problem) followed by the
same sentence, and each reason in the list as "Problem:", "Check:" or "Good:"
followed by the sentence, with a **Show** and a **Fix** button that say which
reason they belong to.

![The Diagram view of a solved design with the same crown tier selected.](../../../../assets/cad_solved_diagram.png)

| Word | Meaning |
|---|---|
| **Good** | The design solves and closes, nothing in the manufacturability list applies, no facet lets light out of the bottom and no proportion is outside its usual range. |
| **Check** | The stone can be cut, but something deserves a look: a manufacturability warning, a facet below the critical angle, a missing table, a proportion outside the usual range, a tier with no meet point, a girdle that is not level, or an optical figure past its first threshold. |
| **Problem** | The design does not solve or the facets do not close into a stone, or an optical figure is far past its threshold. Fix these before cutting. |

The badge is recomputed whenever a solve lands (the button, the automatic
solve, or a finished preview update), never on its own and never with a
solve of its own. After any edit it stays visible but dimmed, and its Fix
buttons wait, until the next solve brings the new verdict.

### The Reasons, Show and Fix

Every reason is one plain sentence, worst first. **Show** selects the tier
the sentence is about, exactly as clicking its row would. **Fix** is offered
only where a safe tool exists:

| Reason | Fix | What it does |
|---|---|---|
| An index position sits between gear teeth. | **Snap to teeth** | Rounds each such position to the nearest tooth (positions that become the same tooth merge). |
| Facets of a tier do not reach the stone's surface. | **Remove** | After a confirmation: removes only those facets from the tier, or the whole tier when all of them are gone. It first checks that the finished stone is unchanged. |
| A tier meets a tier that is cut later. | **Move later** | Moves the tier to just after the last tier it meets, so the schedule is cut in a workable order. |
| A pavilion facet is below the critical angle (windowing). | **Steepen** | Turns the facet about its girdle corners to the critical angle plus 2 degrees, so the girdle outline stays where it is. It is checked with the same gate Retarget uses and refused when the result would not be a valid stone. |
| The crown has no table. | **Add a table** | Adds a flat top at 0 degrees, using the quick-add height when that keeps every crown facet, otherwise the nearest height that does. |
| Tiers have no meet point: when they are cut, there is no corner on the stone to cut them to. | **Snap to Meets** | After a confirmation, moves the depth of each listed tier onto the nearest corner of the stone cut so far, when that corner is within 2 % of the stone's size (0.2 mm on a 10 mm stone). Offered when at least one listed tier is that close. The anchors never move, and no angle or index changes. It can cut small tiers away; the dialog names them before you confirm. |

A Fix is **one undo step**: a single Ctrl+Z puts everything back, and a
toast says what changed. Each fix is planned on a copy of the design first
and refused, with a plain sentence and no change, when it cannot be made
safely: for example a pavilion angle driven by a relation, an angle the
material would need beyond 89.5 degrees, or a result that no longer solves.
While a guide or tutorial step has locked the tier table (Chapters 7 and 22)
the Fix buttons are dimmed and say so in their tooltips. Other reasons (an unsafe meet name, a
concave-tool finding, a proportion outside its range, a crown facet that may
leak, a girdle that is not level) have no Fix: change the design yourself,
then look at the verdict again.

### Meet Points and a Level Girdle

Two Checks are about cutting the stone rather than about how it looks.

**No meet point.** The cutting sheet tells the cutter, row by row, which
corner of the stone to cut each tier to (Chapter 11, "Meet Points on the
Sheet"). That corner has to be on the stone already when the tier is cut.
When a tier's facets reach no corner of the stone cut so far, the cutter has
nothing to stop at, and the verdict says so, for example:

> 3 tiers have no meet point: P2 (0.12 mm off), P3 (0.26 mm off) and T (0.83 mm off). A cutter has to set their depth by measurement.

The figure in brackets is how far the tier's facets pass from the nearest
corner. A design without a girdle diameter gives it as a share of the
stone's size instead: "(1.2 % of the stone's size off)". On the sheet
those rows give only their depth ("Cut to depth ..."). This is common after Optimize,
which sets each depth for the best optics and not for a corner. **Snap to
Meets** works the new depths out first, then asks, in a dialog headed "Move
Depths to Meet Points?" with a **Move** button:

> Move the depth of 3 tiers to the nearest meet point? This changes the design; check the optics afterwards.

It moves only tiers set by an explicit depth, in cutting order, and only as
far as 2 % of the stone's size. A tier farther from any corner keeps its
depth, and stays in the list. The command-line tool's `snap-meets` command
does the same with a limit you choose (Chapter 11).

The nearest corner is not always the one the designer meant. On Pentalume
the only corner near P2 when it is cut is the culet, so the snap takes P2
down to the culet, and the new depths then cut every facet of the small
tiers P3 and C3 away. The snap still goes ahead, because the stone itself
holds: it is refused only when the stone would no longer solve or close,
would lose its girdle or get a much thinner one, or would put the table or
culet on the wrong side of the girdle. The dialog names the tiers it would
cut away before you press **Move** ("It cuts away P3 (all 10 facets) and C3
(all 10 facets)."), the message afterwards names them again, and the
verdict then lists them with its **Remove** fix. One Ctrl+Z puts the design
back as it was.

**A picked corner that no longer exists.** A tier whose Meet Point was picked
in the Solid view (Chapter 13, "Picking a Meet Point") can lose its corner:
one of the three tiers is removed, a facet of the corner is no longer there,
or the three facets no longer meet in one point. The tier is then solved by
its named facets again, and the verdict adds one sentence for it to the same
Check as the missing meet points:

> P3: its picked corner no longer exists, so it meets the shallowest point of P1, P2 and G1.

The Meet Point row of the tier form says the same, with the reason
(Chapter 4). The verdict offers no Fix for it: **Show** selects the tier, and
**Undo** or **Pick Again** restores a corner. A pick whose corner is cut away
by an earlier tier is reported as a tier with no meet point, as above.

**Girdle not level.** A level girdle is a band of the same thickness all
the way round: every pavilion facet meets it at one height and every crown
facet at another. The check reads the girdle line: the corners between the
girdle facets and the ends of the level edges. The small scallop where two
break facets meet in the middle of a girdle facet makes the girdle a little
thicker there, as on every brilliant, and does not count. The girdle is not
level when facets cut into the girdle line and thin it, as the tiny P3 and
C3 facets of Pentalume do at the corners of its clipped pentagon: the
girdle comes out thinner in some places than in others, and a setting does
not sit evenly on it. The verdict gives the range and names the tiers that
do it:

> The girdle is not level: it is 0.26 to 0.40 mm thick. P3 and C3 cut into it.

A design without a girdle diameter gives the thickness as a share of the
stone's width. There is no Fix: move the named tiers' depth or angle until
they stop at the girdle line, or keep the design as it is if the setting
will hide the difference.

### The Pattern Note

Besides Problems and Checks the list can carry a **note**: a reason that says something about the stone and is not something to fix. A note has a cyan dot (the color of information; never the green of Good), it never changes the badge, and a design with only notes is still **Good**. The pattern note comes from Design Paths (Chapter 31). When the app has looked at the pattern of the design, and finds the viewer's reflection in the center, a one-note or static center, a coarse center or weak sparkle, the list adds one note with the sentence of the most severe of them, for example "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down." Its button **Explore Paths** opens the Paths view. It changes nothing in the design.

- **When it appears.** The pattern is not part of the quick figures behind the verdict. The note shows only after a look at the design (**Look at This Design** in the Paths view, or any Paths run) for the current state of the design, and it goes away when the design changes. Nothing looks at the pattern in the background, and no solve starts one.
- **At most one note**, in the Simple and in the Advanced interface. While a guided lesson locks the Advanced tools, the note shows without its button.
- **The headline.** For a design that is Good, the sentence under the badge adds one sentence: "Looks good: closes, no warnings, little windowing. One note about the pattern." Beside a real Check the headline is the Check's ("Check 1 thing."), because a note is not a thing to check.
- **Dots.** The crystal-axis note (Chapter 25) has the same cyan dot, so two notes in one list look alike.

### Where the Thresholds Come From

The structural reasons follow the manufacturability checks above and the
tier table's windowing badge. The three optical figures come from the same
fast table-up measurement the Retarget dialog's table uses, in the design's
material under the viewport's lighting, and are only measured when the stone
closes and the design names a material:

| Figure | Check | Problem |
|---|---|---|
| Windowing (light straight out of the bottom) | above 15 % | above 30 % |
| Extinction (light lost inside) | above 40 % | above 60 % |
| Brilliance (light back to the eye, table up) | below 25 % | below 10 % |

The windowing thresholds are the ones to trust most. The extinction and
brilliance thresholds are loose starting points, not measured limits: they
are meant to flag a stone that is plainly poor, not to rank good ones.
### What the Figures Ignore

The optical figures (the Windowing, Extinction and Brilliance above, and the readouts over the viewport) describe a clear stone with perfectly polished facets. They do not count the Inclusions of Chapter 27, the Surface Finish and Abraded Edges of Chapter 26 or the Play-of-Color of Chapter 28. When one of these is on, the tooltip of the metrics readout, the list of reasons behind this badge and the header of the Compare window (Chapter 14) add one line, for example "Figures ignore Inclusions and Surface Finish.", naming only what is switched on. The line never changes the badge, a word or a number: it says that the picture shows something the numbers do not. Optimize, the angle sweeps, Tune, Baseline, Trials and the tilt curves are blind to these effects in the same way.

## Abandon Solve

While a solve is running in the background, the Solve button itself reads
**Abandon Solve** and stays enabled; there is no second button beside it.
Clicking it stops the solver mid-run, within a few milliseconds, rather than
only discarding the eventual answer. Deep Solve and Optimize stop the same way
(Chapter 8). The status strip goes back to
**Stale** immediately, on the same click, and the status strip's
activity list (the small chips showing whatever is currently running)
drops the entry right away too.

The label is "Abandon" because a meet-point solve is all-or-nothing: it has no
partial result to keep. Cancel Deep Solve and Cancel Optimize keep a
best-so-far, but all three buttons stop their worker immediately.

## Activity Strip and Cancelling

Every operation in this app that takes more than about a fifth of a second
appears as a small chip in the status strip, next to the message
described above — not just Solve. Deep Solve, Optimize, Retarget's own
Optimize search, computing the Tilt Performance curves, exporting a tilt
video, and the live path-traced view all register here while they run, so
you can always see at a glance what the app is doing, for how long, and
whether it has real progress to report.

Each chip shows:

- The operation's label and how many seconds it has been running.
- A thin progress bar when the operation can actually measure a completion
  fraction (Optimize's evaluation count, a tilt video's frames rendered) —
  most solves cannot report a fraction at all (a meet-point solve is
  all-or-nothing until it finishes), so those chips instead show a small
  pulsing dot: "running," with no promise of how much longer.
- A **✕** cancel button, where the operation actually has something real to
  stop. Clicking it is exactly the same as clicking that operation's own
  dedicated Cancel/Abandon button — from the strip, from the Deep Solve/
  Optimize panel, or from the Retarget/Tilt Performance dialog, cancelling
  stops the same real worker either way.

A camera drag or orbit in the live 3D view never gets its own chip — only a
genuine full-quality trace does, and only once accumulation has actually
begun; the chip disappears the moment that trace converges.

## The Status Strip's Small State Label

Separately from the one-line message described above, the status strip
also carries a small colored state word of its own: **Stale**,
**Solving**, **Failed**, or **Solved**. This is a coarser signal than the
message text — for instance, every validation failure (missing anchor,
Degenerate, Unbounded) shows the same **Failed** state label even though
the message itself names the specific problem — so read the message for
the actual cause and treat the state label only as an at-a-glance summary.

## Why Solve Does Not Run on Every Keystroke

If every edit triggered an immediate solve, a multi-second solve on a large
design would freeze the editor after every single tier edit. The app never
does that: a solve only ever runs in response to the explicit Solve button,
or auto-solve's own debounced, budget-gated trigger above — and either way,
it runs in the background rather than blocking the UI once the design is
large enough for that to matter. Until a fresh solve completes, the app
keeps the last *solved* geometry visible in the viewport and tier list
rather than showing something silently out of date — so what you see is
always either a real, trustworthy solve, or clearly marked as not current
("Not solved..." or "Solving...").

## The Baseline Strip: Your Figures and What Changed

Under the Inspector's tabs sits a strip headed **vs Baseline**. It shows the
design's figures as they are now, each with its signed change since the
**Baseline**: the copy of the design that every later change is read against.

```
vs Baseline   Baseline: opened 4 min ago
Bril. 21.0 % +1.8   Wind. 58.0 % -3.0   Ext. 19.0 % +0.3   Fire 4.1 +0.2   Yield 38.0 % -0.6
```

- **The Baseline** is set automatically when a design opens, and again after an
  Optimize or a Retarget has been applied (so hand work starts from the result).
  The label says which and how long ago: "Baseline: opened 4 min ago", "Baseline:
  after Optimize 2 min ago". Press **Set as Baseline** to keep the design as it is
  now. Before any Baseline exists the label reads "No Baseline yet". The Baseline
  lives only in this session (Chapter 14).
- **The figures** are Brilliance, Windowing, Extinction, Fire, Scintillation, Contrast, Yield
  and Problem Facets, the number of facets that vanish or come out very small. **Contrast** (0 to 100) is Pleochroma's
  own measure of how finely the viewer's shadow is broken up across the face; a higher
  one counts as better. Chapter 2 ("How the Face-Up Figures Are Measured") defines it, and
  the zone shares behind it. The strip shows Contrast but not the zone shares. They are measured **face-up** (looking
  straight down at the table) and scored under the **Grading tray** lighting, the same
  way Optimize, Retarget and the Angle Sweep score, so the strip agrees with them
  whatever lighting the viewport shows. Hover a figure for the Baseline and current
  values.
- **The colors.** A change is **green** when it is better by more than the figure's
  noise threshold, **red** when it is worse by more than that, and **gray** when it is
  within the threshold, which the hover note calls "within the noise threshold, about
  the same". The thresholds are the ones listed in Chapter 14: 2 points for
  Brilliance, Windowing and Extinction, 3 for Scintillation, 4 for Contrast, 5 % (at least half an
  index point) for Fire. **Most small nudges therefore show gray; that is intended**,
  because a figure that moves less than the measurement itself can resolve is not a
  real change. A problem facet that appears or disappears is always reported. The status
  strip's "manufacturability warnings" count is a different number: it counts every
  finding of the manufacturability check, and adds the number of problem facets in
  brackets once the design is solved.
- **Out of Date.** The figures use the masts the last Solve produced. If the design
  is not solved (auto-solve is off, or the design is over its budget), the strip dims
  its figures and shows **Out of Date: Press Solve** until the next Solve.
- **Measure Tilt** (Advanced interface) measures the tilt averages of the Baseline
  and of the design now, over all four axes. It takes a few seconds and can be
  stopped; the tilt rows then join the strip, under the caption "Tilt average to ±90°".
  The range is the **Tilt Average Range** preference (Chapter 17), all tilts to ±90°
  unless you narrow it. A change applies at once to the rows on screen without
  measuring again. Optimize and Angle Sweep always rate all tilts to ±90°.
- **Compare...** (Advanced interface) opens the tier-by-tier comparison with the
  Baseline (Chapter 14). **Keep as Trial** puts the design into the Trials list
  (Chapter 18).

**This is not the number on the picture's figures card.** The figures on the card at
the left of the picture describe *this view under this light*: they follow the camera
pose and the lighting you chose, and they change when you turn the stone or change
the light. The strip describes the *stone itself*, face-up under a fixed lighting,
so that two designs can be compared fairly. Expect the two Brilliance numbers to
differ; neither is wrong.

<!-- figure: baseline_strip -->

## Next Steps

Continue to Chapter 6 if you need to adapt a design for a different
material's refractive index, or Chapter 7 for a full worked example of
building a design from nothing.
