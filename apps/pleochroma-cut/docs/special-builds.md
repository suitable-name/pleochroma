# Features of Special Builds

The standard desktop build provides none of these controls. The Cargo feature
`adaptive-sampling` enables Adaptive Sampling, and the Cargo feature
`physical-color` enables the Physics Color editor. The path cache requires the
branching estimator. The desktop app uses exit collection through
`default_estimator()` in `src/gui/render/output_defaults/accelerators.rs`. In
`pleochroma-cli`, `--path-cache` selects the branching estimator.

## Adaptive Sampling

Adaptive Sampling stops refining regions of a path-traced picture when they reach
the noise level selected with the export controls in
[`adaptive_sampling.slint`](../ui/components/export_dialog/adaptive_sampling.slint).

Build it with `cargo build -p pleochroma-cut --features adaptive-sampling`. The
command line and the worker have the same feature: `-p pleochroma-cli
--features adaptive-sampling` and `-p pleochroma-worker --features
adaptive-sampling`.

Under the sample slider of the export dialog and in the tilt video section, the
**Adaptive Sampling** check box saves time on a picture where some parts are
clean long before others. Adaptive sampling stops each part of the picture once
it is clean enough; the samples setting becomes the most any part gets. A flat
background or a calm facet stops early, while a sparkling facet keeps going up
to the full count. The dialog's hint says it in one line: "The samples setting
becomes the maximum."

With the box ticked, a **Target Noise** list appears with three choices:

- **Fine** stops a part only when it is very clean. It saves the least time.
- **Standard** is the choice for most pictures, and the one the dialog starts with.
- **Draft** stops sooner. It is quick, and a little grainier.

Some parts always get a minimum number of samples before they may stop, so a
small sample count leaves little to save. The box and the list are remembered
like the other export settings: the dialog opens with your last choice, and
**Add to Queue** saves the choice in the job.

Adaptive sampling is for the Path-Traced renderer. With Ray-Traced selected the
box is grayed out and says "Adaptive sampling is for the path tracer." With
Local + Remote or Remote Only a worker that has the feature traces a share of
every pass. A standard worker refuses it: with Local + Remote this computer
traces those parts itself, with Remote Only the export fails. A scene with an
HDR map is never shared. When the picture is done, a short message tells how
many samples were saved.

The path cache combines with adaptive sampling.

The standard build shows no box and no **Adaptive Sampling in the Viewport**
switch in Preferences. It keeps the saved choices and writes them back
unchanged. A render job that asks for adaptive sampling loads there and renders
at its own samples per pixel, with the note "Adaptive sampling off: this build
has no adaptive sampling."

On the command line `--adaptive`, `--target-noise`, `--min-spp`,
`--noise-metric` and `--gpu-convergence` are unknown flags without the feature.
With it `--compute both` and `remote` share an adaptive run with a coordinator that has the feature too.

A job also keeps the **Adaptive Sampling** choice and its **Target Noise**. Adaptive
sampling stops each part of the picture once it is clean enough; the samples setting is
the most any part gets. A job that uses it says so in its detail line, for example
`· adaptive (Standard)`, and a job without it has no such word. With **Local + Remote**
or **Remote Only** under Compute, a coordinator that has adaptive sampling takes a share
of the tiles. If the coordinator cannot take a share, **Local + Remote** renders on this
computer and says so, and **Remote Only** fails. Adaptive sampling is an optional build
feature (`adaptive-sampling`). The job file keeps its `accel.adaptive` choice and loads
and validates in every build. A standard build renders such a job at the job's own
samples per pixel, without adaptive sampling, and its progress note says "Adaptive
sampling off: this build has no adaptive sampling."

| Option | Meaning |
|---|---|
| `--adaptive` | Use adaptive sampling with the standard Target Noise: each part of the picture stops once it is clean enough, and the job's samples are the most any part gets. A job that was saved with Adaptive Sampling ticked uses it without this option. Only in a build with the `adaptive-sampling` feature; otherwise an unknown flag. |
| `--target-noise X` | Stop at a cleaner or rougher picture than the standard one. `X` is a fraction of the brightness: `0.005` is Fine, `0.01` is Standard and `0.02` is Draft. It turns adaptive sampling on. Only in a build with the `adaptive-sampling` feature; otherwise an unknown flag. |
| `--min-spp N` | The fewest samples any part gets before it may stop. It must be a multiple of 16 and not above the job's samples. It turns adaptive sampling on. Only in a build with the `adaptive-sampling` feature; otherwise an unknown flag. |
| `--noise-metric relative` or `absolute` | Measure `--target-noise` as a fraction of the brightness (`relative`, the default) or as a color difference (`absolute`, where `1` is a difference that is just visible). It turns adaptive sampling on. Only in a build with the `adaptive-sampling` feature; otherwise an unknown flag. |

On the command line adaptive sampling does not combine with `--engine ray`. With
`--compute both` or `remote`, a coordinator that has adaptive sampling takes a share of
the tiles. A standard build, without the `adaptive-sampling` feature, renders a job saved
with adaptive sampling at the job's own samples per pixel, with the note "Adaptive
sampling off: this build has no adaptive sampling." The adaptive sampling options make a
different picture than the job describes, so a tilt video run with any of them needs its
own `--out-dir`.

The tilt video section has the same check box and **Target Noise** list as the export
dialog. Every frame decides for itself where to stop, so a frame with a calm background and
a sparkling stone saves most of its time on the background. Frames that repeat an earlier
pose are copies. The box is grayed out for the Ray-Traced renderer.

**Adaptive Sampling in the Viewport** (Rendering, off by default) stops refining the
parts of the live picture that are already clean. While the stone stands still, the
picture normally gives every pixel the same number of samples until it reaches the
sample count of the Render tab. With the switch on, the viewport checks the
picture in small tiles from 32 samples on, stops the tiles whose noise is below the
Standard target (the same one the export dialog's Target Noise offers), and spends the
samples on the noisy tiles instead, so the picture cleans up sooner. The progress bar
shows the samples the still-active tiles have, and reads Complete when every tile has
stopped. It applies to the Path-Traced renderer on this computer, with a sample count
of 64 or more; a coordinator, the Ray-Traced renderer and the reduced-resolution
picture while you move the stone are not affected. Any change of the stone, the
lighting or the size starts the picture over, and switching the
setting off gives back the usual picture exactly. The standard build does not show the
switch and does not use it; it keeps the saved choice unchanged.

## Path Cache

A job also keeps the **Path Cache** choice. The path cache is a preview that reuses the
stone's light paths when a kept view is drawn again; a job that asks for it says so in
its detail line with `· path cache`. For a still picture, **Keep for Re-Renders** is
saved in the job: the cache is written to disk and a later render of the same view starts
from it. A tilt video writes its frames' caches to disk only when **Keep Path Cache for
This Video** was ticked when it was added. A job that asks for the cache without keeping
it is drawn as without it, and a note says so. Kept caches live in the cache folder that
Preferences shows.

A job also records its **estimator**, the way a stone sample is drawn. The app renders
with exit collection. A job recorded with the branching estimator is re-rendered with
exit collection under a new token, so its pictures and frames are never mixed with the
old ones. Under exit collection the path cache is off, and a job that asks for it says
"Path cache off: exit collection, the default estimator, does not use it." A tilt video
started with the branching estimator is not resumed: its folder is refused with a message
that names the change, and you use **Restart** in the Render Jobs window to render it
again.

The path cache, configured by the export controls in
[`path_cache.slint`](../ui/components/export_dialog/path_cache.slint), reuses
traced light paths to render the same view with different lighting.
A cache is made only by the part of a picture this computer renders with Full Data;
with Remote Only or Final Picture Only the export says that it is not used.

The app renders with exit collection, which does not use the path cache, so it
never shows the boxes described here. A cache choice stored in a job file is
dropped there, with the note "Path cache off: exit collection, the default
estimator, does not use it." On the command line `--path-cache` and
`--persist-cache` make that run use the branching estimator; it says "Estimator:
branching for this run (the path cache needs it)." With `--persist-cache` the
cache is made, kept and used. With `--path-cache` alone it is not kept, so the run
is traced as usual and says so.

The **Path Cache** check box is a quick preview for trying lights on a view you
keep. Every ray that enters the stone follows the same path of reflections and
refractions however the room is lit, so the app can work that path out once, keep
it, and shade the stone from it. The dialog's hint says it in one line: "A preview
for re-lighting a kept view: facet edges are approximate. Used only when the cache
is kept; uses memory and disk space." Working the paths out takes longer than
drawing the picture once without them, so the cache pays only when the same view is
drawn again. It stores the paths at a few fixed points in each pixel, so facet
edges and small glints come out a little too sharp. Use it to compare lightings,
and draw the picture you keep without it.

The cache is used only together with **Keep for Re-Renders**. With **Path Cache**
ticked and **Keep for Re-Renders** off, the picture is drawn as without the cache,
and a line under the progress bar says "Path cache: not used, because it is not
kept. A cache only pays when the same view is rendered again."

Before it starts, the app estimates how large the cache will be and tells you under
the progress bar, for example "Path cache: about 11 GB, in system RAM". When part
of the stone's light takes paths the cache does not keep, the line also says how
often a sample traces such a path again, for example "Path cache: about 1.2 GB,
31.0 % of samples traced again, in video memory". It keeps the cache in video
memory when it fits, else in system memory, and if it fits in neither, the picture
is drawn without it and the same line says why. The cache is used only where it can
be right. Otherwise it is left off, with one of these messages:

- "Path cache off: the material scatters light"
- "Path cache off: the stone has oriented inclusions"
- "Path cache off: the material has a play-of-color look"
- "Path cache off: the stone has frosted facets"
- "Path cache off: the polish has roughness"
- "Path cache off: the stone has abraded edges"
- "Path cache off: the stone has concave tiers"
- "Path cache off: the stone has color zones"
- "Path cache off: the stone shadow needs exit positions the cache does not keep."
- "Path cache off: the tray reflection needs paths the cache does not keep."

With the box ticked, **Keep for Re-Renders** writes the cache to disk when the
picture is done. Rendering the same stone again, at the same size and from the same
side, then starts from the kept cache, and you can change the lighting and the
exposure freely, as they are not part of it. Changing the design, the material, the
crystal axis, the view or the size makes a new cache. Kept caches live in the cache
folder that **Preferences** shows, which is also where you clear them. The box and
**Keep for Re-Renders** are remembered like the other export settings, and **Add to
Queue** saves them in the job.

When the cache needs more memory than is free, the part that fits is kept and the
rest of the stone is traced. A line under the progress bar says so. A later render
that has more free memory adds the missing part.

The path cache is for the Path-Traced renderer. With Ray-Traced selected the box
is grayed out and says "The path cache is for the path tracer."

The tilt video section has the **Path Cache** check box of the export dialog. For a video
it is used only together with **Keep Path Cache for This Video**, which writes the cache of
every frame to disk, so that drawing the same video again with other lighting starts from
them; the first run takes longer. With **Path Cache** ticked alone the video is drawn as
without it, and a line says so. Both boxes are grayed out for the Ray-Traced renderer.

**Speed Up Still Views With a Path Cache** (off by default) lets the live viewport reuse
the stone's light paths. Once the stone has stood still for a while, the viewport works
out the paths of the current view, keeps them in memory only, and shades the stone from
them for the rest of the refinement, so the picture cleans up sooner. Moving the stone, or
changing the design, the material or the size, drops the cache at once. It is never written
to disk, and it applies to the Path-Traced renderer. It combines with Adaptive Sampling in
the Viewport. While the app renders with exit collection (see above), which does not use
the path cache, the switch is not shown; the saved choice stays as it is.

**Path Cache Folder** shows where kept caches live, and **Open Folder** shows it in your file
manager. **Path Cache Disk Limit (GB)** is the most space kept
caches may use; it starts at 50. When the folder grows past it, the caches used longest ago
are deleted first. The number counts when you press Enter, leave the field or close the dialog; lowering it then deletes the extra caches at once.

**Clear Path Cache** deletes every kept cache. It asks first, and a line under the buttons
tells how many it cleared. Nothing is lost but the time they took to build: the next render
that needs a cache builds it again. Your designs, pictures and settings are not touched.

Kept caches lie in the folder `render_cache` beside the settings file, one folder for each
combination of stone, material, crystal axis, view and picture size. Only this program reads
them; a `.psdd` file never holds one, and deleting the folder loses no design, picture or
setting. The Preferences show the folder, limit its size (50 GB to start with; the caches
used longest ago go first) and empty it with **Clear Path Cache**.

## Physics Color

Physics Color uses the editor state in
[`physics_state.rs`](../src/gui/optics/physics_state.rs) to derive a material's
color from a host crystal and an element recipe.

**In a build without the feature** (the normal build), the Material Editor
has no **Color Mode** toggle and no Physics section: it always shows the
Fantasy swatches and **Pick...**. A material whose color comes from a physics
recipe still renders from its stored data. Open it and the editor shows a note:
"This material's color comes from a physics recipe made in another build.
Picking a color here replaces it with a fixed color; the recipe stays saved
with the material." No swatch is marked until you pick one, and the crystal
system and optical character stay locked (the recipe's host fixes them) until
you do. Open it and Save without touching the color, and nothing changes: the
stored mode and recipe are written back as they were. Pick a swatch (or load a
preset template, which brings its own color) and the material becomes a
fixed-color material; the recipe is still saved inside it, so a build with the
feature can switch back to it. Such a build also never asks whether to keep the
recipe when a file's color was changed elsewhere (it keeps the recipe and says so
in the open message) and does not show the "Color Data Updated" badge.

The **Color Mode** toggle switches between **Fantasy** and **Physics**. Both
colors are kept: switching never discards the other one. Going to Physics for
the first time solves your *current fantasy color* into the chosen host
(closest reachable); going back to Fantasy keeps the recipe, and saving while
Fantasy is active still stores the recipe, so physics -> fantasy -> save does
not delete it. A fantasy color that was still "Clear" is seeded from the
physics color on the first switch back.

A material that uses the Physics color keeps its recipe's color; **Pick...** is
for Fantasy colors.

In **Physics** mode the body color comes from absorption spectroscopy:

- **Host Crystal.** The list is the color data's own host list (corundum,
  beryl, chrysoberyl, spinel, quartz, topaz, tourmaline, zircon, garnets,
  peridot, diamond, and so on). Choosing a host fixes the crystal system and
  optical character (those combos are grayed out) and prefills refractive
  index, dispersion, birefringence and specific gravity from the host's
  built-in material. For a garnet the RI and SG are interpolated over the
  end-member mix and re-prefilled as you change it. Picking a built-in
  template in "Load Preset Template" preselects its host.
- **Data-confidence banner.** One banner per host, shown only when some of its
  coefficients are not verified measurements ("Strengths uncalibrated --
  approximate").
- **Growth Chemistry.** For a host with a charge-state model (corundum: ruby
  and sapphire) a **Growth Chemistry** section sits above the elements. The
  **Use Growth Chemistry** switch is on for a new recipe; on, the charge state
  of every dopant (Fe2+ or Fe3+, Ni2+ or Ni3+, and so on) is worked out from
  how the crystal is grown, instead of the fixed split of the five classic
  dopants (Cr, Fe, Mg, Ti, V). Off keeps that fixed split and offers only
  those five elements; switching it off drops any other element from the
  recipe, and switching it on or off is one undo step. The section has:
  - **Growth**: **Melt** (Czochralski, Verneuil) or **Flux**. The charge states
    freeze in at the growth temperature, so a flux crystal differs from a melt
    one.
  - **Atmosphere**: **Reducing**, **Neutral**, **Oxidizing** or **Strongly
    Oxidizing**. A treatment of the kind below replaces the growth conditions
    with its own.
  - **Charge States**: **From the Dopants** (the Fermi level follows from the
    dopants, the native defects of the crystal and the atmosphere) or **Fixed
    Fermi Level**, which shows a slider from 0 eV to the host's band gap in
    steps of 0.01 eV. A readout says "Fermi level 3.12 eV (the dopants alone:
    3.80 eV)". When a fixed level lies away from the one the dopants give, a
    second line says how much of which co-dopant reaches it ("Add Mg 45.2 ppm
    to reach it", in the element's own unit).
  - **The Fermi energy chart**: an energy axis from the valence band at the
    bottom to the conduction band at the top, one column per element in the
    recipe with its charge-state levels as short ticks named by the two
    species ("Ni3+/Ni2+"), a line across every column at the Fermi level, and
    under each column the main charge state and its share ("Ni3+ 92 %").
    Levels that are only estimates are dashed.
  - **The crystal check**: "Crystal: Passes", "At Risk" or "Fails", with the
    reasons as a short list (a limit that is passed, such as a dopant above its
    solubility, or a native vacancy count that is too high). A solubility is
    measured over a range of temperatures: within 200 °C of that range the
    reason says the crystal fails, farther away it only warns and names the
    range. Hover a reason to see where its limit comes from. The check judges
    whether the crystal would grow cleanly; it never blocks an edit.

  The co-dopants Mg, Be, Si and Ge appear in **+ Add** after the dopants,
  marked as co-dopants ("Mg (Magnesium, co-dopant)"). The shares of the *Strength + Fractions* view are then shares of
  the dopant atoms (ppma of all atoms), with a **Total** slider under the view
  toggle: the shares stay and the total amount moves.
- **Elements.** An element is listed by its symbol with the full name after
  it ("Cr (Chromium)"). Each recipe row has a log-scale amount slider bounded by the
  host's maximum for that item, the amount with its unit (ppm, ppma, wt% oxide,
  mole fraction), a **Lock** toggle (the solver keeps locked amounts), a
  remove button, a tier note under the label, and a **Sources** popover
  (confidence, source citations, skipped bands). The tier note reads
  **Measured** (measured spectra), **Estimated** (derived from a model or
  transferred from another host; treat the strength as approximate) or **From a
  grower's description**.
  **+ Add** lists only the items the data offer for the host; ones
  that cannot be added right now (no room in a garnet's end-member budget, a
  required or excluding chromophore, a center that only a treatment creates)
  are grayed with the reason. Garnet and olivine items are mole fractions that
  add up to at most 100 % with a colorless remainder.
- **Two views.** *Strength + Fractions* shows each item's share and one
  **Strength** slider (a multiplier on every item's absorption, so the hue
  does not change); *Absolute Amounts* shows the amounts themselves.
- **Treatments.** Only the treatments the data define for the host, and only
  when their required elements are present. With growth chemistry every
  treatment that sets growth conditions is offered (the reducing and oxidizing
  anneals and the beryllium diffusion), whatever the elements, and a treatment
  re-settles the charge states instead of applying fixed effects. Its hint says
  how ("Re-sets the charge states at 1750 °C in O2.").
  A host without growth chemistry applies the fixed effect of its treatment.
  Beryl (emerald, aquamarine, morganite) offers **Heat treatment (400°C,
  greenish to blue)** once the recipe holds iron: it takes away the yellow
  that iron gives an unheated stone and leaves the blue, so a greenish
  aquamarine turns blue and a pink beryl with iron loses its yellow tint.
- **Equivalent path.** The reference light path in millimeters. It defaults to
  1.5 x the open design's girdle width (a rough proxy for the table-to-culet
  path plus return) and to 5 mm when no design with a size is open. The slider goes from 0.5 to 100 mm. The default stays inside this range.
- **Swatches.** The computed body color under D65 daylight and under 3200 K
  incandescent light, each unpolarized plus the ordinary, extraordinary and
  (biaxial hosts) beta ray, the color-change dE between the two, and, when it
  differs from the reference path, the color along this stone's own path.
- **Pick Color...** opens the color picker; the picked color becomes the
  solver's target. The solver runs on a background thread and the dialog never
  freezes. While it runs, a line beside the button says where the search is:
  the round (with growth chemistry), how many elements the recipes being tried
  combine and how far that stage is, and the closest color difference found so
  far ("Solving... round 2 · 3 elements: 37 % · closest dE 12.4"). **Stop** ends the
  search there and shows the closest recipe it has found; the readout then
  adds "search stopped". If you pick again instead, the latest request wins and
  the older result is dropped. The readout shows "dE x from your pick (D65)",
  with "closest reachable shown" when the pick cannot be matched within
  dE 1, in the warning color above dE 2.
- **Search Budget**, under the pick, is how many trial recipes one search may
  try: 40000 unless you change it, 0 for no limit, and 2000 at the least
  otherwise. When a search stops at that number the readout adds "search
  capped": the color shown is the closest one found so far, and a larger budget
  lets the search go on, which takes longer. With growth chemistry and the Fermi
  level following the dopants a pick runs up to five searches, and one more
  with a co-dopant for a color they do not reach, each with this budget. The
  number is kept with the program's settings, not with the
  material, and is read each time you solve.
- **Maximum Elements**, beside it, is the most elements the search combines
  in one recipe: 3 unless you change it, from 1 to 8. More elements can come
  closer to a color that three cannot reach, and a recipe gets a further
  element only when that brings it clearly closer. Every further element
  multiplies the trial recipes, so the later ones are reached only with a
  larger Search Budget, and a search of many elements can take minutes. It is
  kept with the program's settings too.
- **Co-dopants in a pick.** With growth chemistry and the Fermi level following
  the dopants, a color the dopants do not reach by themselves is searched once
  more with a co-dopant (Mg, Be, Si or Ge in sapphire). A co-dopant has no
  color of its own: it moves the Fermi level, and with it the charge states of
  the dopants. So that search looks for the Fermi level that brings the color
  closest and then for the co-dopant amount that holds the level there. The
  co-dopant appears in the Elements list like any other item, counts as one of
  the Maximum Elements, and is added only where it brings the color clearly
  closer. A co-dopant you have locked keeps its amount.
- **Recipes for This Pick.** Often several recipes come about as close to a
  picked color. When the search found more than one, they are listed under the
  pick: the search's own answer first, then up to five others, each of
  different elements, with its dE from the pick ("Pure host" is the crystal
  without any). A recipe is listed while its dE is within 2 of the answer's, or
  within a tenth of the answer's for a pick far out of reach, and one that is
  only another listed recipe with something added is left out. Click a recipe
  to use it. That is one undo step, and the list stays until the next pick, so
  you can go back and forth. With growth chemistry the list gathers the recipes
  of every round and of the search with a co-dopant.
- **Undo.** The dialog keeps its own recipe undo stack (50 entries): every
  slider release, add/remove, treatment, host change and solver result is
  undoable with **Undo**/**Redo** or Ctrl-Z / Ctrl-Y.

Edits to a recipe count as unsaved changes: closing the dialog asks before
discarding them, and every time the dialog opens its physics state is rebuilt
from the selected material (nothing carries over from a previous open).

**What is saved.** The material stores both colors and the recipe together with its
*resolved bands* and the version of the color data. Rendering always uses the stored
bands. When the program's color data is newer than the stored version, the material
keeps its color, the picture shows the badge "Color Data Updated", and the editor offers
**Update to Current Data** (undoable, never automatic). The color written next to a
recipe is the nearest plain color, so a program that does not know recipes still shows an
approximate color (within dE 15 for the reference recipes). When that color was edited
and no longer fits the recipe, the program asks on opening whether to keep the recipe or
to use the edited color. A physics material takes a girdle width of 7 mm when the design
has no size.

In the Stone tab the color tiles are off for a physics material, with the note "This
material has a physical color. A color override would replace it, so it is unavailable."
