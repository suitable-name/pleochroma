# 21. Angle Sweeps

## What You Will Do

This chapter covers the **Angle Sweep**: a way to try one tier's angle over a
range, one angle after another, and read how the stone's figures change. Use it when
you wonder what 40.5° does to this pavilion compared with 41.5°, and would
rather see the whole row of answers at once than type each angle, solve and look.

A sweep gives you three things from the same run: a table with a row for every
angle, a chart of the figures against the angle, and the same rows as CSV text
for a spreadsheet. When you find an angle you like, one button makes it the tier's real
angle.

A sweep never changes your design while it runs. Every angle is tried on a private
copy of the design. Only the button **Use This Angle** (see below) edits the design,
and it is one undo step.

## Opening the Dialog

Open a design in the editor. Then press Ctrl+K, type `sweep` and run
**Angle Sweep...** (Chapter 19); this works in both interfaces. In the Advanced interface
the dialog is also in the menu: **Edit > Angle Sweep...**. The Simple interface leaves
the menu item out (Chapter 17, "Simple and Advanced"). Both are grayed out while no
design is open, and while the guided walkthrough
(**Help > Guide: New Design Walkthrough**) has the advanced tools locked.

The dialog is a window of its own over the main one. Esc closes it; while a sweep
is running, Esc stops the sweep first. A click beside the dialog closes it only while it shows no results.

## Choosing the Tier, the Range, and the Step

The top of the dialog is the form.

- **Tier.** The list holds every tier whose angle you can vary, written as the tier
  table writes it: the row number, the name and the angle, for example
  `6. Pavilion Main (41.00°)`. The dialog opens on the tier selected in the tier
  table when that tier can be swept, otherwise on the first one in the list. A tier
  with an old-style name (`1`, `A`) is listed under its standard code (`P1`, `C1`),
  as the tier table shows it.
- **From**, **To** and **Step**, all in degrees. When you choose a tier they start at five
  degrees either side of its angle in steps of half a degree, the flatter end in
  **From** (`36` and `46` for a pavilion tier at 41°). Each field takes
  arithmetic, as the angle fields of the tier form do: `41.5 - 3` is 38.5. The two
  ends can be given in either order.

Some tiers are not in the list:

- The table and the culet are flat, and a girdle tier is vertical. They
  have no slant to sweep.
- A tier whose angle follows a relation (Chapter 34) is not free, so it cannot be
  swept. A line under the form names the tiers that were left out for that reason.
  Sweep a tier it reads instead: the tiers that follow it move with it on every
  angle of the sweep, exactly as they do when you edit it by hand.

Angles are plain positive numbers, here as everywhere in the editor. The tier decides
which side of the girdle they are on, so a pavilion tier is swept from `36` to `46`
and a crown tier from `30` to `40` in the same way. A minus sign typed in front of an
end is ignored (`-40` means `40`). A range has to stay between 0.1° and 89.9° from
flat. The rows come flattest first.

A sweep tries at most 200 angles. The design's own angle is always among them, even
when it falls between two steps of your grid, so the table always has the design as it
is to compare against; it is marked **Current**.

The line under the fields says what the sweep will do, or what is wrong with the form
and how to put it right. For example, "21 angles from 36.00 to 46.00 degrees. This
takes about 10 seconds." The time is a rough guess from the size of the design and the
number of processor cores; it is a guide, not a promise.

### Averaging the Tilt Performance

The check box **Also Average the Tilt Performance (Slower)** adds three more figures to
every angle: the brilliance, windowing and extinction of the Tilt Performance graph
(Chapter 32), averaged over all four tilt axes and all tilts to ±90°. It is a plain
mean, in which every tilt counts the same; the score of Optimize counts views near
face-up more (Chapter 8). They answer a
different question from the quick figures: how the stone behaves as it is tilted, not
only straight down on the table. The Tilt Average Range preference (Chapter 17) does not
change them: the sweep always rates all tilts to ±90°. They cost a full tilt
sweep, 721 views, for every angle. A single full sweep took about 29.5 seconds
on the 16-thread Linux reference system. A row traced on one thread takes longer,
so a long Angle Sweep takes much longer with this on, and the time estimate says so.

## Running a Sweep

Press **Run Sweep**. The dialog shows a progress bar and "3 of 21 angles done". The
program keeps working while the sweep runs, and a sweep uses all the processor cores
but one, so the rest of the program may feel slower until it is over.

**Cancel** (the same button while a sweep runs) stops it. The rows already finished
stay in the table, and the chart is drawn from them. Closing the dialog also stops a
running sweep, and then the rows are dropped.

Each angle is solved and checked on its own. An angle at which the design cannot be
cut, for example because a facet vanishes, a relation cannot be kept, or the solver
finds no closed stone, still gets its row. The row is marked **Not valid**, its
figures are dashes, and the **Notes** column says why.

## Reading the Table

![The Angle Sweep dialog after a sweep: the table, the chart and the Use This Angle button.](../../../../assets/angle_sweep.png)

Each row is one angle. The columns are:

- **Angle**, in degrees, and **Status**: **Current** for the design's own angle, **Not
  valid** for an angle that gives no stone, and empty for the others.
- **Brilliance %**, **Windowing %** and **Extinction %**, scored looking straight down
  on the table and measured as the card of the editor's design measures them, in the
  material and under the Grading tray, the light every optimization rates with
  (whatever lighting the picture shows). Brilliance is the light that comes back through
  the stone to your eye, Windowing the part of the face that is see-through, and
  Extinction the part of the face that reads dark (Chapter 32). Higher brilliance is
  better; lower windowing and lower extinction are better.
- **Fire %** and **Scint. %** (scintillation). More of either is more
  sparkle, but neither is "better" in a fixed sense, so they are marked like
  brilliance, as the highest.
- **Yield %**, the finished stone's volume as a share of the rough's volume. It is
  shown only when the design's rough has a volume.
- **Tilt brill. %**, **Tilt wind. %** and **Tilt ext. %**, only when you asked for the
  tilt averages.
- **Contrast**, 0 to 100: how strongly neighboring spots differ in lightness, scored
  face-up like the other figures. It is Pleochroma's own measure, not an
  AGS or GIA figure, and a higher value counts as better in the table (best is bold
  and green), though a high value means a finely broken-up pattern and not a better
  grade. The column appears only when the rows measured it. Chapter 32
  defines it.
- **Notes**: remarks in plain words. They give the reason a row is not valid, and they
  warn about an angle that works but changes something: for example, that the girdle
  band is gone at that angle, or that some facets vanish or come out very small.

In every column the best figure is bold and green. Windowing and extinction are
best when lowest, the rest when highest. Figures that agree to the two decimals shown
are marked together, and when every row agrees nothing is marked. Only valid rows are
compared.

Click a row to select it. The chart marks it, and **Use This Angle** (below) names it.

## Reading the Chart

The chart draws one line per figure over the swept angles, the flattest angle at the left
and the steepest at the right. Because the figures have different sizes, each line is
scaled to its own lowest and highest value: the top of a line is that figure's highest
value in this sweep and its bottom the lowest, so two lines can only be compared by
their shapes, not by their heights. Read the legend under the chart ("Brilliance 77.10
to 79.60 %") for the real numbers behind the top and the bottom of each line. A gap in
a line is an angle that is not valid.

- The buttons above the chart, one per figure, switch its line on and off; **Contrast**
  has its own button and a dashed line in a neutral light gray (the dashes keep it apart
  from Yield's solid light line, and from Fire's purple, also for readers who do not see
  colors well; the button of Contrast shows two dashes). The chart
  starts with brilliance, windowing and extinction.
- A thin vertical line and the word **current** mark the design's own angle.
- Move the pointer over the chart and the sentence under it follows the nearest angle:
  its figures for the lines on the chart, and why it is not valid when it is not.
- Click the chart to select the row nearest the pointer. The table scrolls to it.

## Using an Angle

Select a valid row other than the current one. The button at the bottom then names the
angle: "Use ‹angle›°", for example *Use 42.00°*. Press it and the tier takes that angle, on the same
side of the girdle as before. It is one
undo step (Chapter 4): Ctrl+Z puts the old angle back. Tiers that follow a relation
to the tier follow in the same step. The toast says what was set.

As after any change of an angle, the solved values in the tier table are out of date
until the design is solved again (Chapter 5); the Solid view solves it in the
background.

The dialog stays open, with the **Current** mark moved to the angle you used, so you can
try another row. Every row stays true: each is the design with only that tier's angle
changed.

After another change to the design (for example an Undo from the menu) a line above the
results says so and **Use This Angle** is off, because the rows describe the design from
before that change. Undo back to that design makes them usable again; or run the sweep
again. The tier table follows every change; opening another design closes the dialog. The
button is also dim for the current angle, for a row that is not valid, and while a sweep
runs.

## Two Tiers: Crown Against Pavilion

Two tiers often depend on each other: the best pavilion angle for one crown angle is
not the best for another. The dialog's **One Tier | Two Tiers** pills, at its top,
switch to a mode that sweeps two tiers together and draws the answer as a map.
Everything in this chapter above is **One Tier**; the rest of this section is **Two
Tiers**.

![The Angle Sweep dialog in Two Tiers mode after a sweep, with the map of angle pairs.](../../../../assets/angle_sweep_two_tiers.png)

**The form.** It has two rows, one for each tier, each with its own range:

- **Across Tier**: the tier whose angles run along the map from left to
  right, with its **From**, **To** and **Step** in degrees.
- **Down Tier**: the tier whose angles run down the map from top to bottom,
  with its own **From**, **To** and **Step**. It must be a different tier from the
  across tier.

The two lists hold the same tiers as in One Tier mode, and the same rules apply:
angles are positive numbers from flat, a tier that follows a relation cannot be swept,
and one tier cannot drive the other. The dialog opens with the tier selected in the
tier table across, and with a tier on the other side of the girdle down (for a round
brilliant, the main pavilion against the main crown), each at two degrees either side of
its angle in steps of half a degree. The design's own pair is always one of the cells.
The line under the form says how many angle pairs the grid has and how long it takes.

A grid holds at most 900 angle pairs (30 by 30). Over that, the line says so and
**Run** stays off; widen the step or narrow a range. Try **Refine Around This** (below)
to look closely at a small area.

**Tilt averages.** The same check box as in One Tier mode, **Also Average the Tilt
Performance (Slower)**, adds the tilt figures for every pair, again over all
tilts to ±90°. Each pair costs a full tilt sweep of 721 views. A single full
sweep took about 29.5 seconds on the 16-thread Linux reference system. A pair
traced on one thread takes longer. Above 100 pairs the form asks once whether to
run it, naming the estimated time, with **Run Anyway** and **Cancel**.

**The map.** Press **Run**. A progress bar shows how many pairs are done; **Cancel**
stops the sweep and keeps the finished ones. When the sweep has ended, the map shows one
colored cell per angle pair. The across tier's angles run from left to right and the down
tier's from top to bottom, flattest first; the names of the two tiers stand under the map
and at its left.

- The **Figure** list chooses which figure the map shows: Brilliance, Windowing,
  Extinction, Fire, Scintillation, Yield, Contrast and the tilt figures when you asked for them.
  Bright cells are the best values of that figure, whichever way is better for it
  (low for Windowing and Extinction, high for the rest). The color scale at the right of
  the map gives the real values at the dark and the bright end.
- A ring marks the design's own pair and a star the best pair.
- A pair that gives no stone is hatched. Hover it to see why (for example "The girdle
  band is gone at this pair of angles.").
- **Outline the Best Cells** draws a contour around the pairs that are as good as the
  best one, within the noise threshold of the figure (the thresholds of Chapter 14).
  This is the plateau: every pair inside it is as good as the star as far as the
  measurement can tell, so choose among them for other reasons, such as a pair that is
  easier to cut or has a larger yield.

**Reading a pair.** Move the pointer over the map, or click a pair to select it. The
readout under the map names the two angles (*Selected: Crown Main 35.00°, Pavilion Main
41.00°*) with the figures of that pair and their change from the design's own pair,
colored as on the figures card (green better, red worse, gray within the noise
threshold; Chapter 5), and any notes. With the keyboard, press Tab until the map has the outline;
the arrow keys then choose the neighboring pair and Enter uses it.

**Use These Angles** makes the selected pair the angles of both tiers, as one
change: one Ctrl+Z puts both back. Tiers that follow a relation follow. After
another change to the design a line above the results says so, and this button and
**Refine Around This** are off until you undo back to that design or run the sweep again.
The button is dim too for the design's own pair and for a pair that gives no stone. Like
Use This Angle, it adds a trial to the History tab's Trials view (Chapter 18).

**Refine Around This** sweeps a finer grid around the selected pair at once, with about
the same number of pairs. The form shows the new ranges.

**CSV.** **Copy CSV** and **Save CSV...** write one line per angle pair: the two
angles, the figures and the notes.

The Tune view of the Optimize tab (Chapter 8) opens this mode already filled in for
two tiers with **Pair With...**.

## CSV

**Copy CSV** puts the table on the clipboard, and **Save CSV...** asks for a file and
writes it. The file name starts as the design's title, the tier and "angle sweep". Both
buttons are dim until a sweep has rows.

The first line holds the column names: `tier`, `angle_deg`, `current`, `valid`, then
one column per figure (`brilliance_pct`, `windowing_pct`, `extinction_pct`,
`fire_index`, `scintillation_pct`, `yield_pct`, and the three `tilt_` columns when you
asked for them), then `problem_facets` (how many facets vanish or come out very small
at that angle) and `notes`, and after the notes `contrast` and the six zone columns
`aset_red_pct`, `aset_green_pct`, `aset_blue_pct`, `aset_dark_pct`, `aset_leak_pct` and
`aset_lost_pct` (the Zones (ASET-style) shares of Chapter 32; they are in the CSV only,
not in the table). The last column, `figure_model`, is the number of the method the
figures were calculated with: compare two files only when it is the same in both. The
columns after `notes` come last so that a spreadsheet or script that reads the earlier
columns by position keeps working. Numbers are written with a point and four decimals,
the angle as a plain positive number, and an angle that is not valid has empty figure
cells. A spreadsheet opens it directly; if yours expects a decimal comma, import it as
comma-separated text with a point as the decimal mark.

## Limitations

- **One Tier** mode varies one tier at a time; **Two Tiers** varies two together, up to
  900 angle pairs. More than two tiers at once is not offered: sweep a pair, use its
  best angles, then sweep another pair.
- The figures are the quick table-up score, under the Grading tray. A design that
  wins here can still lose in the full render; confirm a choice with the Tilt
  Performance graph (Chapter 32), or tick the tilt option.
- The tools of concave tiers (Chapter 16) are part of the figures: a design with
  them is scored on the stone with its tools cut out, as the Compare window does. The
  tier you sweep is always a flat one.
- The rows are not saved with the design and are gone when the dialog closes. Save the
  CSV if you want them later.
- A sweep tries at most 200 angles, and a tier that follows a relation, a table, a culet
  and a girdle tier cannot be swept.
- A very small design may finish in seconds, and a large design with tier targets
  (Chapter 8) may take much longer than the guess in the form says. Cancel stops it.
