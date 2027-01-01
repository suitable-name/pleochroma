# Rough Color from Photos

This tool is alpha. It is not described in the user manual and not part of the website. It opens with **Rough Color...** in the rough's form of the Rough Planner, for a rough that has a mesh.

## What You Will Do

Photograph a piece of rough on the camera rig, then let the program work out the color of the stone inside it. The result is a real absorption spectrum per millimeter of path, not a texture. With it the Rough Planner can show what a cut stone of any size and orientation will look like, and a design you adopt from a plan is rendered with that color at its real size.

If the rough is color zoned (a watermelon or bicolor tourmaline, banded amethyst, an ametrine, a zoned sapphire), you describe the zones with simple shapes and the program fits one color for each.

The tool is the Rough Color wizard. It uses the same eight-view rig as the tool for inclusions ([Locating Inclusions from Photos](locating-inclusions-from-photos.md)), so read that document first: the rig, its photos and the alignment of the mesh to the rig are all prerequisites.

## What It Does and What It Cannot Do

- **One light gives one color.** The photos are taken with one backlight. The result is the stone's color for that light, plus a prediction of its color in other light (D65 daylight and a warm lamp, "A") that comes from the fitted spectrum. For a stone whose color changes with the light, such as an alexandrite or a color-change garnet, the prediction under another light is a guess from three camera channels. The program says so (see "How Sure Is the Color?"). It does not recover a color change.
- **No pleochroism.** The color does not depend on the direction the light travels in the crystal. A strongly pleochroic stone gets one average color.
- **No scattering.** Silk and milkiness are not fitted. The inclusion values you set elsewhere are used as they are.
- **Birefringence is ignored.** Light is traced with the ordinary index.
- At most four zones besides the base color, and each zone is one of five simple shapes. A free-form zone cannot be drawn.
- **The mesh must be aligned.** The wizard needs a mesh rough in the Rough Planner (a scan, or a block you made a mesh of, as in "Checking Against Reality") and its accepted alignment to the rig; the Photos step does not open without it.
- **The camera is not known exactly.** Color from three channels cannot tell some different spectra apart. How much that matters is shown next to every predicted color.

## What You Need

- A mesh rough in the Rough Planner, saved as a plan if you want to keep the result.
- A camera rig with eight fixed cameras and a backlight, as in that document, photographed with the rules below.
- For each view: a photo of the stone and a photo of the empty rig with the backlight on (the *white frame*). A photo of the empty rig with the backlight off (the *dark frame*) is strongly recommended.
- Optionally: the camera's color sensitivity curves, a set of reference filters, or a measured spectrum of the backlight. The wizard works without them, with less certain colors.

## Capturing the Photos

### The Protocol, Step by Step

The wizard's first step shows the same list as a checklist. In order:

1. **Lock the camera.** Fixed exposure time, fixed ISO, fixed white balance, fixed focus. No HDR mode, no scene mode, no automatic anything. If the camera can shoot RAW (DNG or a maker's RAW), use it: RAW is linear, and the program reads it without any tone curve or white balance. A JPEG is accepted, but its colors are less certain.
2. **Set the exposure for the empty backlight.** The empty rig should be bright but not clipped. Where the backlight is clipped, the program cannot measure how much light the stone took away.
3. **White frame, one per view.** The empty rig with the backlight on. Leave the holder in place if it stays for the stone photos. This frame tells the program how bright the light is at every pixel, so lamp unevenness and lens vignetting cancel out. To lower noise you can load more than one white frame for a view; they are averaged.
4. **Dark frame, one per view.** The backlight off, the lens not capped (a cap would hide stray light that also reaches the stone photos). Several dark frames are averaged too.
5. **Stone photos, eight views.** The same camera settings as the white and dark frames, and the cameras and the stone unmoved between frames. The photo must have the size its view says and be saved upright.
6. Optional: a second, shorter exposure of each view, about 2 EV darker. Bright, clear parts of a stone can clip in the normal exposure. Where they do, the program uses the shorter exposure instead.
7. Optional: reference filters for the camera calibration (see "Camera Calibration").

The wizard compares the shooting data in the files (exposure time, ISO, white balance mode, aperture and picture size) and warns in plain words when the white or dark frame of a view differs from its stone photo, when a file carries no shooting data, when part of the stone photo is clipped, or when a photo is not linear (8-bit or tone-mapped).

### Immersion

If you can put the rough in a liquid whose index is close to the stone's, do it, and enter the liquid's index as the rig's surrounding index ([Locating Inclusions from Photos](locating-inclusions-from-photos.md), "The Rig"). Light then bends and reflects very little at the stone's skin. A frosted or uneven skin is the biggest enemy of this method, because it scatters the light and hides the body color. Immersion removes most of that, and the color you get is much more certain.

### Do Not Move Anything

A shift of the mesh against the rig of a fraction of a millimeter changes what a thin edge of the stone shows. The wizard therefore leaves out a band of pixels along the stone's outline (see "Masks"), but a badly aligned mesh still gives a poor fit. Align the mesh carefully in the Locate window.

## Opening the Wizard

Open the Rough Planner (Library, Plan Rough...). In the rough's form, next to **Locate from Photos...**, press **Rough Color...**. The button is available when the rough is a mesh and no plan is running. The wizard is a window of its own with a strip of eight steps along the top and **Back** and **Next** at the bottom. A step opens only when the earlier ones are done; a step you cannot open yet says why in its hover note. A running step (reading photos, fitting) shows a progress bar, the stage, how much is done and about how long is left, and a **Cancel** button.

| Step | What you do there |
|---|---|
| 1 Checklist | Pick the rig, check the alignment, read the capture list. |
| 2 Photos | Load the files of each view and press **Prepare Photos**. |
| 3 Calibration | Say how the camera and the backlight are known and press **Apply Calibration**. |
| 4 Masks | Leave out pixels that are not the stone's color. |
| 5 Surfaces | Say how the skin of the rough is made. |
| 6 Fit | Add zones if the stone has any, then **Start Fit**. |
| 7 Compare | Look at the photo, the render and the difference; read the numbers. |
| 8 Accept | Keep the result with the plan, or export a report. |

### Step 1: Checklist

Pick the rig from the list. **Locate...** opens Locate Inclusion from Photos, where you can create a rig and align the mesh to it. The line under the rig tells you whether the mesh is aligned to this rig. The wizard reads that alignment from the Locate window; it has no alignment step of its own. A rig you save and an alignment you accept there arrive here at once. If this window already holds brush marks or a fit you have not accepted, it asks before it uses the new alignment. If it says the alignment belongs to another rig or rough, align again there (step 2 of the Locate window).

### Step 2: Photos

Each view has a row with the buttons **Stone**, **White**, **Dark**, **2nd Exposure** and **Clear**. Press a button and choose a file: RAW, TIFF, PNG or JPEG. The program never copies your files; it remembers where they are. Pressing **White** or **Dark** again adds another frame, which is averaged with the first. Up to 32 frames of each kind are averaged. A photo may have up to 110 megapixels. **Clear** forgets the files of the view. **Clear White** and **Clear Dark** forget the frames of one kind.

If the stone photos are already loaded in the Locate window, **Use the Photos of the Locate Window** takes them over.

Press **Prepare Photos**. For every view that has a stone photo and a white frame, the program:

1. reads the files and turns them into linear light;
2. merges the two exposures, if there are two;
3. measures the noise from the white and dark frames;
4. divides: transmittance = (stone - dark) / (white - dark), per color channel and pixel. This is the data the fit uses. It is the share of the backlight that gets through the stone. It cancels the lamp, the vignetting and the camera gain at once;
5. shrinks the stone's area to at most about 384 pixels across, by averaging;
6. works out the pixel masks (see "Masks").

It can take a minute. Each view then shows how much of it is usable. The warnings from the shooting data appear below the rows. The fit needs at least two views.

### Step 3: Calibration

This step says how the camera sees color and what light shines through the stone. Press **Apply Calibration** when both are set; the lines it shows afterwards tell you what the program made of your choices.

#### Camera Calibration

Three levels, from best to least certain:

| Choice | What it means |
|---|---|
| **Measured Curves (CSV)** | You have the camera's spectral sensitivities. Choose a text file with columns `wavelength, r, g, b` (nanometers; commas, semicolons, tabs or spaces). This is the best case. |
| **Reference Filter Set** | You photograph filters of known spectral transmission in the rig and the program works out the camera's sensitivities from them. Needs at least six filters, more is better. |
| **sRGB Fallback (Least Certain)** | No information about the camera. The program assumes it sees color like an sRGB display. This is adequate for a strongly colored stone, and the weakest choice for a pale or a very saturated one. |

**How to make a filter set.** Use six or more color filters (gels, for example) whose transmission curves you know, and which are spread over the spectrum: reds, yellows, greens, blues, and some neutral densities are all welcome. Photograph each one in the rig, in the place of the stone, with the backlight on and the camera settings of the session, and photograph the empty rig. For each filter work out the camera value (red, green, blue, in linear light) of a patch in the middle of the filter divided by the same patch of the empty rig. The wizard does not take this measurement for you yet: it needs the three numbers in a file.

The filter set is one text file. Each line that is not empty and does not start with `#` is

```
name, r, g, b, spectrum-file
```

where `r, g, b` are those three numbers and `spectrum-file` names a table `wavelength_nm, transmission` (fractions, not percent) for that filter, given relative to the folder of the set file. Fields can be separated by commas, semicolons or tabs. One header line is skipped. The backlight you choose below must be the one the filters were photographed with: the program uses it in the calculation.

**Calibrate the camera once per camera and lens, and keep the files.** A camera calibration does not depend on the stone.

#### The Backlight

| Choice | What it means |
|---|---|
| **Find from the White Frame** | The program takes the CIE LED illuminant (one of nine published spectra of typical LED lamps) whose color is closest to what the camera saw in the white frame, and bends it a little to match exactly. A good default for a white LED. |
| **A CIE LED Kind** | You say which one. Choose the kind that matches your lamp's warmth. |
| **Measured Spectrum (CSV)** | You measured the lamp with a spectrometer: a text file with wavelength in nm and relative power. The best choice. |

Two more numbers describe the lamp's geometry: **Panel Behind Stone (mm)**, how far behind the stone's center the diffuse panel is, and **Panel Size (mm)**, the side of the square panel. Measure them; the program uses them to know where the light leaves the stone towards the lamp.

### Step 4: Masks

Pixels that do not show the stone's color are left out of the fit. The picture shows the mask flags in color, with a legend:

| Flag | Meaning |
|---|---|
| Your brush | Pixels you excluded. |
| Inclusion | Rays that pass through a located inclusion. |
| Ghost of an inclusion | Where an inclusion's reflected copy would appear. |
| Saturated | The photo is clipped there. |
| Below the noise | The stone let through less light than the noise can resolve. |
| Edge band | A band along the outline, because the model is least exact at the rim. |
| Outside the stone | Not the stone. |

**Edge Band (px)** is the width of that band in pixels of the working picture, from 0 to 20 (the default is 3). Press Enter to apply a new value. A larger band is safer if your alignment is poor.

The brush has three modes: **Brush Off**, **Exclude** (click to leave out a round patch; the radius is in working pixels, default 4) and **Restore** (click to take your own exclusion off). **Clear Brush** takes away all your exclusions in the view. Use the brush on reflections, stains, dust or the holder. A view's row of pills above the picture switches the view, and **1x**, **2x** and **4x** zoom.

### Step 5: Surfaces

How light meets the rough's skin matters a lot:

- **Polished** if every face is polished (a faceted preform, a cabochon).
- **Frosted, Fixed** if the skin is frosted, with a roughness you type. 0.05 is lightly frosted; 0.6 is very rough. The default is 0.20.
- **Frosted, Find It** if you do not know the roughness. The program tries about five values and keeps the best. It takes about five times as long.

Rough that is mostly frosted can have polished windows, faces a lapidary ground to look in. Choose **Paint Window** and click on such a face, either on the photo (the brush goes through each pixel onto the mesh) or on the rough in the Rough Planner's 3D view while this step is open. Every face under the brush becomes polished. **Erase** makes faces frosted again and **Clear Windows** makes every face frosted.

In immersion the choice matters much less.

### Step 6: Fit

#### The Color Model

The color of each zone is fitted as a smooth absorption spectrum, from seven control values spread across the visible range with a gentle smoothness rule. The photos of all views are fitted together.

A second model, built from the coloring elements of a host mineral, is part of a special build of the program.

**Planned Girdle Width (mm)** is the girdle width of the cut stone you want predicted, next to the always-present 7 mm reference. The default is 12.

#### Zones

The list shows the **Base Zone** (everywhere no zone covers) and the zones you added, as "Zone 1: Cylinder" and so on, with their key numbers. Zones are applied in order; where two overlap, the later one wins. A stone without zones has just the base zone.

Add a zone with one of the five shape buttons. The new zone starts in the middle of the rough with a plain size; you then move it to fit.

| Shape | Use it for | Numbers |
|---|---|---|
| Half Space | two layers, a bicolor (one flat boundary) | Offset (mm) |
| Slab | a band between two parallel planes | Lower Offset (mm), Upper Offset (mm) |
| Cylinder | a round watermelon core or rind | Inner Radius (mm), Outer Radius (mm) |
| Prism | a watermelon whose zones follow the crystal, with 3 or 6 sides | Sides, Inner Radius (mm), Outer Radius (mm), Phase (deg), which turns the prism about its axis |
| Sector | an ametrine or a trapiche: a wedge around an axis | Start Angle (deg), End Angle (deg) |

Select a zone in the list and its numbers appear below it. Type a value and press Enter, or leave the field. **Lock** keeps a number where it is when the geometry is refined later. **Remove** deletes a zone. **Undo Zone Edit** takes back the last change; dragging a handle counts as one change, however long you drag.

You can also drag the handles of the selected zone in the Rough Planner's 3D view. They appear while the wizard window is open on this step, for the selected zone only, and show: a plane's offset and the tip of its normal; the radii of a cylinder or prism and its axis; the start and end of a sector. Dragging a handle edits the zone; a drag anywhere else orbits as usual. A locked number has no handle. The tip of a plane's normal turns the plane about the point the arrow stands on, so it needs the plane's offset unlocked too.

The numbers are in the rough's own coordinates, in millimeters. A zone's shape, size and position are those of the rough, not of a stone cut from it; the program moves them into each stone's own frame later.

**Softness (mm)** is the width over which colors blend across every zone boundary. The default 0 is a sharp boundary. Real zones are rarely razor-sharp, and a little softness (a fraction of a millimeter) often fits better and is gentler to the solver.

#### Zones from Marks

Instead of guessing numbers, mark the boundary you can see:

1. Switch marking on with the button that reads **Marking On** or **Marking Off**.
2. In at least two photos, click along the color boundary: the same points, in the same order, in each of the views.
3. Choose the shape in the list under the marks and press **Fit Zone**.

The program works out where each marked point lies in 3D through the stone's refraction, fits the shape to the points, and adds the zone. It reports how far the points lie from the shape ("rms 0.08 mm") and, when there are enough views, the same figure when each view is left out in turn. A small figure means the marks agree with each other; a large one means one view's marks are off. **Undo Point** takes back the last point in a view and **Clear Marks** all of them.

A slab and a sector take two boundaries (the two planes of the slab, the two edges of the sector). Mark the first, press **Fit Zone** (the line under the marks says "First boundary kept"), then mark the second and press **Fit Zone** again. A cylinder or prism fitted from marks is a core: its inner radius is 0 and a prism starts with three sides, which you can change in the zone's numbers.

#### Suggestions

**Suggest from the Photos** looks for color boundaries in what the last fit left unexplained and lists up to six candidate zones with a score and the number of views that support each. Run **Start Fit** first: without a fit the button only says so. The photos alone are not used, because a stone's own faces bend the backlight into lighter and darker regions that look like zones; the fit knows the faces, so what it cannot explain is color. When the fit finds no pattern in its difference maps, nothing is suggested. Each line has an **Accept** button. A suggestion is only a starting point: nothing is added until you accept it, and a boundary seen at a slant is less exact than one seen edge-on. After accepting, check the numbers and refine.

#### Start Fit and Refine Geometry

**Start Fit** traces light through the stone for every view and fits the colors. This is the long step: minutes for a frosted rough with all eight views, a fraction of that for a polished one or in immersion. The tracing is stored on disk, so fitting again after changing only color settings is fast. The progress line shows the stage and the time left, and **Cancel** stops it.

**Where the traces are stored.** The stored tracing lives in a `rough_colour_cache` folder inside the application's per-user data folder, the same folder that holds `settings.toml` (on Windows, under `%APPDATA%`). It is not in the temporary folder, so system clean-ups leave it alone. The cache keeps at most 2 GiB (the least recently used files go first) and drops files unused for 14 days, both before a fit starts. **Clear Rough-Color Cache** in the last step deletes them at once (see "Step 8: Accept").

**Refine Geometry** moves the unlocked zone boundaries (a plane's offset, a cylinder or prism's radii) to where they fit the photos best. It needs a fit and at least one zone. **Refinement Iterations** (1 to 25, default 3) is the most rounds it makes. Each round costs the number of free numbers plus one full trace-and-fit passes, and refining stops early when a step no longer improves the fit, so a high value costs time only if it keeps improving. After refining, run **Start Fit** again; the traces are stored.

### Step 7: Compare

For each view three pictures sit side by side: the *photo*, the *render* (what the fitted color predicts) and the *difference* as a heat map of CIEDE2000 color difference. One zoom (**1x**, **2x**, **4x**) and one center are shared; click the photo to center. Under them the line "Color difference (CIEDE2000)" gives the median, the 95 % level and the worst value.

A color difference of 1 is barely visible, about 2 is visible side by side, 5 or more is a clear difference.

The lists beside the pictures:

- **HOW WELL IT FITS** is the leave-one-view-out table (below).
- **MODELS** shows the spectral model that was fitted and how well it explains the photos.
- **PREDICTED COLORS** shows a swatch for the base zone and each zone, at 7 mm and at your planned width, under D65 and under lamp A, with the uncertainty.
- Warnings in amber.

If the unexplained difference is not random noise but has a pattern, the prompt "This looks zoned" appears with **Add Zones...**. It takes you back to the Fit step.

### Step 8: Accept

**Accept** stores the result with the saved plan and closes the wizard: the zones with their colors, the fit report and the working-resolution photos (about 3 MB per view). It needs a saved plan, because the color is stored against the plan. If you have not saved yet, save the plan in the Rough Planner first. Accepting again replaces the stored photos of the earlier accept, and removing the color from the plan removes its photos too. When you reopen a plan that has a rough color, the wizard restores the stored working-resolution photos, so **Compare** and **Accept** work again without the original photo files; if you load the original photo of a view again, the wizard uses the original instead of the stored copy. **Export Report...** writes a Markdown report and the pictures into a folder you choose, with the setup, masks, zones, models, leave-one-view-out table, predicted colors, warnings and, for every view, the photo, the render and the difference. **Clear Rough-Color Cache** deletes every cached trace of the fits on this computer and reports how much space it freed. Nothing but time is lost, because the next fit traces again.

The color travels with the plan: **Export** in the **...** menu of a plan in the Rough Planner's Saved Plans tab writes it into the plan file together with the stone orientations (not the stored photos, which are only a cache, so fit again if you need them), and **Import...** stores it with the new plan (the user manual, Chapter 15, "Export and Import").

## Reading the Result

### How Well It Fits: Leave One View Out

A fit that explains the photos it saw is not yet proof that it is right. The program therefore fits again without one view, predicts that view from the others, and compares the prediction with the real photo. It does this for every view. The table lists, for each held-out view, how far (in CIEDE2000) the prediction was from the photo, and a summary line with the median and the worst. This is the honest accuracy of the color. A row more than 3 dE off is shown in amber. A large figure in one view often means a wrong mask, an unmodeled inclusion, a badly aligned mesh or a zone nobody described.

### How Sure Is the Color?

Each predicted color is shown as Lab values, then a plus-or-minus number and a second number:

```
Lab 62.1, 41.0, 55.2  ±  1.8 dE (metamer spread 3.2 dE)
```

- The *plus-or-minus* is the uncertainty of the fit given the noise in the photos, as a CIEDE2000 radius.
- The *metamer spread* is larger when different spectra look the same to the camera and the backlight but different in other light. It is the largest color change, under the same light, that stays within the noise when the spectrum is varied in the ways the photos cannot tell apart. It does not count the smoothness the fit prefers, so it is honest where the plus-or-minus is optimistic. It is an estimate from a quadratic approximation, not a bound.

If the metamer spread is much bigger than the plus-or-minus, the camera data cannot fix the color better than that. More views, longer paths (a larger rough or a thicker part) or better camera calibration help; a measured camera curve helps most. Under lamp A, which asks more of the spectrum than the backlight did, the spread is larger.

### The Exposure Factors

Every view carries one overall brightness factor, to absorb a small drift between the stone photo and the white frame. These factors are held close to 1: the average of the factors over the views is kept within about 2 %, and each view's factor within about 3 % of that average. The limit is needed: without it, a uniform brightness error is confused with a gray absorption that does not depend on the color, and a stone of nearly constant thickness cannot tell the two apart.

The rule assumes that you really locked the exposure. If your camera cannot hold its exposure, expect the fit to be pulled towards the wrong brightness. The solver also has a setting to pin the average factor at exactly 1, for rigs with locked exposure. The wizard does not expose it.

### Models

The **MODELS** list shows the spectral model that was fitted, the smooth spectrum.

## Using the Color in the Planner

Once a plan with a rough color is saved and open:

- The stones in the result scenes and previews are drawn in their own color: the color of the rough where the stone's face-up path runs, weighted by how much of that path each zone takes. A plan has a color only when it is saved.
- In the selected layout's detail, **Stone Orientation** offers **Planner Pose** and **Best Color**. With zones, the same layout can place a stone with different parts of the rough face up. **Best Color** turns each stone, among the few poses that are equivalent for the planner, so that as much as possible of the last zone in the list is under the table; for a watermelon that is the inner pink. The choice is saved with the plan. A rough with no zones, or an exact fit, keeps its planner pose.
- **Use Color** in the **...** menu of a design card adopts the color for that design. It opens the design in the editor first, exactly as **Load Selected** does, with the Tiers tab showing (if the design that is open has unsaved changes, you are asked to save, discard or cancel first, and Cancel opens nothing), so the zones always land on the design they were computed for. The zones are moved into the stone's own frame and saved as a custom material named after the plan and the design, "‹plan name› - ‹design title› color" (for example "Brazil tourmaline - Emerald Step color"), so two designs of the same plan keep a material each. Pressing it again for the same plan and design replaces that material, unless you edited it: an edited material is yours, and **Use Color** asks you to rename it first.

  It carries real millimeters, so the color scales physically with the stone and no slider is involved. In the material dialog, the checkbox **Zone Geometry Relative to Stone Size** changes how the zones are kept, for zones that have no pattern of their own. Off, the zones keep their millimeter sizes whatever the girdle width. On, the zones are stored as fractions of the girdle width and scale with it: when you change the design's girdle width the zones grow or shrink with the stone, and a stone cut twice as wide gets zones twice as wide. The colors themselves are not changed by the checkbox. Once the zones are opened and saved as a pattern, the same choice is made in the pattern editor as **Scales With Stone** or **Fixed in mm**, and the checkbox is no longer shown.

  Once the design is on the bench, the editor makes the material the design's material and sets the design's girdle width to the width of the stone in the plan, as one undo step that **Undo** takes back (it also ends a running "Preview As..."). The width it sets is the design's own width, the quantity the girdle width measures, so the editor's millimeter scale equals the planner's. **Open in Editor** in the same menu sets the same material and width in that one undo step, and also makes the planned piece of rough the design's preform (the user manual, Chapter 15, "From a Result to the Bench"). There is no separate link to keep in step: the design simply uses the material.

  If you open the material in the material dialog, its **Color Pattern** section shows the zones as a strip of swatches and offers **Edit Pattern...**. That opens the zones, named "Base Zone", "Zone 1" and so on, in the Color Pattern Editor, where you can rename them, recolor them, move or resize them and add or remove zones (the user manual, Chapter 29, "The Color Pattern Editor"). The wizard's axis is kept as it is and shows as "Imported". The editor says that the zones were made by the Rough Color wizard; saving stores them as a pattern you can edit, and a pleochroic zone arrives with an **Along c** and an **Across c** color tile.

  Editing the body color of such a material replaces the color of its base zone only; the zones keep theirs, and a plain re-save changes nothing. Saving such a material under a new name makes a copy that keeps its zones and the relative-size setting, unless a material with that name already has zones of its own.
- The zones can give the rough's Crystal Axis: **From Color Zones** in the **Find the Axis** menu of the planner's **Crystal Axis** step sets it along the axis of an accepted cylinder or prism zone. A pattern made from the wizard's zones keeps the frame it was measured in (it shows as "Imported" and does not follow the Crystal Axis). Chapter 25 of the user manual explains the axis.
- A render job that uses a zoned material is saved with its zones; the job renders them when it runs. A coordinator that cannot draw zones is not asked; the picture is then rendered on this computer.
- The color tiles of the Stone tab do not apply to a zoned material, because its color is its zones. They are grayed out with a note; the **Color** popup stays open for its **Color Zoning** section, where **Edit Zones...** opens the Color Pattern Editor on the stone (the user manual, Chapter 29). To change the color, edit the base zone in the material editor or the zones in the Color Pattern Editor. The refractive-index override still applies.
- The graphics card renders zones. With **Inclusion Haze** on, the stone renders on the processor.

## Checking Against Reality

The program is tested against synthetic photos, where the right answer is known. It has not yet been measured against real stones. Do this yourself once; it takes an afternoon and tells you what to trust.

**1. Reference filters as flat roughs.** Take a filter with a known spectrum, with a thick enough layer that its color is clear (a stack of gels, or a slab of colored glass), and model it in the Rough Planner as a block of its size, as a mesh rough. Align that mesh to the rig in the Locate window until the alignment is accepted (the Photos step opens only then). Photograph it in the rig as a rough, run the wizard with a calibration made from other filters, and compare the fitted color with the color of the known spectrum. This tests your camera calibration from end to end.

**2. Rough to cut pairs.** For three to five of your roughs: fit before cutting, adopt the color for a design, and cut it. Then photograph the finished stone face-up in daylight-like light with the same camera and compare it with the render of the adopted material at the same size. The difference is what you can expect from this method for stones like yours. Record the model, the camera calibration and the metamer spread of each fit next to the result.

**3. A negative control.** Fit a color-change stone. The report should show the color under your backlight, and the color under D65 and A should come with a large metamer spread. If the program claims a small uncertainty for a color-change stone, something is wrong.

## Troubleshooting

| Symptom | Cause | What to do |
|---|---|---|
| The **Photos** step will not open | No rig, or the mesh is not aligned. | Step 1: pick a rig; **Locate...** and align the mesh. |
| The **Calibration** step will not open | Fewer than two views have a stone photo and a white frame. | Load them. |
| Warning "different exposure / ISO / white balance" | The frames were shot with different settings. | Reshoot with locked settings, or shoot RAW. |
| "no white frame" | The view has no white frame. | Load one; the photo cannot be calibrated without it. |
| "X % of the stone photo is clipped" | The stone photo is overexposed. | Lower the exposure, or load a second, shorter exposure. |
| "not linear (8-bit or tone-mapped)" | The photo is a JPEG or tone-mapped. | Shoot RAW. Colors stay usable but less certain. |
| Few usable pixels in a view | A large edge band, many exclusions, or a very dark stone. | Reduce the edge band; check the mask legend for what is excluded. |
| The render is too bright or too dark everywhere | The backlight or the camera is not what you chose. | Check the backlight and its panel size and distance; use measured curves or a filter set. |
| Only the outline of the stone is wrong | Poor alignment. | Realign in the Locate window; widen the edge band. |
| The difference map shows a pattern | An unmodeled zone, inclusion, or window. | Add zones (try **Suggest from the Photos**, which reads this fit's difference maps), mask the inclusion, or paint the polished windows. |
| One held-out view is far off | A bad mask or alignment in that view, or a zone seen only there. | Look at that view's difference map. |
| The metamer spread is large | The camera data cannot fix the color. | Use measured camera curves, more views, a larger or thicker piece, or immersion. |
| "These amounts ran into their limits" | A fitted value hit its allowed range. | The stone may be more saturated than the model allows, or the mask is wrong. |
| The first fit after a long pause is slow again | The stored light-path tracing is swept when it is old, so the fit has to trace again. | Wait for the trace; later fits with only color settings changed are fast again. |
| **Accept** is dimmed | The plan is not saved. | Save the plan in the Rough Planner first. |
| "The coordinator does not support color zones. This picture renders on this computer." | The coordinator cannot draw zones. | Nothing is missing in the picture. Update the coordinator if you want it rendered there. |

## Limitations

- One backlight, one color. No color change, no pleochroism, no scattering.
- The camera's sensitivities are a model unless you give measured curves or a filter set. The sRGB fallback is the least certain.
- A frosted or uneven skin hides the body color. Immersion helps most.
- At most four zones plus the base, each a half space, a slab, a cylinder, a prism or a sector.
- Suggestions need a fit first, and are exact only for boundaries seen edge-on.
- The mesh must be aligned within a fraction of a millimeter; the edge band hides part of the error.
- Refining moves plane offsets and radii. Axes, angles, prism phase and the number of sides stay as you set them.
- The planner draws its previews with the face-up color, not a path-traced picture, and shows a color only for a saved plan.
- The tilt curves of a zoned stone are computed with its zones, on this computer or on a coordinator.
- A render job that uses a zoned stone goes to a coordinator only when that can draw zones; otherwise it renders here.
- Under D65 and lamp A the predicted color is only as certain as the metamer spread says. One backlight and a three-channel camera cannot tell apart spectra that differ in the violet below about 430 nm or within the red channel, so a saturated stone can differ by several dE2000 under other light even when the photos are reproduced to the noise. The spread in the report is the honest figure; a second light of a different color temperature would narrow it.
- There are no measured agreement figures yet.
