# 32. How the Figures Are Measured

## What You Will Do

- See which card shows which figures.
- Learn what each figure counts and how to check one by hand.
- Read the tilt chart.

This chapter says which card shows what, what is traced, what each number counts and
how to check one by hand. The card's **?** button opens the short version of it, a
popover beside the card with a side view of the zones: Green 0° to 45°, Red 45° to 75°
and Blue 75° to 90° above the plane across your line of sight, Dark below it. Escape or
**Close** shuts it, and **Open in the Manual** in that popover brings you here.

**Which card says what.** There are two cards, and you see one of them at a time. The
card on the picture of a library design describes *this view in this light*: all six
rows follow the camera, the lighting and the head shadow of the Lighting tab, and the
line under its title names them. It reads **FACE-UP** looking straight down onto the
table and **THIS VIEW** when the camera is tilted. The card of the design open in the
editor describes *the stone itself*: table-up under the Grading tray with a head shadow
of 16°, whatever the picture shows. In the Simple interface it reads **FACE-UP**; in
the Advanced interface **VS BASELINE** while it compares with a Baseline, otherwise **FIGURES**.
Expect the two to differ, except when the picture is table-up under the Grading tray
with a head shadow of 16°: then they show the same numbers.

**The rays.** The program looks along one line of sight through a grid of 48 by 48
spots laid over the stone's whole outline, so the ends of an oval or a marquise count
like its middle. A round stone has about 1,770 spots on it. One ray enters at each
spot, at 589 nm (the sodium d-line). At every polished facet the ray splits by the
Fresnel equations into the light that leaves and the light that is reflected, and the
program keeps track of how the light is polarized on the way, because that changes the
next split. A birefringent stone splits the light into two rays, and both are followed.
Both parts of every split are followed until less than a thousandth of the spot's
light is left. On a concave tier, light that leaves the stone and meets it again is
followed on. What is not followed is shown as Unresolved. The figures describe the cut
as a clear stone: body color and inclusions are not part of them.

**Where the light goes.** This block shows where the light on the face ends up, in six
parts, under the Grading tray and the Contrast view:

- **Brilliance**: light that went through the stone and comes from a lit direction your
  head does not hide.
- **Glare**: light the first surface reflects to you.
- **Head shadow**: light that would reach you if your head were not in the way.
- **Leak**: light that goes through the stone and out of the pavilion.
- **Dark sky**: light that leaves through the crown toward the dark half of the room.
  The reflection off a pavilion facet you see directly, at a steep tilt, counts here
  too: a setting covers that side of the stone, so it is dark.
- **Unresolved**: light that is not followed further.

**Brilliance + Glare + Head shadow + Leak + Dark sky + Unresolved = 100 %.** 100 %
means every spot returns light from a direction as bright as white paper. Dark sky and
Unresolved are listed from 0.1 %. The head shadow of the figures is the one in the
picture: at 16° it is fully dark within 14° of your line of sight and gone by 18°. The
tray is not rated: light that leaves through the pavilion counts as Leak whatever lies
under the stone, so a stone has the same figures on white paper and on black velvet.
Glare is counted in full, whatever the Surface Glare control shows in the picture.

**Under another lighting.** Under a studio rig or an HDR map the card compares each
spot with a sheet of white paper lying where the tray is, in the same light. A facet
that mirrors a lamp is brighter than paper, so Brilliance can pass 100 %. A lamp
smaller than the small motions of a hand, such as the sun, is read through a cone of
3°, so the figure does not jump when the view moves by a fraction of a degree. In such
a light the block **Where the light goes** is the line *Brilliance + Glare =
Brightness* with its three numbers instead of the six parts.

**What the face looks like.** Each spot of the face falls into one of three classes,
in this order:

- **Window:** at least half of the spot's light leaks through the pavilion. The spot is
  see-through.
- **Lit:** the light that comes *through the stone* makes the spot at least as bright
  as middle gray (18 % of white). The reflection off the surface does not count here,
  so a facet that only mirrors the room is not called lit.
- **Extinct:** darker than middle gray and no window.

**Windowing + Extinction + Lit = 100 %.** Windowing and Extinction are rows of the
card. The Extinction row's tooltip names the share of the face that is dark because of
your own shadow.

**Brilliance by distance.** A row of five figures for the same view: *No head*,
10° (a head about 50 cm away), 16° (about 30 cm), 23° (about 20 cm) and
30° (about 15 cm). The nearer you look, the more of the room your head hides. A
design whose figure drops sharply from left to right takes its light from where your
head is. The cell of the angle the card is scored with is marked. The row is missing
where the lighting's picture has no head shadow. The popover shows the block in both
interfaces; the cards show it in the Advanced interface.

**Zones (ASET-style).** The block under the bars says, for the whole face, which part
of the sky the light comes from. The zones are the ones the lighting **Contrast View
(ASET-Style)** paints, measured by the elevation of the direction in which light
leaves the stone, above the plane across your line of sight:

| Zone | Elevation of the exit direction | Reads as |
|---|---|---|
| **Green** | 0° to 45° | light from low in the sky |
| **Red** | 45° to 75° | light from higher up |
| **Blue** | 75° to 90° | light from where your own head is: the shadow you cast |
| **Dark** | through the pavilion, from below that plane, or not followed to an exit | **Leak** plus *Lost* |

The zone of a spot is the zone of its strongest light path, so a share is a percentage
of the spots on the stone, which is an area share of the face. There is no weighting by
brightness. The sky ranges are the published sharp ones. This program blends the zone
edges so that a path near 45° or 75° counts partly in both zones; the blend runs from
43.4° to 46.6° around 45° and from 71.1° to 80.4° around 75°. That smoothing is the
program's own. **Dark** is the **Leak** (the part that corresponds to ASET's leakage)
plus *Lost* (a spot whose light is not followed to an exit). *Lost is not an ASET
zone*. Only the light that went into the stone counts: the glare from the first
surface, which the Contrast view draws, is not in the shares. Leak in the zones is
counted by the strongest path and can differ a little from Windowing, which counts
spots where at least half the light leaks.

The shares do not depend on the lighting. Under any rig they are the same numbers, and
the zones stay with you when the camera tilts away from face-up, as in the Contrast
view. Face-up they are exactly the viewer's frame. The figures card of the editor's design,
Compare and the Angle Sweep all measure face-up.

**Contrast.** One number from 0 to 100. It is *Pleochroma's own measure, not an AGS or
GIA figure*: neither organization publishes a numeric formula. They describe the
quality in words, as the relative size, arrangement and contrast of bright and dark
areas seen face-up (Moses, Reinitz, Johnson, King, Shigley, *A foundation for grading
the overall cut quality of round brilliant-cut diamonds*, Gems & Gemology, Fall 2004,
40(3), 202-228), and Contrast is one way to put a number to the "pattern" wording of
that paper. It is measured in the light the card names, on the scale of the 48 by 48
grid:

- For each spot take its *lightness* (CIE L*, 0 for black and 1 for white) of the
  light your eye gets from it, glare included.
- Take every pair of spots that are *left-right or up-down neighbors* on the grid and
  both on the stone.
- *Contrast = 100 x the mean difference in lightness over those pairs*, at most 100.
  With no pair it is 0.

Three faces on that grid give a feel for the number: one half black and one half white
reads about 1; a checkerboard of black and white patches eight spots wide reads about
11; a checkerboard of single spots reads 100.

How to read it: a *high* value means a finely broken-up pattern, many small patches
of light and dark side by side. It is not a better grade, and it does not mean AGS
Ideal, which asks for contrast distributed evenly. In the comparisons (figures card,
Compare, Angle Sweep) a *higher* Contrast is counted as better, and a change of no more
than *5 points* reads as "about the same". The grid is fixed, so Contrast can move a
few points when the stone is turned a little under it, or when a facet edge slides
across a spot. It moves the most on a frosted stone, whose figures are a reproducible
random estimate.

**Fire and Scintillation.** **Fire** is the light that comes back able to show a
spectral color under a small lamp, in percent of the light on the face, so it lies
between 0 and Brilliance. It reads every path that goes through the stone, comes back
to a lit direction your head does not hide and carries at least 5 % of its spot's
light. The angle between the directions of that path at 420 nm and at 620 nm decides how
much of its light counts: nothing up to 0.38°, all of it from 1.22°, and in between in
proportion.

**Scintillation** is how much a spot of the face changes between bright and dark when
the stone rocks by 3°. The stone is rocked by 3° to four sides of the view on the
card; under the Grading tray the light stays with you, under a studio rig it stays in
the room. For each spot the difference in lightness between the brightest and the
darkest of the five views is taken, and Scintillation is the mean of those differences,
in percent of the step from black to white.

**The constants of the model.**

| Constant | Value |
|---|---|
| Spots across the grid | 48 by 48 |
| A path is followed until less than this share of the spot's light is left | 0.1 % |
| Segments of one path inside the stone, at most | 128 |
| Head shadow of the rated figures | 16° |
| Fully dark within | 14° |
| Gone by | 18° |
| A window from this share of leaking light | 50 % |
| Dark below this share of white | 18 % |
| Rock for Scintillation | 3° |

**Checking a figure by hand.** Take a flat plate: a table, a bottom facet parallel to
it and upright walls, in a colorless material of refractive index 1.54 (quartz), seen
table-up under the Grading tray. A surface seen head-on reflects
((1.54 - 1) / (1.54 + 1))² = 4.5 % of the light, and that is its Glare. The light
that goes in and comes back out through the table after reflections between the two
faces is 4.1 %, and the remaining 91.4 % leaves through the bottom. All of the
returned light goes straight up, where your head is. So *No head* under Brilliance by
distance reads 4.1 %, while at 16° Brilliance and Glare are 0, Head shadow is 8.6 %,
Leak is 91.4 % and Windowing is 100 %.

**Where the figures show.**

- The card on the picture of a library design: all six rows in both interfaces; the
  blocks **Where the light goes** and **Zones (ASET-style)** (a stacked bar and a legend
  of four cells, Red, Green, Blue and Dark, each with its share as a bare number, and
  the Leak and Lost split of Dark in the line "Dark = Leak ... % + Lost ... %") only in
  the **Advanced** interface. The Zones block's note reads "% of the face".
- The card of the design open in the editor: the same figures, and in the Advanced
  interface their change since the Baseline and the block **Where the light goes** (no
  zones block, to keep the card short).
- The *figures card* of the editor's design, **Compare** and the **Angle Sweep**
  (Chapters 5, 14 and 21).
- The command line: `pleochroma-cli metrics` prints Contrast and the six zone figures
  in the "Optics, table up" group, and the flag `--aset-grid` adds the 48 by 48 grid of
  lightness values that Contrast is computed from (`.` marks a spot off the stone), with
  the line *Contrast = 100 x mean |difference| over the ... pairs = ...*. The grid is in
  the text report only, so a cutter can recompute the figure with a spreadsheet.

**Copying.** Click a card (its accessible name is "Copy the Figures"). From the card
on the picture the clipboard gets "Optical Metrics:", then what the figures were scored
under (for example *Scored under the grading tray, head shadow 16°*, with *, shown as
{material}* where the card's caption has it), then one line for each measured figure:
Brilliance, Fire, Scintillation, Windowing, Extinction and Contrast (for example
"Contrast: 27.3"). A figure that is not measured gets no line. The line *Light:
Brilliance ... % · Glare ... % · Head shadow ... % · Leak ... % · Dark sky ... %*
follows; in a light that does not split into these shares it reads "Light: Brilliance
... % + Glare ... % = Brightness ... %". Either form ends with "· Unresolved ... %"
when that share rounds to 0.1 or more. Then, once the zones are measured, "Zones
(ASET-style): Red 44.0% · Green 19.0% · Blue 16.1% · Dark 20.9% (Leak 9.0%, Lost
11.9%)", and last the three lines of the CENTER card while it shows; those are rated
table up under the grading tray.

The card of the editor's design gives *Scored under the grading tray, head shadow 16°*,
one line with name and value for each of the five figures and for Contrast, and the
"Light:" line. A view with no light copies nothing, and neither does a card that has no
measurement.

ASET is a registered trademark of the Gemological Institute of America, Inc. (GIA). Pleochroma is not affiliated with or endorsed by GIA or the American Gem Society.

## Why Another Program Shows Another Number

Light-return figures of different programs are comparable only when at least four things
agree: whether the surface glare is counted, how large the viewer's head is taken to be,
where the light comes from, and whether a tilted stone takes its dark surroundings with
it. How the face is sampled counts too.

**Glare.** Pleochroma's Brilliance leaves the glare out and shows it beside, as Glare.
Add the two for a brightness that includes it.

**The head.** The row **Brilliance by distance** gives the figure for no head and for
head shadows of 10°, 16°, 23° and 30°. A design can read 90 % with no head and 25 % at
16°: both are true, and the drop says that the design takes its light from where your
head is.

**The light.** Table-up, the Grading tray is the evenly lit dome that analysis lighting
models use. A studio rig or an HDR map lights the same stone differently and gives
different figures.

**Tilt.** A tilt curve also depends on what moves: the stone in your hand, or you around
the stone. Pleochroma's tilt curves rock the stone in your hand under a light that stays
with you, and the picture under the Grading tray shows the same motion. In the Advanced
interface **Compare Motions** adds the curves for walking around a stone that keeps its light, and
**Compare Skies** adds the brightness under an evenly lit and under a fading dome with a
hard-edged head of 10°.

**Sampling.** Pleochroma traces one ray at each spot of a 48 by 48 grid over the stone's
whole outline, along one line of sight, at 589 nm, and follows both parts of every split
until less than a thousandth of the spot's light is left. Another grid, other eye
directions, another wavelength or a limit on the number of reflections gives other
figures for the same stone.

## When the Figures Are Measured Again

Each set of figures is measured again at its own moment:

| Figures | Measured again |
|---|---|
| The card on the picture of a library design | After a change of the camera, the lighting, the head shadow, the material, the refractive index, the facets or their finishes: about a tenth of a second after the last change, and about every half second while the changes keep coming. |
| The *figures card* of the editor's design | After every solve, and after a change of the material, the refractive index, the girdle width or the frosting: about a third of a second after the result of the solve or after the change. |
| The tilt dialog | When it opens, and after a change to the facets while it is open. |
| The tilt curves stored for the library | When you compute them. |

**The card on the picture.** The tray and the backdrop are not rated, so changing them
measures nothing again. Turning a table-up view about your line of sight under a studio
light measures nothing again either.

**The figures card of the editor's design.** While Optimize, Deep Solve, an Angle
Sweep or Design Paths is running, the measurement waits for it. The figures are dimmed
while they belong to an earlier state of the design: a change that has no solve, or a
measurement that is still running.

**The tilt dialog.** When the curves on screen do not describe the stone, the badge
**Stale: Design Changed** appears with a **Recompute** button.

**The library.** Stored tilt curves that are missing or out of date are not computed by
themselves. Such a design matches no tilt-performance filter, and the filter panel says
how many designs are left out. In the Advanced interface it also offers **Compute Missing
Tilt Curves**; in the Simple interface it says to switch to Advanced.

**Previews and library materials.** While you preview the design in another material, the
card of the editor keeps describing the design in its own material; the Previewing badge
names the material of the picture. Choosing another material for the design itself ends
the preview, and a message says "The view follows the design's material again." When you
pick another material for a design of the library on the Stone tab, the card on the
picture describes the stone in that material, and the line under its title ends with the
material's name, as in *, shown as Ruby*. The pick changes only the view, not the design
in the library.

## Reading the Tilt Chart

Click **Tilt Chart** (Advanced interface; on the picture's toolbar or on the command bar) to open the **Tilt Performance** dialog. This
answers a real cutting question: how does the stone's performance hold up
as it tips away from being viewed straight-on?

![The Tilt Performance dialog with the brilliance curves of a spinel design.](../../../../assets/tilt_performance.png)

The sweep covers −90° to +90° of tilt away from "table-up" (looking
straight down through the table), in 1° steps, for the material currently
selected. A caption reminds you that between the 181 measured points, the
curve and any hover readout are straight-line interpolated, not
freshly ray-traced. The graph always draws the full range, all tilts to ±90°; the
Tilt Average Range preference (Chapter 17) does not change it.

**The three curves:**

- **Brilliance % (Light Returned)** — the light that comes back through the stone
  to your eye at that tilt.
- **Windowing % (See-Through Area)** — the percentage of the face that is
  see-through: most of its light leaves through the pavilion, the classic
  *fish-eye* look.
- **Extinction % (Dark Area)** — the percentage of the face that reads dark and
  is not a window.

The curves are scored under the Grading tray with a head shadow of 16°, with the
stone rocked under a light that stays with you. Your lighting does not change
them. Contrast and the zone shares have no tilt curve.

Choose a **Tilt Axis** — 0° (length), 45°, 90° (width), or 135° — to see
the sweep along one particular compass direction around the stone, or turn
on **All** to overlay all four at once. Three badges report the face-up
(0° tilt) values for whichever axis is selected: Face-Up Brilliance,
Face-Up Windowing and Face-Up Extinction. A fourth badge, **Tilt to Window ‹angle›°**, is the smallest tilt at which a tenth of the face is see-through;
it reads "No window to 90°" when there is none.

In the Advanced interface four switches under the curve pills add more curves,
all off at first:

- **Head Shadow %** adds the light your head hides at each tilt. Where this
  curve is high, the stone mirrors your head.
- **Compare Motions** (Advanced interface) adds dashed curves of Brilliance, Windowing and Extinction
  for a stone that keeps its light while you walk around it, as a set stone in an
  evenly lit room does.
- **Compare Skies** (Advanced interface) adds Brilliance with no head and the Brightness (Brilliance
  plus Glare) under an evenly lit and under a fading dome, both with a
  hard-edged head of 10°. They are for comparing with curves from elsewhere.
- **Table Only** adds, for every curve that has one, a dotted twin over the table
  facet alone, with gaps where the table is not seen.

Only the Brilliance, Windowing and Extinction curves feed scores, filters and the
verdict.

On the 16-thread Linux reference system, one full sweep across the four axes
took about 29.5 seconds. While it computes the curves the dialog shows an
explicit *Sweeping...* message rather than a silent spinner, and the result
is kept so reopening the dialog on the same inputs doesn't repeat the wait.

The sweep follows the stone's frosting: facets a design cuts frosted (Chapter 4,
"Frosting a Tier") scatter light, so a frosted design's curves differ from the
ones with every facet polished.

*Hovering the chart* snaps to the nearest whole degree and shows a small
floating card with a live mini-render of the stone at exactly that tilt
and axis, plus the interpolated value of each visible curve at that point.

**The curves always belong to the stone as it is loaded.** Opening the
dialog sweeps the current design, material and light, and a change to the
facets while it is open starts a new sweep by itself. When the curves on
screen no longer describe the stone, a **Stale: Design Changed** badge
appears with a **Recompute** button that sweeps it again.

**Copy Measured Tilt Data** copies the current sweep to the clipboard as CSV.
A complete sweep holds 724 values, four axes from −90° to +90° in 1° steps.
The table-up view lies on all four axes and is measured once, so 721 views are
measured. The button is available once the sweep of the current
stone has finished: while a sweep runs or the curves are stale, it stays off,
so the clipboard never gets figures of another stone. The table labels the
angle convention and azimuth. Its columns are Tilt from table-up (°), Axis
azimuth (°), Brilliance (%), Windowing (%) and Extinction (%), then Glare, Head
Shadow, Leak, Dark Sky, Unresolved, Brilliance No Head, the three Walk-Around
curves, the two Brightness dome curves and the table facet's own curves, whatever
switches are on. An empty cell means the table is not seen at that tilt. If current measurements are unavailable, the
clipboard stays unchanged.

## Next Steps

Continue to Chapter 5, "The Overall Verdict", to see what the program makes of these figures, or to Chapter 14 to compare two designs.
