# 17. Preferences and Accessibility

## What You Will Do

Some choices are about you and your screen, not about one design: how many controls
you want to see, how big everything is, whether the colors are easy to read, and
whether the drag handles are easy to grab with a finger or a pen. They all live in
one place, the **Preferences** dialog. This chapter covers each one, and the two
picture buttons the app remembers between sessions. Every choice is saved
automatically and comes back the next time you start the app.

## Opening Preferences

Choose **Edit > Preferences...**, or press Ctrl+, (Ctrl and the comma key). The
dialog has these sections: Interface, Appearance, Figures, Library, Rendering, Direct Manipulation,
Faceting Machine, Updates, Graphics Driver (Linux only) and Tutorials.
Press Escape, click **Done**, click the × in the corner, or click outside the
dialog to close it. The shortcut does nothing while you are typing in a text field,
so a comma in a name stays a comma.

![The Preferences dialog.](../../../../assets/preferences.png)

While a guide or tutorial step has locked them (the worked example in Chapter 7, the
tutorials in Chapter 22), the menu item, the shortcut and the Simple | Advanced pill
are locked, because a step locks the controls it does not need. A step about the
Simple | Advanced switch or about Preferences unlocks its own control; otherwise close
the guide first.

## Simple and Advanced

The app can show every control, or only the ones most designs need.

- **Simple** shows the controls most designs need.
- **Advanced** shows every control.

There are two ways to switch, and they are the same switch: the small
**Simple | Advanced** pill at the top left of the window, next to the library
badge, and the two choices at the top of the Preferences dialog. Hover the pill to
see a reminder. You can change it at any time; switching hides or shows controls and
nothing else, so your designs, your settings and your files are never affected.

A brand-new installation starts in **Simple**. An installation that already has saved
settings starts in **Advanced**, with every control shown.

On the picture of the Design place and in its dialogs, the Simple interface hides the **Tilt Chart** button;
in the side panel's Render tab, the Library Preview Images card (Preview Image Size and
Preview Samples), Motion Preview Resolution, the Compute card (Live Compute with its live
transfer, Local Compute), the Ray-Traced View card and Max Ray Bounces (Chapter 33); the two Library Preview Images sliders
also appear as Picture Quality in the preview question, in both modes (Chapter 2); in
the Stone tab, the RI Override and **Preview As...** (which shows the stone in another
material without changing the design; a preview that is running keeps its badge with
**Back to Design** on the picture in both interfaces); in
the Lighting tab, the **Viewer** block (Surface Glare, Head Shadow) and the three pose
rows of Stone Pose (Tilt, Turn and Spin; Reset, **Face the Camera**, **Product Shot** and
the Alt+drag stay);
and in the tilt video export, Max Ray Bounces, Color Space, Transfer and the
folder-name template (Chapter 14). The **Diagnostics** button and the Ray-Traced view
are shown in both interfaces. A hidden setting keeps its value and still
applies. When one of the hidden render or lighting settings is not at its default, the tab says
"Some advanced settings are in use. Switch to Advanced to see them." The Reset This
Tab button restores a tab's defaults in both modes, hidden settings included.

In the editor, the Simple interface hides these (each one is listed again in the chapter
where it is described):

- **Tier table and the inspector's Tier tab.** (Chapters 3 and 4) The Adopt, Pin,
  Complete Orbit and Detach / Reattach items of the menu of a row; Adopt All; Steps and Mirror; the
  table filter; the imported-meet line; and "Exact Scale Value" in the Meets list
  (it is shown when the tier already uses it; "Center Point" shows in both interfaces). The Optimize tab's advanced controls
  are hidden too.
  In the History tab, the Trials and Variants views, the save button of a row and the flag that keeps a trial are hidden.
  The figures card of the picture (Chapter 5) reads FACE-UP (THIS VIEW while a
  library design is seen tilted) and shows the figures alone in Simple; in Advanced it reads VS BASELINE and adds the changes and Keep as Trial. The Optimize
  tab hides its Tune view, Run settings, Trials and Variants (Chapter 8). The Angle Sweep's Two Tiers mode is in the Angle Sweep dialog, which
  is itself Advanced (Edit > Angle Sweep). **Concave Tier** in the menu of **+ Add Tier**, and
  **Offset** for several selected tiers, stay visible.
- **Command bar.** (Chapter 3) Deep Solve, the Baseline menu, Tilt Batch... and Tilt Chart.
  The File menu drops its Gem Cut Studio (.gcs) entry.
- **Design settings panel.** (Chapter 6) Symmetry Order, Mirror and
  Apply Symmetry, Extra Header Lines, Footnotes, Index offset (teeth) and the
  printed-proportions row; in the gear remap dialog, Rounding. When a hidden control
  holds a value, the panel says "Some advanced settings are in use. Switch to
  Advanced to see them."
- **Status strip.** (Chapter 5) The solve-duration figure, and the Pin column of
  Deep Solve's results.
- **Menus.** **File > Export as Gem Cut Studio (.gcs)...**; **Edit > Edit as Text...**
  and **Edit > Angle Sweep...**; **Library > Regenerate Preview Images...**,
  **Library > Regenerate Tilt Curves...**, **Library > Compute RI Ranges...** and
  **Library > Regenerate Both...**. The command palette (Chapter 19) runs all of them in
  both interfaces.
- **Library.** (Chapter 2) The Advanced Filters panel's "Compute Missing Tilt
  Curves" button and its "Regenerate for Filtered Set" section, and
  **More Actions > Export Gem Cut Studio File** in a library design's header.
  Look for the three-dot button in that header. A screen reader calls it More Actions.

- **Dialogs.** The Export Render Image dialog (Chapter 9) leaves out Compute, Max Ray
  Bounces, Color Space, Transfer and the saved-lighting fan-out. The Remote Coordinator
  dialog (Chapter 10) leaves out the live transfer, the update interval, the
  preview scale, the default export transfer and the number of lanes a batch keeps
  busy. Retarget (Chapter 14) leaves out Crown Handling and the Optimize objective,
  range and effort. The material editor (Chapter 29) leaves out the birefringence
  slider, the crystal system and optical character lists, and the coefficients
  switch (it stays when the material already uses coefficients). When a hidden
  setting is not at its default, the dialog says "Some advanced settings are in use.
  Switch to Advanced to see them." New Design, the Compare window, Edit as Text, Angle
  Sweep, Cutting Mode and the Rough Planner show everything in both modes.

All of these only hide the control. A tier, setting or file that already uses one
works the same in both modes.

## Tilt Average Range

The **Figures** section, directly under Appearance, holds one row, **Tilt Average
Range**. A tilt average is the mean of a figure over the tilts of the stone from table
up, on each of the four tilt axes. The row says how far from table up that average
reaches. The choices are ±15°, ±20°, ±30°, ±45°, ±60° and
**±90° (all tilts)**. The default is ±90°, which covers every tilt down to edge-on:
4 axes × 181 tilt angles, 724 entries. A
narrower choice averages fewer tilts: ±30° is 4 × 61 = 244 entries. The row is shown in
the Simple and in the Advanced interface.

The choice follows the tilt average wherever the app shows one for a design you are
looking at:

- the **Tilt Average** rows and the summary sentence of the Compare window (Chapter 14);
- the Measure Tilt rows of the figures card on the picture (Chapter 5);
- the group "Tilt average" on the detail page of a Design Path (Chapter 31).

Each of these prints its range in a caption, for example "Tilt average to ±90°", so a
figure is never read under the wrong range. A change applies at once to the rows that
are on screen, in the main window and in every open Compare window. Compare and the
figures card measure nothing again: the app keeps the tilt measurements of the last run
and only averages them differently. The detail page of a Design Path measures once when
the new range is wider than the one the run rated. A measurement that is still running is averaged with the range you have
when it ends.

Some tools rate the design itself, so they never follow the choice. Optimize, Angle
Sweep, Retarget and Tune always rate all tilts to ±90°, whatever this row says (Chapters
8, 14 and 21). The Tilt Performance graph and the tilt video draw their own full
curves and are not changed either. The 10° tilt behind the windowing Check (Chapter 12)
and the RI range (Chapter 6) is a separate figure and is not offered here. The
command-line report takes the range as a flag instead of reading the settings file
(`metrics --tilt --tilt-range 30`; the default is all tilts to ±90°).

The choice is saved with the other preferences; a missing or unknown value in the file counts as ±90°.

## Previews After an Import

The **Library** section holds one row, **Previews After an Import**. It says what happens
after an import: **Ask Me** opens the question each time, **Full Render**,
**Quick (Solid)** and **Quick (Ray-Traced)** make the preview images in this way without
asking, and **Skip** makes none. A tick at **Remember My Choice** in the question changes
the same setting.

## Ray-Traced View Settings

The Render tab of the side panel has a **Ray-Traced View** card in the Advanced
interface. **Smoothing** has four choices: **Off**, **4×**, **8×** and **16×**.
**Off** traces one ray at the center of each pixel. The other choices trace 4, 8 or 16
rays at fixed places in every pixel.
**Fire** separates the colors by the material's dispersion. Both settings are saved,
and neither changes the samples of the Path-Traced view. Ray-Traced finishes without
the live denoiser. A note
on the card lists the optical effects this view leaves out.

## Denoise Live View

The **Denoise Live View** switch (on by default) is not in the Preferences dialog: it
sits in the Render tab of the side panel, under **Live View Details**. It smooths the grain out of the
live picture while it builds up, and it is the same switch as **Denoise Merged Image**
in the Remote Coordinator dialog (Chapter 10), so changing one changes the other. It is saved with your settings like the choices above.

## Interface Scale

**Interface Scale** makes everything in the windows larger or smaller. The choices
are **Automatic** (follow your operating system's display scaling), 75 %, 90 %, 100 %, 110 %, 125 %, 150 %, 175 % and 200 %.

The scale is applied when the app starts, so a change takes effect after a
restart. Close and reopen the app to see it. Picking and dragging in the picture
uses the same scale, so a scaled window still hits what it shows.

If you have set the `SLINT_SCALE_FACTOR` environment variable yourself, your value is
used and this choice is ignored.

## High Contrast

The **High Contrast** switch changes the colors to near-black backgrounds, white text,
clearly visible borders and bright accent colors, for easier reading in bright rooms
or with low vision. It takes effect immediately, in the main window and in the
Compare and Rough Planner windows, including ones you open later.

Everything the app draws itself follows the switch: panels, dialogs, chips, toggles,
the tilt graph with its grid and hover card, the hint badges over the
picture and the warning banners. The standard buttons, text boxes, drop-down lists,
sliders, number boxes and scroll bars are always drawn in the dark look with white
text, in normal mode and in high contrast, whatever your system theme is (the app
has no light theme, so a light system theme does not turn them light). In high
contrast their borders stay thin and subtle, because the app cannot change how those
controls draw them; the controls the app draws itself get strong borders and a clear
focus ring.

A few colors keep their own value on purpose, because they stand for something:

- the curve colors of the tilt graph (cyan for brilliance, amber for windowing, red for
  extinction) and the red and green of the Compare overlay legend;
- color swatches that show a real color, such as the material colors and the gem
  colors in the material editor;
- the rendered pictures themselves. The picture in the Compare window and the Rough
  Planner keeps its own dark background and edge colors; the frame around it follows
  the switch.

The backgrounds and labels around these colors do follow the switch.

## Instant Lighting Changes

**Instant Lighting Changes in the Ray-Traced View** (off by default) re-lights a still
stone at once. When a Ray-Traced view has stood still and finished, the program keeps
the light paths of the stone in memory, up to 4 GB and never on disk. A change of the
lighting preset, the light direction, the exposure, the backdrop, the surface glare, the
head shadow or the HDR map then shows the re-lit stone at once, without tracing it again.
Moving the stone, or changing the design, the material or the size, drops the paths, and
the view is drawn as usual. The re-lit stone follows the physics of the Path-Traced
renderer, so it can differ slightly from the Ray-Traced look. The background, a stone
that cannot use the paths (one with frosted facets or a material that scatters light, for
example) and a stone whose paths do not fit the limit are drawn by the Ray-Traced
renderer. While the **Stone Shadow** or the **Tray Reflection** is drawn, or a remote
machine takes part in the live view, a change of the lighting traces the view again.

## Direct Manipulation

**Larger Handles** makes the angle, depth and index handles on the picture
(Chapter 13) about 60 % bigger, and makes the area you can grab around each one just
as much bigger. It is meant for touch screens and pens, where a fingertip is far
less precise than a mouse. A touch screen also has no pointer that can rest on a handle, so with larger
handles on, the line under the toolbar tells you what the three handles do as soon
as you select a facet, instead of waiting for you to point at one.

**Snap Angle and Depth When Dragging** is the same setting as the **Snap** button in the
Solid view's toolbar: when it is on, dragging the angle and depth handles snaps to
round steps, and when it is off the handles move freely. Change it in either place
and the other follows.

### What the App Remembers

- **Snap** (above) is remembered, so a session starts the way you left it.
- The Slice tool's **Symmetric** button is remembered: whether a new facet is
  repeated around the whole symmetric set or is a single index.
- The Slice tool itself is not remembered. While it is on, a left drag draws a
  line instead of turning the stone, so every session starts with it off.
- The picture's **Crystal Axis** toggle, which draws the stone's crystal axis over it
  (Chapter 25), is remembered too. It also switches itself on for the rest of a session
  the first time you set an axis.
- The view of the picture is not brought back: the program always starts in the Solid view.

## Faceting Machine

The **Faceting Machine** section describes how your machine moves the stone over the lap, which decides which way the polishing scratches of a Surface Finish point (Chapter 26). It holds the choice between **Arm Points at the Lap Center** and **Mast to the Side**, the **Arm Offset**, the **Lap Radius**, the **Mast Position**, the **Sweep Range** (**Narrow**, **Typical**, **Wide** or **Custom** with an **Inner Radius** and an **Outer Radius**) and a **Reset to the Plain Machine** button. A small figure shows the lap from above with the swept band, the dop arm and the scratches, and a sentence states the range of scratch angles. The setting is yours: it is kept in the settings file and never saved in a design, so the same design shows each cutter's own scratches. A change redraws the render only when a tier has a surface finish.

## Updates

The first time the app is idle, it asks once whether it may
check for new versions. If you choose **Check Daily**, the app asks GitHub's public release
list at most once a day, when it starts, whether a newer release than yours exists. The
only thing sent is the request itself (it names the app and its version, as every web
request names its program); no design, setting or personal data is sent. Nothing is
downloaded or installed: a newer release shows a slim notice under the header with **View
Release** (opens the release page in your browser), **Skip This Version** and **Later**. If
GitHub cannot be reached, the daily check says nothing. **Don't Check** never contacts
GitHub. Preferences has a **Check for New Versions** switch to change your mind and a
**Check Now** button that checks at once and tells you the result, including "up to date" or
why it failed.

## Graphics Driver

On Linux, where Mesa's AMD driver (RADV) can be used, the **Graphics Driver** section holds
the **RADV Shader Workaround** switch. It turns off one optimization of the AMD shader
compiler, which renders some stones with color zones, play-of-color structure or oriented
inclusions correctly, at about 10 % less GPU speed. Other graphics drivers are not
affected. The choice takes effect after a restart; **Restart Now** restarts the program,
asking first about unsaved changes, and opens your design file again. The section is hidden
where the driver cannot be used.

## Tutorials

- **Reset Tutorial Progress** forgets which tutorials you have already finished, so
  they offer themselves again.
- **Show the Welcome Tour Again** brings back the first-run tour that new
  installations get once.

Each button confirms what it did with a short line under it.

## Keyboard and Screen Readers

The buttons, switches, lists and fields of the dialogs and windows can be reached with
Tab and Shift+Tab, and pressed with Space or Enter; the control that has
the keyboard shows a bright ring. Cutting mode and the pictures you can turn (below) have
keys of their own, and a screen reader's own actions reach what a key does not. Esc closes the dialog (or backs out of its
comparison or confirmation first). Hover any control for a one-sentence tooltip that
says what it does, and the reason when it is grayed out. A round **?** button in the
header of a dialog opens the manual page for it.

- **Lists.** Retarget's candidates, the angle table and the manual's contents are one Tab stop each; Up and Down move through them.
  The command palette keeps the keyboard in its
  search box, and Up and Down choose a row. The tutorial browser opens with the keyboard in
  its search box, and Tab moves between its controls.
- **Pictures you can turn.** In the Compare window and in the Rough Planner's 3D view,
  Tab to the picture, then the arrow keys turn it, + and - zoom and Home
  goes back to the starting view. The Compare window's split divider moves with
  Left and Right. In Angle Sweep, Tab to the chart and use Left and
  Right to choose an angle; the table follows. In the Tilt Chart, Tab to the chart and use
  Left and Right to choose an angle.
- **Cutting mode.** It has keys of its own: Left and Right, Space or D and Esc drive the steps,
  and Tab and Shift+Tab move a ring of its own through its buttons, the
  step list, the index chips and the footer, where Enter or Space presses the one
  that has it. The screen swallows Tab on purpose, so that no shortcut can reach the design
  underneath. Its buttons and index tick boxes are also reachable by a screen reader's own
  actions.
- Icon buttons are at least 20 pixels square, and a screen reader hears every button's
  name, whether a switch is on, and which list row is selected.

## Where Your Choices Are Stored

All of these go into the same settings file as your render and remote settings
(Chapter 1 shows where it lives). Deleting the file puts every preference back to its
default, and the app then treats the next start as a brand-new installation.

## Limitations

- The interface scale needs a restart.
- High contrast leaves the colors that carry meaning and the rendered pictures as they
  are (listed above), and the standard controls keep their own thin borders.
- The Simple interface only hides controls; it does not change what a design contains or how
  it is solved, rendered or saved.
