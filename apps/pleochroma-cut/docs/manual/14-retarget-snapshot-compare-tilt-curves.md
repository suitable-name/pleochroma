# 14. Retarget, Baseline, Compare, and Tilt Curves

## What You Will Do

This chapter is a quick map of four related tools that compare two things,
scattered across the editor, plus one rule worth knowing before you rely
on any of them: which results actually survive after you close the
design.

## Retarget

In one line: **Retarget...** proposes new
crown/pavilion angles for a different material and shows you a table of
what would change before you apply anything. It compares your current
design against a *hypothetical* re-angled version of itself, not against
another design or an earlier state. Covered fully in Chapter 35.

## The Baseline: Set as Baseline and Compare to Baseline

The **Baseline** is the copy of the design that every later change is read against. It
feeds the figures card over the picture (Chapter 5), the Trials table (Chapter 18)
and the Compare dialog described here. You do not have to set it: the program does it
for you.

**When the Baseline is set.**

- **When a design opens.** The Baseline is the design as it opened. The command bar's
  **Baseline** menu and the Tune view say so: *Baseline: opened 4 min ago*.
- **After Optimize or Retarget is applied.** The Baseline becomes the applied design, so
  hand work starts from the result (*Baseline: after Optimize 2 min ago*). The design as
  it was just before is kept as a trial, **Before Optimize** or **Before Retarget**
  (Chapter 18), one click away.
- *By you*: **Set as Baseline** in the command bar's **Baseline** menu, in the Tune view or on a trial (all three in the Advanced interface), or in the command palette, which both interfaces have. Each keeps the design as
  it is, with its solved masts. Hover hint in the menu: "Keep the design as it is now
  as the Baseline. The figures then show every change from here. The Baseline lives only
  in this session and is not saved to disk."
- Opening another design, or a new one, replaces the Baseline with that design.

**Compare to Baseline** (**Compare...** in the command bar's **Baseline** menu, Advanced
interface, or **Compare to Baseline** in the command palette) opens a dialog of that name, listing one row per tier
with its name, its angle in the Baseline versus now, the signed change in solved mast,
and a status badge: **Same**, **Changed**, **Moved** (the tier is the same, its place in the
order changed), **Added** (a tier that did not exist in the Baseline), or **Removed** (a tier the Baseline had that is now gone). **Close** ends the
comparison. Because a Baseline exists from the moment a design opens, Compare to Baseline
is normally ready at once.

**The Baseline is not saved anywhere.** It lives only in memory for the rest of this
session: closing the design or the app loses it. It is not written to the `.psdd`
file, and it is not the same thing as Deep Solve's comparison against the design's
printed proportions (Chapter 8): the Baseline only ever compares the current design
against your own earlier state, never against library data.

**What counts as a change.** The figures card and the tables color a change green, red or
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

**Compare...** next to Preview in the automatic Optimize tab shows comparison
in the main picture. The candidate list stays accessible alongside it,
and choosing another candidate updates the comparison. **Preview** itself uses
the ordinary main renderer. Neither optimizer opens a separate Compare popup.

**Compare Visually...** in the Compare to Baseline table still opens a separate
window for that independent Baseline comparison. It stays open beside a comparison in the main window; neither closes the other. The window follows your work: change the design, undo a step or set a new Baseline, and it shows the new pair from the same view. Both sides are solved when a
comparison opens, so a large design may read "Solving both sides..." for a moment.

![The Optimize comparison in the main picture, in Overlay mode with Solid shading.](../../../../assets/optimizer__compare_1.png)

Three layouts sit at the top left. **Side by Side** shows the two stones next to each other. **Overlay** draws the difference on top of the changed design: red where material was removed, green where it was added, with the outline of the *before* stone in red and of the *after* stone in green. **Split Slider** shows one stone with a divider you can drag, the *before* design to its left and the *after* design to its right, both at the same pose and size. While the right side still waits for a candidate, or the left side cannot be shown, only **Side by Side** is offered.

Dragging in either image (or
anywhere in the split view) turns both stones together, the mouse wheel
zooms both, and a double-click resets them to the front view. **Solid**
(the default) is the picture's flat gray Solid view and updates instantly;
**Path-Traced** runs the path tracer at a modest fixed quality in the design's
own material (for Retarget, the *after* side uses the target material) and
starts once you stop turning the stone, showing the solid view meanwhile —
the status line reads "Tracing... 1 of 2" while it works. A side that does
not solve shows a hatched placeholder and the status line says why.

**Ray-Traced** uses eight rays at fixed places in every pixel with Fire for the same two designs
and materials. These are fixed for Compare: the anti-aliasing and Fire you chose on the card **Ray-Traced View** of the **Render** tab (Advanced interface) do not apply here, so both sides are always drawn with identical options and the status line reads "Ray-Traced (8 taps)". It
needs no denoiser. Its color and frost are approximate; it omits
polarization, birefringent doubling, haze and edge rounding.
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

When the comparison is opened from the Optimize tab, a list in its header (a
screen reader calls it Compare Against) picks the *before* side: **Current Design**
(the design as it is now, chosen at first) or **Original (Before retarget to
‹material›)**. The second entry
is offered only after you applied a Retarget in this session; it is the design
as it was just before that Retarget, held in memory for the session (applying
another Retarget replaces it). It lets you judge an optimized, retargeted stone
against the stone you started with, each side in its own material. Opening
Compare again always starts on **Current Design**. The Optimize tab's own starting
design and its accept gate stay tied to the design the search started from; only the
inline comparison changes sides. The Retarget dialog's own comparison has no
such list.

### The Numbers Under the Pictures

Under the two stones the comparison shows a small table with the optical
figures of both sides, and a few sentences that say in words what changed.
This strip is available in the inline optimizer comparisons too, once both
sides are present.

The figures are measured *table up*, which means looking straight down at the
table, with each side in its *own material* (for Retarget, the *after* side uses
the target material) and under the **Grading tray** with a head shadow of 16°,
whatever the picture and the Lighting tab show. They are the same table-up figures as
the figures card (Chapter 5), the Trials table and the Angle Sweep, so the
numbers agree with theirs.

The figures describe a clear stone, polished except where you frosted it. When either side has Inclusions (Chapter 27), a Surface Finish or Abraded Edges (Chapter 26) or Play-of-Color (Chapter 28), the header of the window adds the line "Figures ignore ...", naming everything that is on for either side (Chapter 5, "What the Figures Ignore"). The pictures show the effects; the table does not count them.

| Figure | What it tells you | Better is |
| --- | --- | --- |
| **Brilliance** | The light that comes back through the stone to your eye | Higher |
| **Windowing** | The part of the face that is see-through | Lower |
| **Extinction** | The part of the face that reads dark | Lower |
| **Fire** | The light that comes back able to show a spectral color under a small lamp, in percent of the light on the face | Higher |
| **Scintillation** | How much a spot of the face changes between bright and dark when the stone rocks by 3° | Higher |
| **Contrast** | How strongly neighboring spots differ in lightness, 0 to 100. Pleochroma's own measure, not an AGS or GIA figure; a high value means a finely broken-up pattern, not a better grade (Chapter 32) | Higher |

For each figure the table shows the value before, the value after, the change, and
a word: *better*, *worse* or *same*. The change is green when it helps and red
when it hurts, and which way helps depends on the figure: less windowing is better,
more brilliance is better. Changes in brilliance, windowing, extinction and fire are
in *percentage points*. For example, brilliance rising from 62 % to 70 % is a gain
of 8 percentage points. Fire rising from 4.0 % to 4.6 % is a change of 0.6 percentage
points and reads "same". Scintillation and Contrast change in score points.

**What counts as the same.** Two stones are never measured to the last digit. The
measurement sends a grid of rays through the stone, so a facet edge sliding across a
few spots moves a figure a little without any difference you could see. A change at
or below its threshold reads "same".

| Figure | Reads "same" when it moved by no more than |
| --- | --- |
| Brilliance | 6 points |
| Windowing | 6 points |
| Extinction | 7.2 points |
| Scintillation | 5.3 points |
| Contrast | 5 points |
| Fire | the larger of 3.3 percentage points and 46 % of the before value |
| Yield | 0.1 percentage points |
| Tilt averages and windowing at small tilts | 2.6 points |

The tilt band applies to the reported averages and to windowing readings at 5°,
10°, 15° and 20°. The latter are shown in Design Paths (Chapter 31).

**The sentences.** They run from the most important change to the least: first brilliance,
windowing and extinction (*The after design is brighter face-up (+8 %) and shows
less windowing (−7 %).*), then fire and scintillation (for example, Fire rising from
4.0 % to 8.0 % gives "It also shows more fire (+4.0 %)."), then contrast ("The after
design has more contrast (+9)." or "has less contrast (−12)."), then the figures that
stayed the same ("Extinction is about the same.").
When nothing moved beyond its threshold the strip says "No clear optical
difference." If a side does not solve into a closed stone there is nothing to
measure, and the strip says which side it is. In the Compare to Baseline dialog the
same sentences appear under the title, with *the current design* as the subject.

**Zones (ASET-style).** Under the table a row of its own shows the stacked bar of Red,
Green, Blue and Dark for both sides (the left bar is before, the right bar after).
Dark is the sum of Leak and Lost for each side. The words show up to two of the
largest moves, each greater than 6.8 percentage points in either direction, with a
real minus sign and a middle dot, for example "Blue −12 · Dark +11". The row reads
"about the same" if no zone crosses the band. A one-line legend names the four colors
(Red, Green, Blue and Dark). The row gives the directions of the changes without a grade.
The zones and Contrast are defined in
Chapter 32. The window's footnote adds: "The zones
do not depend on the lighting." (Contrast is a figure of the light; the table rates it,
like the other figures, under the grading tray.)
A Retarget or Optimize that keeps brilliance can still lose contrast; the Contrast row
shows it.

**Tilt Average.** As soon as the strip shows, the comparison measures 181 tilt angles
along each of four axes. It traces the shared face-up view once, for a total of 721 views for each stone.
The full-range mean uses 724 equally weighted readings. It counts the shared face-up reading
once per axis. At ±30°, the mean uses 61 readings per axis, or 244 in all.
It runs in the background. The button **Cancel Tilt Average · ‹N› %** under the table shows
how far it is and stops it. Closing the window or opening another comparison stops it too. After a
Cancel, or when it stopped on an error, the button reads **Tilt Average** and measures
again. When it finishes,
a caption, "Tilt average to ±90°", and three rows under it are added (tilt brilliance,
windowing and extinction), and one more sentence, "Averaged over all tilts, ...".
Fire, scintillation and contrast are not part of a tilt sweep. Like every tilt curve,
these averages are scored under the Grading tray with a 16° head shadow, whatever the
picture shows, so they match the Tilt Performance dialog for the same stone. The
table-up rows above them are rated under the Grading tray with a 16° head shadow too.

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
and under the Grading tray, whatever the picture shows. It takes a few seconds. While it
runs, a row after Contrast reads "Pattern: measuring" and its button,
**Rate the Pattern**, is dimmed and reads "Rating...". When it ends, that row is replaced by
three rows with before, after, change and a word, like the others:

- **Viewer's reflection (center)**, the share of the center that mirrors the viewer (lower
  is better);
- **Static area (center)**, the share of the center that looks the same in every pose of
  the rock (lower is better);
- **Light mix (center)**, 0 to 100, how many directions the center returns light from
  (higher is better).

A move of 29.1 points or less in a pattern row reads "same". The comparison uses the
change before rounding the displayed numbers. A sentence above the maps says in words
what moved ("The pattern of the center is about the same." when nothing crossed the band), and a pair of maps of the face shows your two stones, with a
choice **Static When Rocked | Viewer's Reflection**: a cell is filled where the stone is
static when rocked, or where it shows the viewer's reflection table up. While the rating
runs, the place of the maps holds a frame with the line "The maps show when both sides are
rated." If the rating stops on an error, the row reads "Pattern: rating failed", a note
under the sentences says what happened, and **Rate the Pattern** tries again. The footnote
of the window names the lighting: "Table up under the grading tray,
head shadow 16°, each side in its own material.", "Tilt rows are means over four axes, tilted up to 90° each way.", "The
pattern rows and maps are rated table up and rocked by up to 6° under the grading tray."
and "The zones do not depend on the lighting." (The words *up to 90°* follow the Tilt Average
Range preference.)

## Tilt Curves: When a Computed Result Actually Persists

Two buttons of the command bar deal with tilt curves, both in the Advanced interface. **Tilt Chart** shows the curves of the open design, saved or not, and keeps nothing.

![The Tilt Performance dialog opened from the Diagram view.](../../../../assets/tilt_performance_cad.png)

**Tilt Batch...** computes the curves and keeps them in the library, where the performance filters read them (Chapter 2).
It needs a design that is saved in the library as it is open.
For a design without an entry in the library, or with unsaved changes, it says so and computes nothing: save the design first (Chapter 11).
An edit while the curves are computed stops nothing: the curves are those of the saved design, and the message says so.
Opening another design ends the run.

**Compute Tilt Curves** in the Library menu is different from the single-design button: it does
not show a result, it computes and saves the sweep of every design you chose.
With a remote coordinator configured and Live Compute including it, the batch
sends several designs to the remote at once (one request per design, so a
design's four axes are never split) — **Remote Lanes for Batches**, Chapter
10 — while your own computer works through the rest. A design the coordinator could
not sweep is computed on your own computer under **Local + Remote**. Under
**Remote Only** the batch ends and names the reason when the coordinator cannot be reached; what
is finished is kept, and the next run goes on from there.

## Looking at the Stone at One Tilt Angle

The curves always describe the finished stone, whatever step the Cut To slider shows. They are scored under one standard: the Grading tray at a fixed light position, with a head shadow of 16°. Your lighting, your Head Shadow setting and an HDR map never change them. So they agree with Optimize, with the curves the library keeps, with the tilt averages of the comparison and with the values printed on a tilt video.

Frosted facets scatter light, so a design with a frosted girdle or frosted tiers has other curves than the same design polished. Changing the frosting makes stored curves out of date, and the next batch measures them again.

Move the pointer over the chart to read the figures and see a small picture at that angle. Click the chart, or drag along it, to choose an angle; a line marks it. With the keyboard, Tab to the chart: Left and Right move by one degree, Home and End go to its ends. **Inspect This Angle** opens a larger picture of the chosen angle above the chart, and **Close Inspection** closes it.

The pictures show the stone under your own lighting. **Optical Diagnostics at Hovered Pose** colors them by where the light goes, scored like the curves; its Fire layer is not part of the curves. A line reads "Updating" while a picture is worked out, or says why there is none. The stone in the main picture never moves.

A positive and a negative tilt look at the stone from opposite sides of the axis.

## Exporting a Tilt Performance Video

The Tilt Performance dialog's **Export Tilt Video** section renders one
high-quality frame per swept angle (posed exactly like the dialog's own
hover preview), optionally overlays the swept brilliance/windowing/
extinction/angle values into each frame, then muxes the numbered PNG
sequence into an MP4 (or an animated GIF if `ffmpeg` is not on your PATH).
The MP4 and the PNG frames say which color space they are in. An animated GIF is
always sRGB. An MP4 needs the free program ffmpeg on the PATH. Without it the
section says so, and the video becomes an animated GIF with 256 colors; the PNG
frames then stay, with a README.txt that says how to make an MP4 from them.
**Tilt Video...** in the picture's **Export** menu or in the **Files & Downloads** place opens the
dialog, and so does **Tilt Chart** in the command palette (Ctrl+K). In the Advanced interface
**Tilt Chart** on the picture's toolbar and on the command bar opens it too.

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
and how many of them are rendered, and the time estimate counts only those. With
**Keep PNG Frames After Muxing** on, a repeated frame is a link to the first one where the drive allows it,
so it takes no extra space.

**Order of the axes.** No chip is clicked at first; the video then follows the chart's
axis. The axes play in the order you click them: the first one clicked plays first, the
second one second, and each clicked chip shows its place, such as *1 · 90°* and
*2 · 0°*. Click a chip again to take it out: the ones after it move up, so if you take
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
both off by default, so a video is the stone as designed on the lit tray.
**Stone Shadow** lets the stone cast its shadow and colored light onto the tray in every
frame, and **Tray Reflection** shows the stone mirrored in a glossy tray. The Lighting tab
decides how: the video uses its Stone Shadow settings and the strength of its Tray Reflection,
and a Tray Reflection that is Off there is drawn at 4 %. As in the Path-Traced picture, both need a studio
light with a backdrop; with an HDR map, As Lit, the Grading tray or "Contrast View (ASET-Style)" the video
is drawn without them. The stone itself is never posed in a video: a Stone Pose is left out
and the stone is tipped about its own axes as designed; only the shadow and the mirror image
are added. They also go to the coordinator. A video added to the queue keeps the choice,
and `pleochroma-cli tilt-video` draws what the job holds. The Start and End pictures do not show
the shadow or the mirror image.

**Start and End pictures.** Below the frame count the section draws the stone at the
Start and the End angle of every chosen axis, with the solid renderer and the same
camera, framing and picture shape as the video's frames. They update as you change
the angles, the axes or the resolution, so you can see which way a negative or a
positive angle tips the stone before rendering anything. They show the stone the
picture holds; the video itself always draws the finished gem.

The section opens with the settings you left it with, also after the program was
closed: the axes, Turn Stone 90°, Stone Shadow, Tray Reflection, the angle range and step, the frame rate, resolution,
samples, bounces, color space, transfer, the
folder-name template, the performance values on the frames and **Keep PNG Frames After Muxing**. Starting a video, adding it to the queue or closing
the dialog remembers them (the tilt video's *output defaults*, Chapter 33). The video is
saved in the same export folder as still pictures; **Change...** next to it picks
another one, and a folder chosen here is remembered for both. A line in the section
names the material the frames will be drawn in; during a "Preview As..." session the
amber **Previewing** badge appears there too (Chapter 6).

Every frame renders through the SAME compute setup as a still-image export
(Chapter 9): whichever local CPU / CPU+GPU / GPU mode you have chosen in
**Engines** on the **Render** tab (Advanced interface), plus the remote coordinator if one is configured. With a remote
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
with the rest of the app, the live picture pauses for the whole
video's duration — exactly as it does during a still-image export — and
resumes automatically once the video finishes, is cancelled, or fails.

A video always draws the finished gem, even while the picture's Cut To slider is on an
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

Cancelling a video deletes the frames it has rendered, unless **Keep PNG Frames After
Muxing** is on. If a video fails, its frames stay, and the message names their folder. A
video from the queue keeps its frames in both cases, so that it can continue.

Next to **Start Video Export** sits **Add to Queue**. It saves the video as a render
job instead of rendering it now. A queued video can be paused, and when you resume it,
it continues with its first missing frame in the same folder. See Chapter 23.

In the Simple interface (Chapter 17) the section hides Max Ray Bounces, Color Space, the remote
Transfer row and the folder-name template. They keep their saved values and still
apply, and the **Resolves to** line under the folder shows the name they produce.
When one of them is not at its default, the section says "Some advanced settings are
in use. Switch to Advanced to see them." Switch to Advanced to change them. The round **?** in the dialog's title bar opens the
manual page about the graph, and every chip and button in the dialog has a hover note.

### Optical Diagnostics in a Video

**Include Optical Diagnostics (4 Samples/Pixel)** is for the Path-Traced renderer. It adds the diagnostic layer to every frame, and a caption at the bottom that names the model. The performance values stay at the top. A file named `optical.txt` in the frame folder records the model, the material, the lighting and the sweep. Without the check box a video has no caption and no diagnostic layer.

A stopped video goes on with the frames that were made with the same settings. When the diagnostic settings or the sweep were changed, or diagnostics were switched on or off, all frames are drawn again into a new folder inside the video's folder, with an `optical.txt` of its own. The frames and the legend of before stay where they are.

## Stale Results

Retarget's held proposal and the Tilt Performance curves both carry a small
amber **Stale: Design Changed** badge whenever the result on screen no
longer matches what the design currently looks like:

- **Retarget:** badged the instant a further edit lands on top of an
  already-built proposal (Shift mode's own rebuild, or a finished Optimize
  search) — the table stays visible (it is still useful context), but the
  badge says plainly that it may no longer describe the design you are
  holding. Click **Recompute** on the badge to rebuild the proposal against
  the mode/crown/target controls exactly as they stand now, the same as
  changing any of those controls does.
- **Tilt curves:** badged whenever the geometry or material the
  curves were swept against has moved since the last sweep actually
  finished. The lighting does not count: the curves are always scored under
  the same standard. Click **Recompute** to sweep the curves again for the current
  stone and material.

Deep Solve and Optimize carry the identical badge and Recompute action in
their own panels and in the status strip's Details popup — see Chapter 8.
A clean Path-Traced picture that is older than the design has a banner of its own: "This picture is from before your last edit.", with a **Recompute** button that solves the design again.

## Next Steps

Chapter 35 covers Retarget in full; Chapter 8 covers Deep Solve's own comparison,
against the printed proportions; Chapter 11 covers Save and what it does to your library.
