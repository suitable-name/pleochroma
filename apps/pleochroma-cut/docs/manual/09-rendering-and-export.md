# 9. Rendering and Export

## What You Will Do

This chapter covers the two renderers, exporting a still picture (size,
samples, color space, file name, local or remote computation), the lighting a
design remembers, what the app does while the picture settles, and the optical
diagnostics that can be laid over it.

## Opening the Export Dialog

From the picture (Chapter 2), choose **Export**, then **Picture...**; the dialog
**Export High-Resolution Render** opens. (The **Export** menu of the picture
also holds **Tilt Video...**, **Cutting Sheet (PDF)...** and **Render Jobs...**, which
start what **Files & Downloads** and the File menu start; the Cutting Sheet entry
works while the editor's design is on the picture. While a picture is being exported,
the button reads "Exporting..." and shows the export's progress window again. While a
tilt video or a render job runs, the menu opens as usual; only **Start Export** in the
dialog waits.) The dialog has these sections.

![The Export dialog set to 4K, Rec.2020, Emerald, Local Only.](../../../../assets/emerald_export_settings_4k.png)

**Remembered settings.** The dialog opens with the settings of your last export: the
output size, sample count, bounces, color space, compute choice and transfer. Starting
an export, adding it to the queue or just closing the dialog remembers the values, so the
next dialog starts there, also after the program was closed. These are the *output defaults* of the side panel's **Render**
tab, which lists them (Chapter 33); the dialog's own controls are per-export
overrides on top of them. The Tilt Video export keeps its own set the same way, including
the angles, step, frame rate, axes and its other switches (Chapter 14).

In the Simple interface (Chapter 17) the dialog shows the output location and size, the
renderer and the samples. Color space, compute, transfer, bounces and the saved lighting
are hidden. They keep their values, and when one of them is not at its default the dialog
says "Some advanced settings are in use. Switch to Advanced to see them."

**Which material.** A line near the top of the dialog names the material the export
will use. It is the design's material, unless you are previewing another one (Chapter 6,
"Preview As...: Looking at Another Material"), in which case the amber **Previewing** badge appears there too and the
export uses the preview material. Press **Back to Design** in the badge to export the
design's own.

### Choose the Renderer

The picture of the Design place offers **Path-Traced** and **Ray-Traced** (and the flat
**Solid** view). Path-Traced is the
spectral model and accumulates samples. Ray-Traced is a deterministic RGB approximation:
one d-line refractive index, or three indices with **Fire**, with **Anti-Aliasing** set to
Off, 4×, 8× or 16×. The first tap is visible before the remaining taps finish. No denoiser
is used for Ray-Traced.

The export dialog has its own **Renderer** choice. Ray-Traced exports use rays at fixed places in every pixel and
Fire in place of the Path-Traced sample count. Local CPU, supported GPU and
remote computation honor that choice; the engine and options are frozen in queued jobs.
Changing engines starts a new accumulation. Path-Traced starts over with spectral samples, and Ray-Traced starts over with rays at fixed places in every pixel.

Ray-Traced approximates frost, omits polarization, birefringent doubling,
inclusion haze, edge rounding, oriented inclusions, surface finish, abraded edges and play-of-color, and drops paths beyond the bounce
cap. Its body color follows the material's absorption spectrum in 10 nm bands over each
light path's full length inside the stone, so a colored stone deepens with depth as it
does in Path-Traced; the ordinary and extraordinary rays share the light evenly instead of
being traced as two polarized rays. Optical metrics, tilt curves and diagnostics
keep their own calculation; choosing Ray-Traced does not change it.
The sampling, convergence and denoise descriptions below refer to Path-Traced.

Color patterns (Chapter 29), the zones of different colors in a custom material,
render in every picture view: Path-Traced, Ray-Traced, Solid + Path-Traced and Solid + Ray-Traced
(Solid selected over either view), exports, render jobs and workers that support zoning.
Ray-Traced renders the zones on the processor; the Solid view alone shows a flat color.

### Stone Shadow

"Stone Shadow" follows the scene's lighting into still exports and saved-lighting
fan-outs. Before tracing, the line above the bar says "Computing the stone shadow..."
with a percentage of its own; this Final quality precompute can be canceled. The bar
and the time left start with the samples. The coordinator builds the same map itself;
no map crosses the connection. Spectral GPU rendering uses
the megakernel when supported and otherwise falls back to CPU. Tilt views never show
the stone shadow; a tilt video draws it only when its **Stone Shadow** switch is on
(Chapter 14).

### Tray Reflection

"Tray Reflection" turns the tray under the stone into a glossy surface. Its slider runs from
0 % (off, the default) to 100 %, and the value is the surface's reflectance looking straight
at it. About 4 % looks like black acrylic or glass: with the Black backdrop it gives the
classic jewelry-photo look. 100 % is a mirror. The more glancing the view, the more the
surface reflects, as a real glossy surface does. What it does not reflect is the ordinary
tray, the matte paper, including the Stone Shadow when that is on.

The reflection is traced for real. The stone appears mirrored in the surface, and light
reaches the pavilion from below. The surface is perfectly smooth, unpolarized and endless,
like the tray itself, and it lies where the Stone Shadow's tray lies, at the culet. The
shadow map does not include the mirror's own reflected light, and Ray-Traced facets with a
frosted finish do not see it.

It has the Stone Shadow's scope: a studio light with a backdrop. With an HDR map, As Lit,
the Grading tray or "Contrast View (ASET-Style)" the row is dimmed and shows the Stone
Shadow row's notes ("not with HDR", "needs a backdrop", "not with this light"); a stone
that is not closed gives "Tray reflection needs a closed, nondegenerate stone." It works together with the Stone Shadow, and both can be on.
It follows the scene's lighting into still exports and saved-lighting fan-outs, and the
coordinator builds the mirror itself from one number.
Spectral GPU rendering uses the graphics card when it can run the reflection and otherwise
says "Tray reflection is traced on the CPU on this graphics card."; Ray-Traced GPU rendering
always shows it. Tilt views
do not show the reflection ("Tilt views do not show the tray reflection."); a tilt video draws
it only when its **Tray Reflection** switch is on (Chapter 14).

### Stone Pose

An export, an extra preset image and a queued job draw the stone in the *Stone Pose* the
picture shows (Chapter 2): the same tilt, turn and spin, with the shadow and the
mirror image that go with it. This holds when the export is started from the picture's
Export menu or the Tiers tab, so a posed export matches the picture beside it. When the stone is posed, the dialog
shows the line "Stone Pose: tilt 75°, turn 20°, spin 0°" (with the actual angles), and a queued
job's row in the render queue carries the same line. A job keeps its pose (Chapter 23).
The coordinator draws the same pose. Tilt videos always show the stone as
designed, and an export with **Include Optical Diagnostics (4 Samples/Pixel)** is refused while the stone is
posed (below).

### Output Location

A read-only field shows the folder your image will be saved to (or
"Chosen on first export..." if you have never exported before), with a
**Change...** button that opens a normal folder picker. The app only asks
once; after that it remembers your choice.

Below it, a **Filename Template** field lets you build the exported file's
name out of placeholders. Typing any of the following into the field
inserts that piece of information at that spot (in the Advanced interface the
dialog lists them under the field):

```
{design} {designer} {shape} {material} {ri} {width} {height} {spp}
{bounces} {colorspace} {preset} {lighting} {yaw} {pitch} {distance}
{exposure} {date} {time} {timestamp}
```

`{date}` and `{time}` are the date and time on this computer's clock when the
export starts. `{timestamp}` is a plain count of seconds that is different for
every export.

For the design open in the editor, `{design}` is its name in the title row
without the file extension. `{designer}`, `{shape}` and `{ri}` are what its
cutting sheet prints. For a library design they come from the library.

The default template is `gem_export_{material}_{width}x{height}_{spp}spp_{timestamp}`.
`.png` is added automatically if you don't type it yourself, and if a file
of that name already exists, the app adds `(2)`, `(3)`, and so on rather
than overwriting anything.

### Output Size

Choose **1080p**, **4K**, or **Custom** (16–8192 pixels per side, entered
directly).

### Color Space

This choice is in the Advanced interface. Choose **sRGB** (the default, and what almost every viewer expects),
**Display P3**, or **Rec.2020**. The latter two are wider-gamut options and
carry an embedded color profile, so a viewer that understands it displays
the extra color range correctly rather than looking washed out or overly
saturated.

### Compute

This choice is in the Advanced interface. Choose **Local Only**, **Remote Only**, or **Local + Remote**. If a usable
coordinator is set up and reachable, **Local + Remote** is selected for you;
otherwise the two choices are grayed out with the reason underneath (see
Chapter 10 for what those reasons mean and how to fix them).

### Transfer

This choice is in the Advanced interface. Shown once the coordinator is available and Compute includes it: **Full Data**
(its raw samples are merged with your own) or **Final Picture
Only** (it renders and tone-maps the whole image and sends one
finished PNG, much less data than Full Data). With **Compute** on **Local +
Remote**, your own CPU/GPU is not left idle even on Final Picture Only: the
switch **Final-Picture Exports: This Machine Renders a Share Too** in the
**Compute** card of the **Render** tab (on by default), traces a share of the samples locally and uploads it for
the coordinator to fold in before tone-mapping — turn it off if you'd
rather this machine sit out the export. The starting choice for Transfer
itself is the coordinator's own default ("Export Transfer (Default)" in the
Remote Coordinator form); see Chapter 10, "Transfer: Full Data or Final
Picture". The tilt video's export section has the same row.

With **Full Data**, the export does not hand the coordinator its whole share in one
go. It cuts the samples into requests and sizes each from the speed the
coordinator has shown so far: about 22 seconds of work per request for a single
worker, and up to about 90 seconds for a coordinator, which splits every
request across its own renderer and its joined workers and keeps them all
busy (one request never carries more than 65,536 samples, so a very fast
coordinator simply gets full-size requests back to back). The first request is a
short timing probe. For a coordinator the speed is measured over the whole
request, connection, upload and result transfer included, so the probe reads
low and the sizes settle on what the link and the coordinator really deliver
within a few requests.

### Max Ray Bounces

This choice is in the Advanced interface. The same rung ladder as the live view (4/8/12/24/64/128), for this export only — it
starts at your last export's choice and is independent of the live view's bounce
count. At 64 or 128, a note reminds
you this is noticeably slower on GPU hardware than on CPU.

### Sample Count

The **Sample Count (Higher = Slower, Smoother)** slider runs from 8 up to 32768 samples
per pixel; each step doubles the count (and the time). Higher counts mean a
smoother, less noisy image at the cost of render time. At 16384 and 32768
samples the dialog warns: "Very high sample counts can take hours to render,
especially at large output sizes."

### Exit Collection

The app renders a stone with exit collection. Instead of following each sample down one
randomly chosen branch at every surface, it gathers the light of the paths that leave the
stone, so the same number of samples gives a cleaner picture. With a fixed number of samples
a render takes somewhat longer per sample, and the picture is much cleaner. There is nothing
to switch on or off, and the coordinator and its workers use it too (Chapter 10).

Some frames fall back to the classic estimator, which picks one branch at random at each
surface. The app does this by itself, for that frame only, where exit collection does not
apply: with an HDR map as the light, with Daylight + Sun, for a stone with tools, for a
rough or ground surface, and with Tray Reflection. These frames
are noisier at the same samples.

### Instant Lighting Changes

A Ray-Traced view that has stood still and finished can keep the stone's light paths in
memory. Changing the lighting, the light direction or the exposure then re-lights the stone
at once instead of tracing it again. Tick **Instant Lighting Changes in the Ray-Traced View**
in Preferences (Chapter 17). The re-lit stone follows the physics of the Path-Traced
renderer, so it can differ slightly from the Ray-Traced look, and the background is still
drawn by the Ray-Traced renderer. While the Stone Shadow or the Tray Reflection is drawn, or the
coordinator takes part in the live view, the view is traced again. Exports are not affected.

### Also Render with Saved Lighting

This choice is in the Advanced interface. If you have saved lighting that is marked as usable for export (the **Lighting**
tab, Chapter 33), you can tick any number of them here to render one
extra image per ticked lighting alongside your current view. Each extra image uses
that saved lighting's whole look: rig, light direction, exposure, surface glare,
backdrop (the lit tray under the stone), head shadow and HDR map (a lighting saved without a map renders without one).
Export time multiplies with how many you select. A lighting that uses an HDR
map is marked "HDR".

### While It Renders

A small live picture updates roughly twice a second so you can judge
composition and how far along the image is — this preview is always shown
in ordinary sRGB regardless of which color space you chose for the final
file, so do not judge final color from it. A progress bar and percentage
track completion; **Cancel Export** stops the job early (files already finished are
kept). **Run in Background** closes the dialog and leaves the export running: the
header's export indicator shows its progress, and clicking it opens the dialog again.
Escape, the × and a click beside the dialog do the same.
When no export is running the footer offers **Close**, **Add to Queue** and
**Start Export**.

### Add to Queue

Next to **Start Export** sits **Add to Queue**. It does not render anything now.
It saves your settings and a frozen copy of the stone as a render job, to be
rendered later, one job at a time, from **File > Render Jobs...**. **Start Export**
renders at once.

With presets ticked, each picture becomes its own job. Jobs are kept in your
library and can be paused, resumed and exported as a script. See Chapter 23.

A job you have queued is not final. Change its compute, size, samples, material, file
name and more later with **Edit...** in the Render Jobs window (Chapter 23), and load
its view back onto the picture with **Load Job View**. The picture then shows the job's
view, and the Tiers tab a read-only list with **Back to My View**. The export dialog itself
never changes a queued job.

### Which Stone Is Drawn

An export always draws the *finished* gem. The picture's Cut To slider (Chapter 13)
can show the stone part-way through the cutting, and the traced picture follows it
(a badge over the picture says so and has a **Show Finished** button), but that is only
for looking. The high-resolution export, the extra preset images, the tilt video, the
tilt curves and their hover pictures, and every render the coordinator does for an
export all draw the whole design, even while the slider is on an earlier step. The live
picture, including the part the coordinator traces for it, keeps following the slider.

An export draws the stone from the live view's camera, framing included: a stone you moved
within the picture (Chapter 2) keeps its place there, in the tilt video and in a queued job
too. A picture of another shape keeps the stone's distance from the center, measured in
picture heights, so in a narrower picture a stone moved far to one side can reach the edge.

## The Stone's Color in a Render

You can show a stone in another color without making a custom material. The design's own
color is set in the **Stone** tab's **COLOR** tiles, announced as Body Color (Chapter 6): **Default** (the
material's own color, Material Default), the color variants of the material and your own saved variants
(Chapter 6, "Color Variants and Pleochroism"), nine ready-made colors (Clear, Blue, Red,
Green, Violet, Yellow, Pink, Teal and Amber) for a material that has one color in every
direction, and the **Custom** tile, which opens the color editor (Chapter 6, Color) so you
can choose any color, one for each direction of a birefringent crystal. That is always the
design's own color: one undo step, and the design counts as changed.

The **Color** control (a pill with a color dot, in the Stone tab) offers the same list. For the design open in the editor, a pick becomes the design's own color; the control
then shows the variant's own name and swatch (for example *Rubellite*, or "Custom Color") instead of
"Material Default". A pleochroic material lists no generic presets there either, and a stone
with a single color on such a material shows a **Legacy** row with the note "Legacy Color:
No Pleochroism. Pick a variant or a Custom Color to set a color for each direction." The
Custom Color row opens the same per-direction editor as the Stone tab, for the design and
for a view-only color.

Two situations let you try a color without touching a design. In both, the color is a
view-only choice:

- While previewing another material (Chapter 6, "Preview As...: Looking at Another Material"), the **Preview Color**
  control in the Stone tab changes only the picture. **Back to Design** clears it.
- **A library design you are only browsing.** The Stone tab's **Color** changes this view
  only. The library design is never changed, and the app remembers the choice the next
  time it starts. Pick **Material Default** to clear it.

Whatever color the view shows is the color everything rendered from it uses: the live
picture, the metrics beside it, the tilt curves, high-resolution exports (including the
extra saved-lighting images), the tilt video, and renders done by the coordinator. So an
export always matches the picture you were looking at.

A few details:

- The control is grayed out for a material that defines its own color (a custom material
  whose color comes from a physical recipe). Its hover note says so. If a color override
  was already set when you chose such a material, it still wins until you set it back to
  "Material Default".
- A custom color is matched to the closest color the material model can show, so the
  result can differ a little from the exact color you picked. The button reads
  "Matching..." for a moment while that happens.
- A color is a what-if: the stone keeps its material's refractive index and dispersion,
  and a variant or a per-direction Custom Color keeps the material's pleochroism, one color
  for each direction of the crystal. Only a one-color material (and a single color, shown
  as "Legacy Color: No Pleochroism" on a pleochroic material) absorbs evenly in every direction.
- A custom color shows as the **Custom** tile of the Stone tab's COLOR section, and choosing the **Default** tile (Material
  Default) puts the material's own color back. Undo brings the custom color back.

## Stone Effects and Width in a Render

The stone's width and its four material effects (Inclusion Haze, Crystal Axis,
Frosted Girdle, Edge Rounding) belong to the design (Chapter 33, the Stone tab). Every
render uses the open design's values: the live picture, exports, saved-lighting images,
the tilt video and render jobs. A render job freezes them with the stone, so a queued
job renders the way the stone looked when you queued it, whatever you change afterwards. Inclusions, Surface Finish, Abraded Edges and Play-of-Color (Chapters 26 to 28) belong to the design in the same way. Your Faceting Machine preference, which gives the scratch direction of a polish (Chapter 17), is frozen into a queued job with the stone.
A library design you are only browsing is drawn with the girdle width its design file
sets (the default width of 7 mm when it sets none) and no effects, unless you set
view-only effects in the Stone tab. The library's preview images and tilt curves use
that same width, and the material the design file names, so a design looks the same in
its preview image, its tilt curves, the detail view and an export (Chapter 2).

## Lighting That a Design Remembers

A design can remember the lighting you like for it. The lighting is kept in your
library on this computer, never in the design file, so copying the file does not
copy it and saving never changes it.

To save it, set the lighting up the way you want in the live view, then open the
**Lighting** tab of the side panel and look for the section
**Lighting This Design Opens With**. Press **Use This Lighting for This Design**. This
saves the lighting rig, the light's position and height, the exposure, the surface
glare, the head shadow, the backdrop (a lit tray) and, if one is loaded, the HDR map. It
does not save the camera. The button is
grayed out until a design is open (a new design, a file you opened, or a design you
loaded from the library), and the line above it says so.

Press the button again at any time to replace what is saved. **Forget for This
Design** removes it and brings your normal lighting back.

When you open a design that has saved lighting in the editor (Open, Open Recent,
a click on a library design, Load Selected or New), the live view uses it and a note says "Using this design's
saved lighting." When you then open a design that has none, the note says "Back to
your normal lighting." and the lighting you had before comes back. The saved
lighting never changes your normal lighting. A library design shown view-only
(Chapter 3) does not apply it.

**Why a view-only row does not apply it.** A row that is on the picture without being
opened for editing is only a preview. It is drawn under the lighting you have set, not
under that design's saved lighting, so you can compare designs under one lighting. The
saved lighting comes back when the design is opened for editing, because that is when
you are working on it, and it is keyed by that design's id.

A few details:

- While a design's own lighting is showing, you can still move the light, change
  the exposure or pick another lighting. Those changes last until you open another
  design. Press **Use This Lighting for This Design** to keep them.
- Applying one of your entries under **SAVED LIGHTINGS** counts as choosing your normal
  lighting, so it stays when you open other designs. The design keeps the lighting
  it saved.
- If the saved lighting uses a lighting rig the app does not have,
  the app tells you once and uses your normal lighting. If the saved HDR
  map file has moved or cannot be read, the rest of the lighting is
  used, the current HDR map is kept, and the app tells you why.
- A large HDR map takes a moment to load when the design opens, and when the library
  is busy (an import is running, say) the saved lighting itself can take a moment to
  be read. If you load or clear an HDR map yourself in either moment, your choice
  wins: the saved map does not replace it, and **Use This Lighting for This Design**
  saves the map you chose. The rest of the saved lighting is still applied.
- The saved lighting belongs to the design's id, which Chapter 11 explains. A file
  that has never been saved gets the same id each time you open it, so it finds its
  lighting again.

## Custom Materials on the Coordinator

The coordinator receives the whole material with every request, not just its name. For
a custom material that includes its **dispersion**: the Sellmeier or Cauchy
coefficients you typed in the Material Editor (Chapter 29, "Dispersion Coefficients (Sellmeier and Cauchy)"). It therefore traces
the same color play you see on your own computer, and nothing has to be installed or
configured there for it.

## How the Picture Settles While You Work

While you are dragging the camera or the light, the app is not trying to
produce a polished picture — it draws a cheap, rough local preview so
movement stays responsive. The moment you stop moving (about a quarter of a
second of no input: the app polls the pose every 100 ms and waits for a
250 ms pose-settle debounce), if a coordinator is set up, the app starts a
fresh settled image and brings the coordinator in — nothing from the rough local
sketch is mixed into it. A scene or settings change while the image is settled
starts a fresh settled image on its own once the scene has been unchanged for
600 ms. With **Local + Remote** under **Live view runs on** (the
**Compute** card of the **Render** tab, Advanced interface) your own
computer and the coordinator both keep adding samples to that one image until
together they reach **Target Samples**; with **Remote Only** the coordinator does
all of it. It sends back updates every *cadence* interval (half a
second by default), always sending at least a small update at least once
every two seconds even if there's nothing new worth showing. With **Live Transfer** (Advanced
interface) on **Final Picture (Denoised)** (Chapter 10) it instead sends finished, denoised pictures of the
whole image and your own computer pauses (Chapter 10). If you grab the camera
again before it finishes, the app throws away the in-progress settled image
and drops straight back to the cheap local preview — the moving preview and
the settled image never blend.

An HDR map goes to the coordinator only if it reports that
it can render HDR scenes (Chapter 10); otherwise the live view and exports
render that scene on your own computer, with a one-time note.

In the Advanced interface the row **While moving** on the **Render** tab (Off, Half or
Quarter) sets how coarse that preview is: a smaller fraction renders faster but
looks blockier while you are actively orbiting or panning.

## When the Coordinator Is Silent

If you see a message like "The coordinator failed (the coordinator was silent for ‹time›)", it
means the app sent the coordinator something to compute and heard
nothing back — not even a routine status update — for the stated number of
seconds. For an ordinary render this limit is 8 seconds; for the very
first response after starting a fresh job it is more generous, 30 seconds,
to allow for a slow warm-up on a busy or cold machine. A picture that is still
arriving is not counted as silence, as long as it comes faster than 256 KiB per
second.

This is not necessarily a sign of anything broken. With **Local + Remote**
selected, the app automatically falls back to finishing the work locally
and tells you it happened — you do not lose the samples the coordinator
had already completed. With **Remote Only** selected, the live view and a
still or video export differ. The live view goes on rendering on this
computer and says so once. It tries the coordinator again when you move the
picture, at most once a minute while it does not answer. A still or a video
sends the lost part again, up to 5 times
in a row with growing pauses. Only then does it fail with the reason; switch
to **Local + Remote** or **Local Only** and try again.

If this keeps happening, check that the coordinator's computer is turned on,
reachable on your network, and that its program is still
running (Chapter 10).

## Optical Diagnostics

With the Path-Traced view on, choose **Diagnostics** on the picture's toolbar, then **Enable Optical Diagnostics**. A separate layer, worked out from the light paths, then lies over the picture. It works for pictures from the processor, the graphics card and the coordinator, and it follows the step of the **Cut To** slider. It is off at first, and it changes neither the picture under it nor the figures, the denoising or the preview images.

Start with one layer. Cyan diagonal lines show **Windowing (/)**, magenta crosses show **Extinction (X)**, and green dots show **Brilliance (Dots)**, drawn in shades: the more light comes back through the stone on a spot of the picture, the stronger the dots. Select several to mix their colors. Gold stipple is **Fire (Dispersion Potential)**, independent of the three base fractions. Opacity starts at 45%; **Reset to 45%** restores it. **Diagnostic Map on Neutral Stone** replaces unselected stone regions with neutral gray. The interface high-contrast preference also selects brighter diagnostic colors. Patterns and text identify effects without relying on hue.

The legend reports *visible-area diagnostic shares*: count divided by samples that hit the stone. A sample that cannot be classed is counted as **Unknown** and stays in that denominator. Silhouette alpha follows hit coverage; misses stay transparent. The figures card counts spots of the face along one line of sight, while the map counts samples of the picture, each seen from its own pixel, so their percentages can differ. The classes are shares of the samples; the shade of the Brilliance layer is energy. The summary line names the shares of Windowing (W), Extinction (E), Brilliance (B) and Unknown, then the Brilliance and Glare energy: the light the samples send you through the stone and off its surface. A map without energies reads "Energies Not Available" and draws no Brilliance layer.

The classes follow the rules of the figures card (Chapter 32), under the lighting of the picture. **Windowing** is a sample with at least half of its light leaking through the pavilion. **Brilliance** is a sample whose light through the stone makes it at least as bright as middle gray. **Extinction** is every darker sample that is no window, also one that is dark because of your own head's shadow. Each light path is followed until less than a thousandth of its light is left. A limit or an unsolved crossing can stop it earlier; that light is Unresolved.

**Fire (Dispersion Potential)** shows where the light that comes back through the stone spreads into colors. For each sample the program takes the path that brings the most light through the stone and follows it at 420 nm and at 620 nm. The value of a pixel is the angle between the two directions, averaged over its samples on the stone; a sample whose two paths cannot be paired adds nothing. The gold stipple starts at a spread of 0.38° and is full at 1.222°. It has no per-image normalization, and a material without dispersion shows none. Fire is dispersion potential, not a measurement of every colored flash in the spectral picture.

Scintillation is a fifth, separate checkbox. Violet diamonds show how much each pixel changes in lightness over a rock of 3° to four sides. The pixel's center ray is read at the view itself and at the view turned by 3° up, down, left and right, with the light and your head where they are, and the lightness of the darkest of the five is taken from that of the brightest, as the card's Scintillation does for a spot (Chapter 32). The result is a fixed 0 to 100 scale (no per-image normalization) drawn as the diamonds' opacity, and it is traced only while the checkbox is on. The summary line then adds "Visible-Area Scintillation (Map)", which is not the card's Scintillation value: the card takes spots of the face along one line of sight, this map samples of the picture, each from its own pixel. Hovering a pixel reads its index. Exported stills, videos and job files carry the choice, and the companion legend gains a line naming it.

Two more layers show the pattern of the face, the same ones Design Paths reads (Chapter 31, "What the App Sees"). They are rated, not traced from your view: the stone is traced table up and rocked by up to 6° in two directions, on points fixed to the stone, under the Grading tray, and each pixel of the picture looks up the point its ray enters through. The panel has one row with two toggles: **Static When Rocked (Hatched)**, where the stone looks the same in every pose of the rock (magenta hatching: "the same lit or dark state in every pose of the rock"), and **Viewer's Reflection**, where the stone shows the viewer's own reflection table up (cyan fill). Under the row a caption reads "Rated table up under the grading tray, rocked by up to 6°. Not this view's light." Both layers need a look at the design: until one is made the row shows the button **Look at This Design** (with "Takes a few seconds. Rated under the grading tray.") in place of the toggles, and a design edit switches the layers off and brings the button back. Nothing looks at the design in the background, and the button needs Optical Diagnostics to be enabled. A look works under every lighting and in a Stone Pose, also where the map itself is unavailable; the layers are drawn again as soon as the map is. Without a solved design the line under the button reads "There is no solved stone to look at. Solve the design first." The layers are drawn from above the girdle only; with the camera below it the panel says "Shown from above the girdle only." and the picture carries the line "Rock layers: shown from above the girdle only." The same two maps, table up and without hatching, are in the detail page of a path and in Compare.

Turning the stone hides the layer. When the view rests, a coarse draft appears and a finer map replaces it; the status line gives its grid and samples. Changing the opacity or the layers reuses the map; switching on Fire or Scintillation for the first time traces them. **Refresh Diagnostic Map** makes the map of a paused view again. The **Solid** view alone has no diagnostics: its hatching marks facets below the critical angle. The Contrast view has colors of its own, so the layer is not available there.

Point at the stone with the panel open to read, for that spot, the shares of the classes, the Brilliance and the Glare energy, how many samples could be measured for Fire, the facet where the light enters and the one where it leaves, the number of reflections and why the path ended. At an edge one pixel can hold several facets. A facet is named by its tier while the map belongs to the stone on screen, otherwise by its number.

These are geometric diagnostics. Persistent notices name what the analytical model does not reproduce: body absorption, color zoning, scattering and edge rounding. Under a studio light or an HDR map the shadow of your head is the standard cone. When the material cannot be found, the design is not solved or a number cannot be used, the panel says so and shows no map.

### Diagnostic Exports

Still exports stay clean unless **Include Optical Diagnostics (4 Samples/Pixel)** is checked. The layers, the opacity and the colors are then frozen with the export, its extra saved-lighting pictures and a queued job. The map is traced again at the size of the finished picture, with four samples for every pixel, and laid over that picture; the result is the same whatever the number of processor cores. While it runs, the progress bar fills a second time (the first half is the picture itself) and the line above the bar says "Tracing Optical Diagnostics". Beside the PNG stands a text file whose name ends in `.optical.txt`: it records the model, the pose, the material, the lighting, the layers with their units, the samples and the limits. It is written after the PNG, so a failed picture leaves no such file. The color space of the export holds for the layers too, and a transparent background stays transparent.

An export that cannot produce a diagnostic pass is refused before anything renders: ASET lighting without an HDR map, a stone without facets, or no layer (Scintillation counts as one) and no **Diagnostic Map on Neutral Stone** selected. A posed stone is refused too, with "Optical Diagnostics cannot be combined with a Stone Pose": reset the pose or leave that box off. So is a picture too small to hold the whole legend; the message names the size it needs. The same check covers every extra saved-lighting picture, queued jobs and job files run from the command line (which fail as an input problem).

The built-in **Optical Diagnostics at a Viewing Angle** tutorial demonstrates enabling, choosing effects, orbiting, reading a region and explicitly exporting with the legend.

## Next Steps

Continue to Chapter 10 to set up a coordinator and to troubleshoot it, or
Chapter 11 to understand the app's save formats. Chapter 23 shows how to
collect exports as render jobs and render them one after another.
