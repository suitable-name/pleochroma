# 33. The Side Panel

## What You Will Do

- Open and fold the side panel.
- Give the design its material, color, width and effects.
- Set the light and the render options.

The design's tiers, the stone, its light and the technical render options live in
one *side panel*, the panel on the right-hand side of the Design place, with four tabs:

| Tab | What it holds |
|---|---|
| **Tiers** | The editor: the command bar, the Design Settings panel, the tier table and the inspector (Chapters 3 to 8). While the picture shows a library design instead of the editor's own, the tab holds that design's steps as a read-only list |
| **Stone** | The design's material and color, the girdle width, and the stone's render effects |
| **Lighting** | The lighting rig, the main light (dome, exposure), the surroundings (backdrop, Stone Shadow, Tray Reflection, HDR map), the viewer (glare, head shadow), saved lightings and this design's lighting |
| **Render** | Quality presets (Draft, Balanced, High, Custom), live-view details and compute, the Ray-Traced view, library preview images, and where exports start from |

The four tabs are a segment at the top of the panel (**Tiers**, **Stone**, **Lighting**,
**Render**). A screen reader calls the last one Render & Output.

Open a tab from any of these places; they all lead to the same panel:

- The segment at the top of the panel, and the four buttons of the *rail* the folded
  panel leaves (tiers, stone, lighting, render); the rail lights the open tab's button.
  The fold button at the right end of the panel's header ("Fold the panel away to its
  rail: the picture takes the room") puts the panel on the rail, and a press on a rail
  button unfolds it on that tab.
- The **View** menu: **Stone Properties...**, **Lighting & Environment...**, **Render &
  Output...**, and **Show the Side Panel** (which reads **Fold the Side Panel
  Away** while the panel is open).
- The keyboard: **Ctrl+Alt+1**, **Ctrl+Alt+2**, **Ctrl+Alt+3** open Stone, Lighting
  and Render; **Ctrl+E** folds and unfolds the panel (Appendix B).
- The command palette (Chapter 19): "Stone Properties...", "Lighting & Environment..." and
  "Render & Output...". The "Render Settings..." entry is an alias that opens the
  **Render** tab.

The panel belongs to the Design place, so the same controls are within reach while you
cut. Which tab is open, and whether the panel is folded, is remembered for the next
start; the first start opens the panel on Tiers. The
Tiers tab keeps the width you drag it to (600 to 1000 pixels); the Stone, Lighting
and Render tabs are 360 pixels wide, so the picture stays large while the stone is looked
at; a folded panel is a 40 pixel rail. Where the window is too narrow for the library, the picture and the
panel together, the library folds itself to its rail and comes back when the window is
wide enough for all of them (a library you folded yourself stays folded); the library
unfolds again whenever you click into its search box. In a narrow window the panel
lies under the picture at the full width, and in a window under 700 pixels high the
**3D View | Tier Editor** switch shows one of the two (Chapter 3). F1 with the panel open
opens the manual at the section of the tab that shows. The round **?** in the header
of the Stone, Lighting and Render tabs opens that tab's section of the manual.

At the foot of each tab, **Reset This Tab** (a quiet link) asks for confirmation (press it once and it reads
"Reset ‹tab›?", then **Confirm**, or **Cancel**). It puts back the defaults of that tab
only:

- **Stone** resets only the stone's render effects (below). It never touches the
  material, the color or the width, because those are edits of the design you can undo.
- **Lighting** returns to the default rig, light direction, exposure, glare,
  head shadow and backdrop, and drops a loaded HDR map. Saved lightings are kept.
- **Render** puts the quality preset, the live-view, compute and preview image values and the
  output defaults back.

The gestures card and the folded or open state of the figures card and of the tab cards
are not reset by Reset This Tab.

## The Stone Tab

The design is the single source of truth for the stone. Everything here applies at once
and, except where it says otherwise, is saved in the design and can be undone.

![The Stone tab of the side panel.](../../../../assets/parameters_stone.png)

**Material and color.** The tab opens with an identity card: the material's name with its
family line under it, and a **...** menu (announced as Material Menu) holding **RI Override**,
**New/Edit Material...**, **Material Reference...** and, while a preview runs, **Preview
Color**. Under the name, chips give the material's facts, in this order: **RI** (the
effective refractive index; a click on it opens the **RI Override** in the Advanced
interface), **Critical** (the critical angle), **Dispersion** (B–G), **SG** (specific
gravity), **Mohs** (hardness) and **Toughness** with its grade (for example "Toughness
Poor" for a topaz).
A chip is left out when no source gives its value, never filled with "Not recorded". The
card's *cleavage line* follows: "Cleavage: ..." in muted text, and in amber with a
warning mark when the cleavage is a cutting risk (perfect, good or distinct). A custom
material with no gem data shows "No gem data yet — add it in the Material Editor" there,
and the link opens the editor. At the card's foot the **Material Details...** button opens
the Material Reference window on this material, for care, fracture, sources, the weight and
the curves (Chapter 6). Below the card
are the **Material** combo ("(none)", then one alphabetical list of the built-in and your own materials, then "Custom RI...") and,
in the Advanced interface, **Preview As...**, then the body color as a list of tiles (one per color of the
material; a stone with two body colors shows split tiles) plus a **Custom** tile that
opens the tone/saturation/hue editor, and the Color Pattern card.
The effects sit in cards that fold (Crystal Axis, Girdle & Edges, Clarity, Play-of-Color
or Schiller); each card remembers whether it was open.
Choosing a material or color is an undoable edit of the design; the Design
Settings panel of the Tiers tab shows the same material as a compact read-only chip with an **Edit in
Stone Tab** link. Chapter 6 explains what the material changes and what it does not.

**Preview As...** (Advanced interface) A second combo that shows the stone in another material *without
changing the design*. While you preview, the picture, exports and tilt videos use the
preview material, and a persistent amber badge says so in the Stone tab, on the picture,
in the Design Settings panel and in the Export and Tilt Video dialogs: "Previewing
‹material›: not the design's material". **Back to Design** ends it. A preview never starts by itself, and
no other control can leave the view on a material different from the design's: choosing
a material in the Material combo edits the design (and an undo step), it does not start
a preview, and while a preview is on the design's own edits are still made to the
design. While previewing, a **Preview Color** control tries a color on the preview
material (view only). **Save & Apply** in the material editor and a color taken from the
Rough Planner are explicit changes of the design's material: each is one undo step and
ends a running preview. A preview that is running keeps its badge, with **Back to
Design**, on the picture in both interfaces.

**Library designs.** When the picture shows a library design you are only
browsing and the editor's design is not on it, there is no design material to change. The tab then shows the name of
the material the stone is drawn in, marked **View only**, and offers a **Material**
and a **Color** for the view alone, remembered as
your preference for library designs and never saved with the design. The stone is
shown at the girdle width its design file sets, or at the default 7 mm when the file
sets none, and the effects below start from the defaults and are marked
**Not saved**. Open the design for editing (a click on its card does it
when nothing can be lost) and its own values return.

**Girdle Width (mm).** One field, the stone's width across the girdle (the short side of a
long outline), saved in the design with undo. The Preform tab's
**Girdle Width** is the very same value, so editing either field changes both, and a
refresh of the design never overwrites a number you are still typing. Press Enter (or
leave the field) to apply; the Preform tab's field applies the same way, on Enter or
when you leave it. You can type arithmetic such as `6.5+0.25`. A blank field
means "not set": the tab then says "Not set in the design: colors are shown for 7 mm".
The note under the field says where things stand: "Saved in the design: ‹width› mm. A larger stone looks deeper in color.", "Not
set in the design: ..." or "Not applied yet: press Enter ..." while what you typed
differs from the design. The width matters because color depth grows with size
(Chapter 6).

**Material Effects.** Four effects that belong to the individual stone and are saved in
its design file (a `[render_effects]` table; Chapter 11):

- **Inclusion Haze** — a milky veil from clean to milky. The slider is finer at the clean end.
- **Crystal Axis** — **As Material** renders the material's own axis; **Set for This Stone**
  exposes a tilt 0–90° from the table normal and an azimuth 0–360°, presets such as
  **Through the Table** and **In the Table Plane**, and a Second Axis for a two-axis material.
  The section is for a birefringent material and says so for an isotropic one (Chapter 25).
- **Frosted Girdle** — draw the girdle ground instead of polished.
- **Edge Rounding** — soften the facet edges toward a faint rounded glint.

A new design starts with all effects off, and opening a design restores its own values,
so switching designs never carries one stone's effects over to the next. Dragging a slider
shows the result at once and is written to the design as a single undo step when you
pause. **Reset This Tab** turns all four off (one undoable edit).

## The Lighting Tab

![The Lighting tab of the side panel.](../../../../assets/parameters_lighting.png)

One set of values describes the lighting everywhere: the live view, the lighting stored
for a design, your saved lightings and the lighting a render job freezes. The tab has these
parts, from the top:

- *The rig card* — a picture of the rig, its short name, a one-line blurb, a chip
  (Lit model, Studio or Analysis) and **Change**. Change opens the *gallery of rigs*,
  grouped into LIT MODELS, STUDIO and ANALYSIS (the thirteen rigs listed under *Lighting*
  in Chapter 2); the button in its corner (announced as Close Lighting Rigs) closes it. The light is a studio rig, a lit model or an
  HDR map: picking a rig unloads a loaded HDR map, and a loaded map takes the place of the rig.
- **MAIN LIGHT** — the *dome* seen from above and its two fields, azimuth and
  elevation (see *Main light*, Chapter 2), then **Exposure**.
  You can also move the light by right-dragging, or Shift + left-dragging, in a traced view of the picture.
  While an HDR map is loaded the dome becomes the map's rotation dial: only the azimuth
  works, the caption reads **Map Rotation**, and the field turns the map
  (0° to 360°; right-dragging, or Shift + left-dragging, in the picture turns the map
  too). The row **Turns with the Camera** keeps the map fixed relative to the view, so
  orbiting turns the stone under the same surroundings; off keeps the map fixed in the
  world. Switching it keeps the picture as it is. The turn belongs to the map: it is
  saved with a saved lighting, and used by exports, render jobs and tilt videos.
- **SURROUNDINGS** — the **Backdrop** segment (As Lit, Black, Gray, White, each with a
  color dot), the **Stone Shadow** and **Tray Reflection** rows (a row that cannot work
  shows a reason chip, for example "not with HDR", in place of its slider), and the
  HDR map row: "None" or the file name, **Choose...** (which picks a .hdr
  file and loads it in one step) and a clear button once one is loaded. After the Tray
  Reflection row comes the **STONE POSE** group: in the Advanced interface the rows **Tilt**, **Turn** and **Spin**
  (slider and field each), the buttons **Face the Camera** and **Product Shot**, and **Reset**
  in the group's title row, with a line under them (see *Stone Pose*, Chapter 2). With a studio
  light and a backdrop the line says that the stone rests on the tray at its lowest point,
  that the shadow and the reflection follow, that Design shows the posed stone too, and that
  the design, the Diagram, the metrics and the Tilt views stay as designed. Under the
  Grading tray, in the Contrast view, with an HDR map or with As Lit it keeps only its last
  part: Design shows the posed stone too, and those four stay as designed. In the Simple interface the three rows Tilt, Turn and Spin are
  hidden; Reset, **Face the Camera**, **Product Shot** and the Alt + drag in the picture stay.
- *The Viewer card* (Advanced interface; folded until opened, unless a value is off its default) —
  **Surface Glare** and **Head Shadow**, each with its reset link. Its summary reads
  "Glare 100 % · head shadow 16°". Both gray out while an HDR map is loaded. In the Simple
  interface a value of the card that is off its default shows the note "Some advanced
  settings are in use. Switch to Advanced to see them."
- **SAVED LIGHTINGS** — chips with a rig picture and the name, the design's own
  starred. Click a chip to apply it; the **...** menu of a chip (announced as Saved Lighting
  Options) holds Rename, Usable for Export and Delete. **Save Current...** in the
  section title opens the name row with the switch **Include the camera pose**.
  Under the chips, **Use This Lighting for This Design** (and **Forget for This
  Design** once one is saved; the group called "Lighting This Design Opens With";
  Chapter 9). A saved lighting holds the whole look: rig, light direction, exposure,
  glare, backdrop, head shadow, the "Stone Shadow" and "Tray Reflection" settings, the
  HDR map if any, and optionally the camera pose, which then includes the Stone Pose.

The camera buttons are not in this tab: the picture's View buttons or menu have them
(Reset Camera, Front, Top, Bottom, Left, Right, Fit, Turn 90°).

Because the tab sits beside the picture, a traced view can be lit without
leaving it.

## The Render Tab

Open the **Render** tab for the list below. Every setting has a hover note that
says what it does.

![The Render tab of the side panel.](../../../../assets/parameters_render.png)

**Quality presets.** The tab opens with four tiles, **Draft**, **Balanced**, **High** and
**Custom**, and a status line saying what is set. A preset sets the target samples, the
resolution and the bounces; changing any detail below switches the tile to Custom, and
Custom remembers your own values. Below the tiles the settings sit in cards that fold:
**Live View Details**, then (Advanced interface only) **Compute**, **Ray-Traced View** and **Library Preview Images**, and an
**EXPORTS START FROM** card that shows where the Export and Tilt Video dialogs begin.
The tilt chart opens with **Tilt Chart** (Advanced interface) on the picture's toolbar.

In the Simple interface (Chapter 17) the tab shows the presets, Target Samples, Render Resolution, Denoise
Live View and the output defaults. It hides Library Preview Images (Preview Image Size and
Preview Samples), Motion Preview Resolution, the Compute section (Live Compute with Live
Transfer, Engines) and Max Ray Bounces; those are
the Advanced settings below. A hidden setting keeps its value and still applies. (The two
Library Preview Images sliders are also shown in the preview question in either interface.) If one of
them is not at its default, the tab says "Some advanced settings are in use. Switch to
Advanced to see them."

**Live View Details** (the first card, open by default; its summary names the preset)

- **Target Samples** — how many samples per pixel the live render converges to, in powers
  of two (8 up to 1024; default 256). More samples mean a cleaner, less grainy image but a
  slower render.
- **Resolution** (announced as Render Resolution) — four fixed choices: 640×480, 800×600 (default),
  1280×720, 1920×1080.
- **While moving** (announced as Motion Preview Resolution; Advanced) — Off (default), Half, or Quarter: while
  you're actively dragging the camera, the app can render at a reduced
  resolution for smoother movement, then snap back to full resolution once
  you stop.
- **Ray bounces** (announced as Max Ray Bounces; Advanced) — 4, 8, 12 (default), 24, 64, or 128. Higher values
  model more light bounces (useful for strongly dispersive or heavily
  faceted stones) at a rendering-time cost that grows faster on GPU than
  on CPU. The same six choices appear in the Export and Tilt Video dialogs.
- **Denoise Live View** — a switch that smooths the grain out of the live picture while
  it builds up. It is the same switch as the Remote Coordinator dialog's "Denoise Merged Image".

The Target Samples slider, the Render Resolution box, the Motion Preview Resolution
and Max Ray Bounces choices and the Denoise switch all change the preset tile to
**Custom** when you touch them.

**Compute** (Advanced card) — its summary reads "This PC · CPU", "This PC · CPU + GPU"
or "... + remote", and its first row, **This PC**, says what traces the picture.

- **Live view runs on** (announced as Live Compute) — Local Only, Remote Only, or Local + Remote (default,
  once a remote coordinator is configured) — see Chapters 9 and 10. The remote choices are
  offered only when a coordinator is configured, and a grayed choice says why in its hover
  note. Below it, the **Live Transfer** of the remote is shown read-only, with a
  **Settings...** link (**Set Up...** while none is configured; announced as Open Remote Settings...); it is one control per remote, set in the Remote Coordinator
  dialog (Chapter 10).
- **Engines** (a screen reader says Local Compute) — CPU, CPU + GPU (default)
  or GPU Only. The row is there when your copy of the program can use a
  graphics card and this computer takes part in the live picture; a copy
  without it traces everything on the processor. Even GPU Only falls back to
  the processor for a scene the card cannot take (no usable graphics adapter,
  or an HDR map too large for the memory limits of the card), so nothing fails
  to render. Concave tools (Chapter 16) are traced on the graphics card like
  any other facet.

**Ray-Traced View** (Advanced card) — **Smoothing** (announced as Anti-Aliasing: Off, 4×,
8× or 16×) sets how many fixed sample positions each pixel averages, and the **Fire**
switch separates three color rays with the material's dispersion. A note under them lists
what the Ray-Traced view leaves out (polarization, double refraction, haze, edge
rounding, paths beyond the bounce cap).

**Exports Start From.** The Export and Tilt Video dialogs open with the settings of your last
run: output size, samples, bounces, color space, compute target and transfer (and, for the
video, the file-name template). Starting an export or a video remembers the values it used.
The card shows both sets as two read-only lines, **Still Picture** and **Tilt Video**; the
controls themselves are in the dialogs, where you can still change them for a single run.
The links **Export...** and **Tilt...** (announced as Open Export Dialog... and Open Tilt Video...) on
the lines open those dialogs. Resetting the tab puts the defaults back.

**Library Preview Images** (Advanced card) — **Renderer** (announced as Preview Renderer:
Path-Traced or Ray-Traced), **Backdrop** (Preview Backdrop: White, Gray or Black; Gray by
default), **Preview Image Size** (96 to 256 pixels) and **Preview Samples** (32 to 512; shown
for the Path-Traced renderer only) for the small pictures the library draws. The same
choices appear as **Picture Quality** in the preview question, in either interface (Chapter 2);
both places change the same settings.

The tilt chart is not on this tab; it opens with the **Tilt Chart** button
(Chapter 32).

## Next Steps

Continue to Chapter 25 for the crystal axis, Chapter 29 for a material of your own, or Chapter 9 to export a picture.
