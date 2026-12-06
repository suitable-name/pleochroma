# 14. Retarget, Baseline, Compare, and Tilt Curves

## What You Will Do

This chapter is a quick map of four related "compare two things" tools
scattered across the editor, plus one rule worth knowing before you rely
on any of them: which results actually survive after you close the
design.

## Retarget

Covered fully in Chapter 6. In one line: **Retarget...** proposes new
crown/pavilion angles for a different material and shows you a table of
what would change before you apply anything. It compares your current
design against a *hypothetical* re-angled version of itself, not against
another design or an earlier state.

![The Retarget for Material dialog with the proposal compared side by side, path traced.](../../../../assets/retarget_dialog.png)

Three things from that chapter matter when you compare. The table, the
culet and the girdle keep their angles (the table and culet are listed
grayed as **Not changed**); with **Allow a Thicker Girdle (up to +10 %)** on,
the girdle band may grow in thickness (never in outline) when a change would
otherwise pinch it, and the result text says so. The retargeted stone is judged before you can
apply it: the dialog shows **Checking...**, then **Valid: ...** with the
girdle and table figures and the stone's total depth (**depth 61 % (was
58 %)**), or **Not valid: ...** with the reasons and Apply
disabled. And the comparison pane beside the table keeps working on a change that
is not valid, so the visual comparison below is the quickest way to see what goes
wrong; it only waits while the check is still running.

## The Baseline: Set Baseline and Compare to Baseline

The **Baseline** is the copy of the design that every later change is read against. It
feeds the strip under the Inspector's tabs (Chapter 5), the Trials table (Chapter 18)
and the Compare dialog described here. You do not have to set it: the program does it
for you.

**When the Baseline is set.**

- **When a design opens**, the Baseline is the design as it opened. The strip's label
  says so: "Baseline: opened 4 min ago".
- **After Optimize or Retarget is applied**, the Baseline becomes the applied design, so
  hand work starts from the result ("Baseline: after Optimize 2 min ago"). The design as
  it was just before is kept as a trial, **Before Optimize** or **Before Retarget**
  (Chapter 18), one click away.
- **By you**: **Set Baseline** in the command bar's **Baseline** menu (Advanced interface), **Set as
  Baseline** on the strip and in the Tune view (both interfaces), **Set as Baseline**
  on a trial, or **Set Baseline** in the command palette. Each keeps the design as it is
  now, with its solved masts. Hover hint: "Keep the design as it is now as the Baseline,
  to compare with a later version. Not saved to disk."
- Opening another design, or a new one, replaces the Baseline with that design.

**Compare to Baseline** (command bar, Advanced interface; also **Compare...** on the
strip and in the command palette) opens a dialog of that name, listing one row per tier
with its name, its angle in the Baseline versus now, the signed change in solved mast,
and a status badge: **Same**, **Changed**, **Added** (a tier that did not exist in the
Baseline), or **Removed** (a tier the Baseline had that is now gone). Click **Done** to
close it. Because a Baseline exists from the moment a design opens, Compare to Baseline
is normally ready at once.

**The Baseline is not saved anywhere.** It lives only in memory for the rest of this
session: closing the design or the app loses it. It is not written to the `.psdd`
file, and it is not the same thing as Deep Solve's comparison against the catalog's
printed proportions (Chapter 8): the Baseline only ever compares the current design
against your own earlier state, never against catalog data.

**What counts as a change.** The strip and the tables color a change green, red or
gray by the noise threshold of each figure; the thresholds are listed under "The
Numbers Under the Pictures" below.

## Visual Before/After Comparison

The tables above tell you which angles move; the visual comparison shows
what the stone looks like before and after. Retarget shows the comparison inline,
in a pane beside the proposal, with its layouts, renderers, figures and tilt controls.
**1. Shift** compares the original with the shift. **2. Optimize** keeps the
shifted design on the left and shows the selected candidate on the right;
until one is selected, the right side says it is waiting. A shift that cannot
be rendered gets an explicit unavailable message, never an unrelated reference.

**Compare…** next to Preview in the automatic Optimize tab shows comparison
in the main editor viewport. The candidate list stays accessible alongside it,
and choosing another candidate updates the comparison. **Preview** itself uses
the ordinary main renderer. Neither optimizer opens a separate Compare popup.

**Compare Visually…** in the Compare to Baseline table still opens a separate
window for that independent Baseline comparison. Both sides are solved when a
comparison opens, so a large design may read "Solving both sides…" for a moment.

![The Optimize comparison in the editor viewport, in Overlay mode with Solid shading.](../../../../assets/optimizer__compare_1.png)

Two layouts sit at the top left. **Side by Side** shows the two stones next
to each other; **Split Slider** shows one stone with a draggable divider,
the "before" design to its left and the "after" design to its right, both
rendered at exactly the same pose and size. Dragging in either image (or
anywhere in the split view) turns both stones together, the mouse wheel
zooms both, and a double-click resets them to the front view. **Solid**
(the default) is the picture's flat gray Solid view and updates instantly;
**Path-Traced** runs the path tracer at a modest fixed quality in the design's
own material (for Retarget, the "after" side uses the target material) and
starts once you stop turning the stone, showing the solid view meanwhile —
the status line reads "Tracing… 1 of 2" while it works. A side that does
not solve shows a hatched placeholder and the status line says why.

**Ray-Traced** uses eight deterministic AA taps with Fire for the same two designs
and materials. These are fixed for Compare: the tap count and Fire switch you chose
in Settings for the Ray-Traced view do not apply here, so both sides are always
drawn with identical options and the status line reads "Ray-Traced (8 taps)". It
needs no denoiser. Its color and frost are approximate; it omits
polarization, birefringent doubling, haze, zoning and edge rounding.
The optical numbers and tilt comparison still use
their own analytic tracer, regardless of the image renderer you choose.

Concave tiers (Chapter 16) are part of the stone: Compare draws and traces
the grooves and dimples of both sides, and the optical figures and the tilt
average are measured on the stone with its tools, so a groove can change a
figure. A concave stone traces more slowly than a flat one; if one concave
side takes more than 3 seconds, its next trace uses half the samples and the
status line names the side and the lower count. If a side's concave tiers
cannot be placed, the status line says so and the flat stone is shown and
measured instead.

**Apply This Candidate** in the automatic optimizer comparison and **Apply** in
Retarget commit the inspected change as one undo step through the same validation
as their ordinary Apply controls. A missing, invalid or stale candidate cannot be
applied. The shifted reference in stage two is never itself an optimized selection.

In automatic Optimize, **Discard Preview** closes comparison and restores the
current design in the main renderer while leaving the candidate available.
**Close** returns to the main renderer without changing whether Preview is enabled.
Retarget's **Cancel** closes its dialog without changing the design (while a search
runs, Cancel stops that search first). A separate Baseline comparison only offers Close.

### Compare Against: The Current Design or the Original

When the comparison is opened from the Optimize tab, a **Compare Against:**
list in its header picks the "before" side: **Current design** (the default,
the design as it is now) or **Original (before retarget)**. The second entry
is offered only after you applied a Retarget in this session; it is the design
as it was just before that Retarget, held in memory for the session (applying
another Retarget replaces it). It lets you judge an optimized, retargeted stone
against the stone you started with, each side in its own material. Opening
Compare again always starts on Current design. The Optimize tab's own starting
design and its accept gate stay tied to the design the search started from; only the
inline comparison changes sides. The Retarget dialog's own comparison has no
such list.

### The Numbers Under the Pictures

Under the two stones the comparison shows a small table with the optical
figures of both sides, and a few sentences that say in words what changed.
This strip is available in the inline optimizer comparisons too, once both
sides are present.

The figures are measured **table up**, which means looking straight down at the
table, with each side in its **own material** (for Retarget, the "after" side uses
the target material) and under the **lighting that was selected on the Lighting tab when
you opened Compare**. If you change the lighting, open Compare again to measure
again. They are the same quick figures Optimize and the Angle Sweep use, so the
numbers agree with theirs. One difference: this table uses the viewport's
lighting, while the Baseline strip (Chapter 5), the Trials table and the Angle Sweep
always score under the Grading tray, so their numbers can differ a little from this
table's.

The figures describe a clear, polished stone. When either side has Inclusions (Chapter 27), a Surface Finish or Abraded Edges (Chapter 26) or Play-of-Color (Chapter 28), the header of the window adds the line "Figures ignore ...", naming everything that is on for either side (Chapter 5, "What the Figures Ignore"). The pictures show the effects; the table does not count them.

| Figure | What it tells you | Better is |
| --- | --- | --- |
| **Brilliance** | The share of the light that comes back to your eye | Higher |
| **Windowing** | The share of the light that leaks out through the pavilion (the see-through look) | Lower |
| **Extinction** | The share of the light that is lost or trapped (the dark look) | Lower |
| **Fire** | How strongly the stone splits white light into colors (an index, not a percent) | Higher |
| **Scintillation** | How much the stone flashes on and off as it moves | Higher |
| **Contrast** | How finely the viewer's own shadow is broken up across the face, 0 to 100. Pleochroma's own measure, not an AGS or GIA figure; a high value means finely broken-up shadow, not a better grade (Chapter 2, "How the Face-Up Figures Are Measured") | Higher |

For each figure the table shows the value before, the value after, the change, and
a word: **better**, **worse** or **same**. The change is green when it helps and red
when it hurts, and which way helps depends on the figure: less windowing is better,
more brilliance is better. The change in brilliance, windowing, extinction and
scintillation is in **percentage points** (62 % to 66 % is +4). The change in fire
is **relative** (an index of 20 going to 21.2 is +6 %).

**What counts as the same.** Two stones are never measured to the last digit. The
measurement sends a grid of rays through the stone, and a single grid cell is worth
about half a point (180 spots, 0.56), so a facet edge sliding across a few rays moves a figure a
little without any difference you could see. A change smaller than the threshold
below is reported as "about the same" instead of as a gain or a loss.

| Figure | Reads "same" when it moved by less than |
| --- | --- |
| Brilliance, windowing, extinction | 2 points |
| Scintillation | 3 points (it is a contrast figure and jumps more) |
| Contrast | 4 points |
| Fire | 5 % of the before value, and at least half an index point |
| Yield | 0.1 points (a volume ratio, so only float noise in the carved volume) |
| Tilt averages (below) | 1 point (an average of 724 poses is much steadier; fewer with a narrower range) |

**The sentences** run from the most important change to the least: first brilliance,
windowing and extinction ("The after design is brighter face-up (+4 %) and shows
less windowing (-3 %)."), then fire and scintillation ("It also shows more fire
(+8 %)."), then contrast ("The after design has more contrast (+9)." or "has less contrast (-12)."), then the figures that stayed the same ("Extinction is about the same.").
When nothing moved beyond its threshold the strip says "No clear optical
difference." If a side does not solve into a closed stone there is nothing to
measure, and the strip says which side it is. In the Compare to Baseline dialog the
same sentences appear under the title, with "the current design" as the subject.

**Zones (ASET-style).** Under the table a row of its own shows the stacked bar of Red,
Green, Blue and Dark for both sides (the left bar is before, the right bar after), and the
change in words: the two largest moves among the four, with a real minus sign and a middle
dot between them, for example "Blue −12 · Dark +11", or "about the same" when none moved by
2 points or more. A one-line legend under the row names the four colors (Red, Green, Blue
and Dark), so the bars read without a tooltip. This row has no better or worse word: where the light
leaves the stone is not good or bad by itself. The zones and Contrast are defined in
Chapter 2 ("How the Face-Up Figures Are Measured"). The window's footnote adds: "The
zones and Contrast do not depend on the lighting." (Contrast and the zones come from
the same face-up pass as the other figures, but they stay the same under every rig.)
A Retarget or Optimize that keeps brilliance can still lose contrast; the Contrast row
shows it.

**Tilt Average.** As soon as the strip shows, the comparison measures four directions and
181 tilt angles for both stones (1,448 measurements, a few seconds) and averages them; you
do not press anything. It runs in the background, with **Cancel** and the percent done next
to the sentences, and closing the window or opening another comparison stops it. After a
Cancel, or when it stopped on an error, the button reads **Tilt Average** and measures
again. When it finishes,
a caption, "Tilt average to ±90°", and three rows under it are added (tilt brilliance,
windowing and extinction), and one more sentence, "Averaged over all tilts, ...".
Fire, scintillation and contrast are not part of a tilt sweep. Like every tilt curve,
these averages are scored under the Grading tray with a 16° head shadow, whatever the
viewport shows, so they match the Tilt Performance dialog for the same stone. The
table-up rows above them keep the viewport lighting.

The range of the average is the **Tilt Average Range** preference (Chapter 17). It starts
at ±90°, which is every tilt, tilted up to 90° each way. A narrower choice changes the
caption, for example "Tilt average to ±30°", and the sentence, which then reads
"Averaged over tilts up to 30°, ...". Changing the preference applies at once to the
rows on screen, in every open Compare window; nothing is measured again, because the
measurement always covers every tilt and only the averaging changes. Retarget and
Tune rate all tilts to ±90°, whatever the preference says.

**The Pattern.** At the same time as the tilt average, and also by itself, the comparison
rates both stones for the pattern of the face (Chapter 31, "What the App Sees"): the stone
is traced table up and rocked by up to 6° in two directions, in each side's own material
and under the Grading tray, whatever the viewport shows. It takes a few seconds. While it
runs, a row after Contrast reads "Pattern (center): measuring both stones" and its button,
**Rate the Pattern**, is dimmed and reads "Rating…". When it ends, that row is replaced by
three rows with before, after, change and a word, like the others:

- **Viewer's reflection (center)**, the share of the center that mirrors the viewer (lower
  is better);
- **Static area (center)**, the share of the center that looks the same in every pose of
  the rock (lower is better);
- **Light mix (center)**, 0 to 100, how many directions the center returns light from
  (higher is better).

A sentence above the maps says in words what moved ("The pattern of the center is about
the same." when nothing did), and a pair of maps of the face shows your two stones, with a
choice **Static When Rocked | Viewer's Reflection**: a cell is filled where the stone is
static when rocked, or where it shows the viewer's reflection table up. While the rating
runs, the place of the maps holds a frame with the line "The maps show when both sides are
rated." If the rating stops on an error, the row says that neither side has pattern
figures, a note under the sentences says what happened, and **Rate the Pattern** tries
again. The footnote of the window names both lightings: "Table up under the viewport
lighting. Tilt rows are means over four axes, tilted up to 90° each way. The pattern rows
and maps are rated table up and rocked by up to 6° under the grading tray. The zones and
Contrast do not depend on the lighting." (The words "up to 90°" follow the Tilt Average
Range preference.)

## Tilt Curves: When a Computed Result Actually Persists

The **Compute Tilt Curves** button (and the catalog-wide batch tool in
Chapter 2's Advanced Filters panel) always computes the full sweep and
shows it to you regardless of whether the design is saved. Whether that
result is then **kept** depends on one thing: does this design already
have a row in your catalog?

![The Tilt Performance dialog opened from the Diagram view.](../../../../assets/tilt_performance_cad.png)

- **Design already in the catalog** (you loaded it from there, or have
  already run Save at least once): the curves are written back to
  that catalog row, and you get a success toast, e.g. "Saved
  tilt-performance curves for this design." A later Tilt Performance
  filter (Chapter 2) can then use them without recomputing.
- **Design not yet in the catalog** (a brand-new design, or one loaded
  as a placeholder reconstruction with no attached file): the curves are
  computed and shown in the dialog, but nothing is written anywhere. The
  toast says so directly: "Computed tilt-performance curves -- save this
  design to the catalog to keep them."
- **Design edited while the sweep was running**: the result is discarded
  either way, with an info toast asking you to re-run it: "The design
  changed while computing tilt curves -- re-run to save an up-to-date
  result."

In short: compute tilt curves on a design you intend to keep only after
you have saved it into your catalog at least once (Chapter 11), or plan
to recompute them once you have.

The catalog-wide batch is different from the single-design button: it does
not show a result, it computes and saves the sweep of every design you chose.
With a remote coordinator configured and Live Compute including it, the batch
sends several designs to the remote at once (one request per design, so a
design's four axes are never split) — **Remote Lanes for Batches**, Chapter
10 — while your own computer works through the rest. A design the remote could
not sweep is computed on your own computer under **Local + Remote**, and
counted as failed under **Remote Only**.

## Exporting a Tilt Performance Video

The Tilt Performance dialog's **Export Tilt Video** section renders one
high-quality frame per swept angle (posed exactly like the dialog's own
hover preview), optionally overlays the swept brilliance/windowing/
extinction/angle values into each frame, then muxes the numbered PNG
sequence into an MP4 (or an animated GIF if `ffmpeg` is not on your PATH).
The **Tilt Video…** entry of the picture's **Export** menu opens the dialog, as does the
**Tilt Curve** button on the picture's toolbar and the editor's command bar.

![The Tilt Performance dialog with the Export Tilt Video section unfolded.](../../../../assets/tilt_performance_export.png)

**Axes.** The chips at the top of the section choose which of the chart's four
axes (0° length, 45°, 90° width, 135°) the video shows. With none chosen, the
video follows the axis selected in the chart, as one pass from **Start** to **End**.
With two or more, the video shows them one after the other, and each one rocks through
face-up: 0° → End → Start → 0°. Every change of axis happens with the table facing
the camera, and the picture is turned so the stone keeps the same orientation on
screen for every axis, so the video has no cut: the stone tilts one way, comes back
table-up, then tilts the next way. Rocking shows each angle twice, so a multi-axis
video has roughly twice as many frames per axis as a single pass, but each picture is
rendered only once: a frame that repeats an earlier one (the way back, and face-up
between the legs) is a copy of it. The line below the step field gives the frame count
and how many of them are rendered, and the time estimate counts only those. With Keep
PNG Frames on, a repeated frame is a link to the first one where the drive allows it,
so it takes no extra space.

**Order of the axes.** No chip is clicked at first; the video then follows the chart's
axis. The axes play in the order you click them: the first one clicked plays first, the
second one second, and each clicked chip shows its place, such as **1 · 90°** and
**2 · 0°**. Click a chip again to take it out: the ones after it move up, so if you take
out the first, the second becomes the first. To move an axis to the end, click it off and
on again. The Start and End pictures, the `{axis}` part of the folder name (for example
`90+0`) and a job added to the queue all follow the order, and it is remembered with the
other video settings.

**Turn Stone 90°.** The video shows the stone the way the live view does, turned for
each axis as described above. Switch on **Turn Stone 90°** below the axis chips to turn
every frame a quarter turn: a long stone, such as an oval or an emerald cut, then lies
upright instead of across the picture, or the other way round. The Start and End
pictures show the turned stone. For an upright stone in a tall picture, choose a custom
resolution that is higher than wide.

**Stone Shadow and Tray Reflection.** Under **Stone on the Tray** the section has two switches,
both off by default, so a video is the stone as designed on the lit tray, as it has always
been. **Stone Shadow** lets the stone cast its shadow and colored light onto the tray in every
frame, and **Tray Reflection** shows the stone mirrored in a glossy tray. The Lighting tab
decides how: the video uses its Stone Shadow settings and the strength of its Tray Reflection,
and a Tray Reflection that is Off there is drawn at 4 %. As in the Path-Traced picture, both need a studio
light with a backdrop; with an HDR map, As Lit or "Contrast view (ASET-style)" the video is drawn without
them. The stone itself is never posed in a video: a Stone Pose is left out
and the stone is tipped about its own axes as designed; only the shadow and the mirror image
are added. They also go to a remote worker. A video added to the queue freezes the choice
(the job is then format 3 with the shadow and format 4 with the reflection, like a still),
and `pleochroma-cli tilt-video` draws what the job holds. The Start and End pictures do not show
the shadow or the mirror image.

**Start and End pictures.** Below the frame count the section draws the stone at the
Start and the End angle of every chosen axis, with the solid renderer and the same
camera, framing and picture shape as the video's frames. They update as you change
the angles, the axes or the resolution, so you can see which way a negative or a
positive angle tips the stone before rendering anything. They show the stone the
viewport holds; the video itself always draws the finished gem.

**Adaptive Sampling.** In a build with the optional `adaptive-sampling` feature (Chapter 9;
the standard build does not show the box and keeps the saved choice), under the samples slider the section has the same **Adaptive
Sampling** check box and **Target Noise** list as the export dialog (Fine, Standard, Draft;
Chapter 9). Adaptive sampling stops each part of a frame once it is clean enough; the
samples setting becomes the most any part gets. Every frame decides this for itself, so a
frame with a calm background and a sparkling stone saves most of its time on the
background. Frames that repeat an earlier pose are still copies. The box is grayed out for
the Ray-Traced renderer, and a video drawn this way renders on this computer only for
now, so choose **Local Only** under Compute.

**Path Cache.** Below it the section has the **Path Cache** check box of the export dialog
(Chapter 9), a preview that reuses the stone's light paths. For a video it is used only
together with **Keep Path Cache for This Video**, which writes the cache of every frame to
disk, so that drawing the same video again with other lighting starts from them; the first
run takes longer than a video without the cache. With **Path Cache** ticked alone the video
is drawn as without it and a line says so. Kept caches take disk space: the cache folder and
its size limit are in **Preferences** (Chapter 17). The boxes are grayed out for the
Ray-Traced renderer. They are shown only when the path cache can be used, so they are not
shown while the app renders with exit collection (Chapter 9, "Exit Collection"), which does
not use it; the saved choices stay as they are.

**Beam Tracing (Faceted Stones).** The section also has the **Beam Tracing (Faceted
Stones)** check box of the export dialog (Chapter 9). It follows the light through each
frame's stone as beams instead of single rays, so a faceted stone settles much faster, and
the frames equal the path-traced ones within noise. It applies to a convex stone with
flat, polished facets and sharp edges; for any other stone, for example one whose material
rounds its edges, the frame is drawn as it would be without the box and a note names the
reason. Every frame is a new pose of the stone, so every frame builds its own beams and
nothing is reused between frames; resuming a video works per frame as always. With Beam
Tracing ticked, **Keep Path Cache for This Video** also appears, and it keeps the beams of
every frame on disk as well (there is no separate box for beams here). The box is grayed
out for the Ray-Traced renderer. Remote workers draw the beam tiles of the frames too
(Chapter 9), except for frames whose beams are being kept, which are drawn on this computer
("Keeping the beams renders on this computer."); every worker must run the same version as
the app (Chapter 10).

Beam tracing is retired. This box exists only in a build with the `beam` feature
(`cargo build -p pleochroma-cut --features beam`); the standard build does not show it, so
**Keep Path Cache for This Video** appears there only with **Path Cache** ticked, and a remembered
Beam Tracing choice has no effect. The beam note above, the beams kept per frame and the
remote beam tiles all apply to a build with the feature only (Chapter 9).

The section opens with the settings you left it with, also after the program was
closed: the axes, Turn Stone 90°, Stone Shadow, Tray Reflection, the angle range and step, the frame rate, resolution,
samples, Adaptive Sampling and its Target Noise (in a build with the `adaptive-sampling` feature), Path Cache and Keep Path Cache for This Video, Beam Tracing (in a build with the `beam` feature), bounces, color space, transfer, the
folder-name template, the performance values on the frames and Keep PNG Frames. Starting a video, adding it to the queue or closing
the dialog remembers them (the tilt video's *output defaults*, Chapter 2). The video is
saved in the same export folder as still pictures; **Change...** next to it picks
another one, and a folder chosen here is remembered for both. A line in the section
names the material the frames will be drawn in; during a "Preview As..." session the
amber **Previewing** badge appears there too (Chapter 6).

Every frame renders through the SAME compute setup as a still-image export
(Chapter 9): whichever local CPU / CPU+GPU / GPU mode you have chosen in
the Render & Output tab, plus the remote coordinator if one is configured. With a remote
configured the section shows the same **Compute** pills as the export dialog
(Local Only, Remote Only, Local + Remote; the starting choice is Local +
Remote, with the usual graceful fallback to local-only rendering if the remote
is unreachable). **Remote Only** keeps this computer free: nothing is traced
here, no GPU is used, and the program only receives and saves the frames and
encodes the video, so you can keep working. Because there is nothing to fall
back to, a remote that is missing or stops answering stops the video with a
message; the frames already written stay, and a queued video continues with its
first missing frame when you resume it. Without a remote the video renders
locally and the Compute pills are not shown. The section also shows the same
**Transfer** row as the export dialog (Full Data, or Final Picture Only: one
finished PNG per frame from the remote -- Chapter 10), unless Compute is Local Only.
Because a video shares the app's single GPU adapter and the remote
with the rest of the app, the live viewport pauses for the whole
video's duration — exactly as it does during a still-image export — and
resumes automatically once the video finishes, is cancelled, or fails.

A video always draws the finished gem, even while the picture's Cut slider is on an
earlier step (Chapter 9).

While the video renders, **Run in Background** closes the dialog and lets the export
go on. The header shows a chip such as "Exporting video -- frame 37 of 181 · about 2
min left", with a progress bar and a cross that cancels. Under Local Only and Local +
Remote it also says that the live view is paused while exporting. Click the chip to
open the dialog again with its live progress. When the video is finished, cancelled or
fails, a message appears even if the dialog is closed. The still-image export dialog
works the same way: clicking its chip opens the dialog again on whatever page you are on. Only one export runs at a time: while one is running, every
button that would start another (Export, Start Video Export, the Jobs window's Start
Queue) is grayed out, and its hover note says so. **Add to Queue** stays available,
because it only saves a job. If you close the program while an export runs, it asks
first.

Next to **Start Video Export** sits **Add to Queue**. It saves the video as a render
job instead of rendering it now. A queued video can be paused, and when you resume it,
it continues with its first missing frame in the same folder. See Chapter 23.

In Simple mode (Chapter 17) the section hides Max Ray Bounces, Color Space, the remote
Transfer row and the folder-name template. They keep their saved values and still
apply, and the **Resolves to** line under the folder shows the name they produce.
Switch to Advanced to change them. The round **?** in the dialog's title bar opens the
manual page about the graph, and every chip and button in the dialog has a hover note.

## Stale Results

Retarget's held proposal and the Tilt Performance curves both carry a small
amber **Stale: Design Changed** badge whenever the result on screen no
longer matches what the design currently looks like:

- **Retarget**: badged the instant a further edit lands on top of an
  already-built proposal (Shift mode's own rebuild, or a finished Optimize
  search) — the table stays visible (it is still useful context), but the
  badge says plainly that it may no longer describe the design you are
  holding. Click **Recompute** on the badge to rebuild the proposal against
  the mode/crown/target controls exactly as they stand now, the same as
  changing any of those controls does.
- **Tilt curves**: badged whenever the geometry or material the
  curves were swept against has moved since the last sweep actually
  finished. The lighting does not count: the curves are always scored under
  the same standard. Click **Recompute** to re-sweep against the current inputs —
  the same action the existing "this curve was rendered with a different
  material" prompt already offers for a material change specifically; this
  badge also catches a geometry edit, which that one does not.

Deep Solve and Optimize carry the identical badge and Recompute action in
their own panels and in the status strip's Details popup — see Chapter 8.
The path-traced viewport (Chapter 5) carries the same badge too, over the
live render, with its "Recompute" action running a full Solve — the only
thing that can ever refresh a trace.

## Next Steps

Chapter 6 covers Retarget in full; Chapter 8 covers Deep Solve's own,
catalog-proportion-based comparison; Chapter 11 covers Save and
what putting a design in your catalog actually means.


## Inspect optical paths at a tilt angle

Tilt Performance uses the finished stone, even while the picture's Cut slider shows an earlier cutting stage. Its curves are scored under one standard: the Grading tray at a fixed light position, with the observer's head shadow at 16°. Your lighting, light position, Head Shadow setting and HDR map never change them, so they are the same as Optimize scores, as the curves the library stores for a design, as the Compare window's tilt averages and as a tilt video's printed curves. The head shadow is part of the figures: a ray that leaves the stone inside it counts as extinction, as it does for a real viewer. The hover preview is a picture, so it shows the stone under your current lighting.

The tilt curves also follow the stone's frosting: frosted facets (the Frosted Girdle switch and any tier you frosted) scatter light, so a frosted design's curves differ from its polished ones, and a design without frosting is swept exactly as before. Changing the frosting makes stored curves stale, and the next Tilt Curves batch recomputes them. The live Checks numbers and the optimizer's scores still treat every facet as polished.

Enable **Optical Diagnostics at Hovered Pose** to classify the preview at the same angle. **Inspect This Angle** opens the larger 360-pixel view; close it to return to the chart layout. Moving across the chart never changes the main camera. Each image and map are produced together by one cancellable latest-request worker. Status distinguishes an updating, ready draft or unavailable preview; outdated thumbnails are hidden.

Positive and negative tilt look at the stone from opposite sides of the sweep axis, at 90 degrees minus the absolute tilt above the girdle plane. The camera moves over table-up in one continuous arc, so a video that sweeps through face-up shows one fluid motion without the picture turning. All four axes and fractional video angles use the same camera helper. The preview is labelled as a draft analytical model; its Fire overlay does not add Fire tracing to every curve point.

Tilt-video export has its own **Include Optical Diagnostics and Model Caption (4 Samples/Pixel)** checkbox. Direct and queued videos freeze this option and presentation with the finished scene. Every frame traces its exact pose at output resolution, using the same fixed Fire transfer range. A bottom caption identifies optical diagnostics model 1 and Fire as dispersion potential. One `optical.txt` file in the frame folder records the model, material, lighting, selection and the sweep (axis, start, end, step); the pose of each frame follows from the sweep. Existing performance-value rows remain at the top. With the checkbox clear, a video has no caption and no diagnostic layer. Within a frame, the beauty render fills the first half of the progress and the diagnostic pass the second half. Cancellation is checked during the diagnostic tiles as well as the frame pipeline.

A paused or interrupted diagnostic video resumes only when its `optical.txt` is unchanged. If the diagnostic settings (or the sweep) changed since the frames on disk were rendered, or the frames were rendered without diagnostics, the resume stops with a message; restart the video to render every frame again. A video that is restarted without diagnostics removes the old `optical.txt`.
