# 29. Custom Materials and Color Patterns

## What You Will Do

This chapter continues Chapter 6. Chapter 6 covers the built-in material list and the Stone tab's Material and RI Override controls; this chapter is about building a material of your own in the Material Editor: its fields, the refractive-index curves of the ordinary and the extraordinary ray, the color of the material, and Color Patterns, the zones of different colors that a custom material can carry.

## Custom Materials

![The Gem Material Editor.](../../../../assets/material_editor.png)

Press **New/Edit Material...** in the Stone tab (Chapter 33) to open the Material
Editor, which opens on the design's material. To change another material of yours, open the
Material Reference (Chapter 6), choose it in the table (rows tagged **Mine**) or on its details
page and press **Edit Material...**: the editor opens on that material, whichever material the
design uses, and saving it does not change the design's material. Its fields are:

| Field | Control | Notes |
|---|---|---|
| Load Preset Template | combo | Starts you from Custom, or from one of eleven built-ins (Diamond, Sapphire, Ruby, Emerald, Tanzanite, Synthetic Moissanite, Zircon, Topaz, Spinel, Quartz, Cubic Zirconia) as a base to tweak. |
| Material Name | text field | Rejected with a warning if it matches a built-in material's own name. |
| Refractive Index Curve | switch: **Simple** / **Coefficients** | **Simple** uses the two sliders below. **Coefficients** types the curve as a Sellmeier or Cauchy fit and hides those two sliders -- see "Dispersion Coefficients (Sellmeier and Cauchy)". |
| Refractive Index (nd) | slider, 1.30–3.20 | Shown while the curve is **Simple**. |
| Dispersion (Fire ΔnF-C) | slider, 0.000–0.210 | Shown while the curve is **Simple**. This is the F–C figure (486.1 to 656.3 nm), the optical one. The Stone tab's Dispersion chip and the Material Reference show the B–G figure of the same curve instead, the one gem references print (Chapter 6, "Dispersion in the Stone Tab: B–G and F–C"). |
| Birefringence (Δn = ne − no; Δn = nγ − nα for a two-axis material) | slider, −0.050 to +0.100 | Zero means isotropic. |
| Crystal System | combo | Cubic, Tetragonal, Hexagonal, Trigonal, Orthorhombic, Monoclinic, Triclinic. |
| Optical Character | combo | Isotropic, Uniaxial (+), Uniaxial (−), Biaxial (+), Biaxial (−). |
| Biaxial nβ − nα | slider | Only shown when Optical Character is one of the two Biaxial choices. |
| Crystal Axis | **Not Set** / **Set**, then **Tilt** and **Azimuth**; for a biaxial material a **Second Axis** with a **Turn** | Shown for every material that is not isotropic. The default direction of the material's crystal axis (for a biaxial material, the axis of the largest index). A design takes it unless it sets its own (Chapter 25). |
| Per-Axis Curves | **Simple** / **Curves**, then **Curve For** | Shown for every material that is not isotropic. **Curves** types a Sellmeier or Cauchy fit for the extraordinary ray of a uniaxial material, or for the alpha and gamma rays of a biaxial one (see "Curves for the Extraordinary Ray"). |
| Gem Data | section, optional | Hardness (Mohs), toughness, specific gravity, cleavage, fracture, care and your source for the material -- see "Gem Data". Leave it empty if you do not know them. |
| Inclusion Families | **Add Family**, up to four | Needles, plates or random needles that give the material its own silk (Chapter 27). |
| Play-of-Color | enable, then **Imitates**, **Pattern**, colors, **Purity**, **Coverage**, **Reseed** | Lets the material show the flashes of an opal or a labradorite (Chapter 28). |
| Gem Body Color & Transmission | nine swatches and **Pick...** | Clear, Blue, Red, Green, Violet, Yellow, Pink, Teal, Amber, or **Keep** for a saved color that matches none of them. **Pick...** opens the color editor (see "Body Color"). A birefringent material keeps one color for each direction. |

Buttons: **Delete**, **Cancel**, **Save**, and **Save & Apply** (saves, then
makes it the design's material as one undo step; it ends a running preview, and for a
library row it becomes the material that row is shown as). Enter does the same as **Save**.

### Gem Data

The optional **Gem Data** section holds what you know about how the stone behaves in the hand, so that the Stone tab's identity card (its SG, Mohs and Toughness chips and the cleavage line) and the Material Reference (Chapter 6) can show it for your material as they do for a built-in one. The section's caption reads "Gem Data" with the word "Optional" beside it, and a line says "Entered by you. Leave a field blank to leave it unrecorded. These values show on the Stone tab and in the Material Reference." Every field is optional. A field left blank is left out of the Stone tab's card and reads **Not recorded** in the Material Reference. A cutter's own stone rarely has Miller indices to hand, so the text fields take plain words.

| Field | Control | Notes |
|---|---|---|
| Mohs | two number fields, *from* and *to* | 1 to 10. Enter one number in both for a single value. Blank is not recorded. |
| Toughness | two combos, *from* and *to* | GIA's words: Very Poor, Poor, Fair, Good, Excellent, Exceptional, or Not Recorded. The same word in both for a single grade. |
| Specific gravity | number field | The density compared with water, for example 3.53; above 0 and up to 30. It sets the carat weight the Material Reference estimates for your design. Blank is not recorded (the field shows "Not recorded" as its hint). It is a typed number, not a slider. |
| Cleavage | text | For example `Perfect basal {001}` or "None". When the text starts with Perfect, Good or Distinct, the Stone tab shows the cleavage line as a warning. |
| Fracture | text | For example "Conchoidal". |
| Care | text, 200 characters at most | A short note, for example `Avoid sudden temperature changes while dopping.` |
| Source | text | Where the figures come from: your notes, a book, a supplier's sheet. |

The section does not change anything about how the stone renders or how a design is solved. Its figures are saved with the material in your library and travel with a design that uses the material, in a `[material.custom.gem_data]` table of the `.psdd` file (Chapter 11). The table is written only when at least one field is filled. A value the program cannot read, such as a Mohs figure outside 1 to 10, loads as not recorded, with a note.

Wherever the program shows gem data for a custom material it marks it as yours: the Stone tab's card and the Material Reference's details page read "Entered by you" under Sources, followed by your own source text, and the table tags the material **Mine** (the **My Materials** filter lists them). A custom material with no gem data shows "No gem data yet — add it in the Material Editor" on the Stone tab's card, and that link opens this editor.

**Starting from a built-in.** In the Material Reference, **Duplicate as Custom...** (under the table, or on a material's details page) starts a new material from any built-in. One of the eleven materials of the **Load Preset Template** list opens the editor with that template chosen and the gem's specific gravity filled in. Any other built-in opens it under the name "Custom *Name*" with its refractive index, its dispersion (F-C), its birefringence, its crystal system and optical character and, for a two-axis crystal, n-beta minus n-alpha, and its specific gravity, taken from the built-in's own data; its exact index curve and its color are not copied. **Duplicate as Custom...** on a material of yours opens the editor on all its saved values under the name "*Name* Copy".

### Dispersion Coefficients (Sellmeier and Cauchy)

The two sliders describe a material's refractive-index curve with just two
numbers: the index at the yellow sodium line (nd) and the spread between the
blue and red lines (ΔnF−C). The program builds a smooth Cauchy curve through
them. That is enough for most gems. When you have a published fit instead --
a glass data sheet, or a paper on a synthetic crystal -- switch **Refractive
Index Curve** to **Coefficients** and type the fit itself. The stone is then
traced with exactly that curve, on the graphics card and on the processor
alike.

**Model.** Pick the equation your source uses. The wavelength λ is always in
micrometers (µm), so 589 nm is 0.589.

- **Sellmeier, 3 Terms:** n² = 1 + B1·λ²/(λ² − C1) + B2·λ²/(λ² − C2) +
  B3·λ²/(λ² − C3). Fields B1, B2, B3, C1, C2, C3. This is the form glass
  catalogs print, and what the built-in Diamond, Sapphire and glass entries
  use.
- **Sellmeier, 1 Term:** n² = 1 + B1·λ²/(λ² − C1). Fields B1 and C1. If your
  source gives two terms, use the 3-term model and enter 0 for the unused B
  and C.
- **Cauchy:** n = A + B/λ² + C/λ^4 (λ to the fourth power). Fields A, B (µm²)
  and C (µm^4); C is often 0.

Each B is a strength with no unit; each Sellmeier C is a resonance wavelength
squared, in µm². So C = 0.01 means a resonance at 0.1 µm = 100 nm, deep in
the ultraviolet. A typical glass has C values like 0.006 and 0.02 (resonances
at 77 nm and 141 nm) and one large C (about 103, an infrared resonance).

**Copy From.** For the Sellmeier 3-term and Cauchy models, the **Copy From** combo fills the fields with the coefficients of a built-in material of that model (Glass (N-BK7), Diamond, Sapphire, ...). It is the quickest way to a sensible starting point: copy, then change one number and watch the readout. Each model has fields of its own, because the same number means something else in each equation. Go back to a model, and the numbers you typed there are back. **Save** stores the model that is shown. Switching from **Simple** to **Coefficients** starts from the Cauchy fit of the two sliders' values, so the curve you had is the curve you start editing. Coefficients you typed before come back while the sliders still stand where you left them.

**Examples.** N-BK7 glass as a 3-term Sellmeier:

| B1 | B2 | B3 | C1 | C2 | C3 |
|---|---|---|---|---|---|
| 1.03961212 | 0.231792344 | 1.01046945 | 0.00600069867 | 0.0200179144 | 103.560653 |

reads back nd 1.5168 and an Abbe number of about 64.2. A Cauchy fit of a
similar crown glass: A = 1.5046, B = 0.0042, C = 0 gives nd 1.5167,
ΔnF−C 0.0080 and an Abbe number of about 64.4. Use a decimal point (a decimal
comma works too when there is no point) and plain digits; 1e-3 is accepted.

**The live readout.** Under the fields you see nd (the sodium D line, 589.3
nm), nF (blue, 486.1 nm), nC (red, 656.3 nm), ΔnF−C and the *Abbe number*,
(nd − 1) divided by (nF − nC). A low Abbe number means strong dispersion and
lots of fire (diamond is 55, a crown glass about 64). Below that is a small
plot of n against wavelength from 380 to 780 nm. The vertical scale fits the
curve itself, so a nearly flat curve still looks like a curve; read the two
numbers at the left edge of the plot for the range.

**Errors (Save is disabled).** Each field that is not a number is outlined in
red with a plain message such as "'abc' is not a number". Beyond that, the
curve as a whole must be usable, and the red line under the fields says what is
wrong:

- *A C value puts a resonance at ... nm, inside the 300-800 nm range.* A
  resonance in the range the stone is rendered in makes the index jump to
  infinity there. This is nearly always a unit slip: C is the resonance
  wavelength squared, in µm², so a resonance at 600 nm is C = 0.36 and one in
  the ultraviolet at 100 nm is C = 0.01.
- *The refractive index comes out as ... at ... nm. It must stay above 1.* The
  signs or sizes of the coefficients do not describe a real material.
- *The refractive index cannot be calculated.* A division by zero or a negative
  square somewhere in the range.

The program never saves a curve it cannot render; the check runs again when
you press Save.

**Warnings (amber, Save still works).** These mark curves that are possible but
usually a typing slip:

- the index rises with wavelength somewhere between 380 and 780 nm (real gems
  fall from violet to red; check the signs);
- the Abbe number is outside 5 to 120;
- the index is the same at the blue and red lines, so the stone shows no fire.

**What is stored, and what else uses it.** The coefficients are stored with the
material in your library and, when a design uses that material, in the
design's `.psdd` file next to the plain nd and ΔnF−C numbers. Those two
numbers are always the curve's own, so the Effective RI chip and the
cutting-sheet export agree with the readout on nd. The traced views trace with the
full curve, on the graphics card and on the processor alike. So does a
coordinator: every render request carries the whole material, including its Sellmeier
or Cauchy coefficients, so a high-resolution export, the share of a live picture
and the frames of a tilt video that a coordinator traces show the same color play as
your own computer. Nothing has to be installed on the coordinator for that. Two
things to know:

- An **RI Override** on a design moves the curve so that it reads the typed
  number at 589.3 nm, for that design only, and the material keeps its own
  dispersion. A flat curve is used only where the moved one cannot exist, and a
  number that neither can hold is not applied (Chapter 6). This works for any
  material, built-in or custom.
- Switching an existing material back to **Simple** and saving replaces the
  curve with the Cauchy fit of nd and ΔnF−C (the sliders start from the
  curve's own values). The coefficients are not kept. Picking a template proposes
  an nd and a ΔnF−C and so switches the section back to **Simple**.

### Curves for the Extraordinary Ray

A birefringent crystal has more than one refractive index, and each of them changes with wavelength in its own way. Most built-in materials give the main curve (the ordinary ray, or the middle ray of a two-axis crystal) its own dispersion and add the birefringence as one constant. A few have a published curve for the other ray or rays too, and for those the program uses the curve, not the constant, on the processor and on the graphics card alike.

| Ray | Materials |
|---|---|
| Extraordinary ray of a one-axis crystal | Quartz, Amethyst, Citrine, Ametrine and Rutile, **Sapphire** and **Ruby** (Malitson and Dodge, 1972), **Synthetic Moissanite** (Wang, 2013) and **Benitoite** (a separate Cauchy curve for each ray, with the ordinary ray's dispersion corrected to the published 0.039) |
| Alpha and gamma rays of a two-axis crystal | **Alexandrite** and **Chrysoberyl (Yellow)** (Walling, 1980), and **Titanite (Sphene)** (fitted to indices Busz measured at three wavelengths in 1887) |
| One constant offset | Zircon, Tourmaline, Emerald, Aquamarine, Morganite, Topaz, Tanzanite, Peridot, Andalusite, Labradorite and Moonstone, because no per-ray dispersion was found for them |

What changes for the stones with a curve:

- The birefringence is a curve, not one number. Sapphire's extraordinary index lies 0.0085 below the ordinary one at 400 nm and 0.0080 below at 700 nm (0.0081 at the sodium line, the figure the table above shows). Alexandrite's spread is 0.0085 at 380 nm and 0.0074 at 780 nm.
- Chrysoberyl (Yellow) uses Alexandrite's published curves, which give it a total birefringence of 0.0076.
- The doubled images of a birefringent stone separate a little by color, and the direction in which the extraordinary ray is displaced follows the index at each wavelength. This also applies to Quartz, Amethyst, Citrine, Ametrine and Rutile.
- A material without a curve keeps the constant birefringence.

**In the Material Editor.** A material that is not isotropic has a **Per-Axis Curves** row with **Simple** and **Curves**. **Simple** keeps the one main curve plus the constant birefringence. **Curves** shows a **Curve For** choice: **Extraordinary Ray** for a one-axis material, or the alpha and the gamma ray for a two-axis one (the main curve is the beta ray). Each curve has the same fields as the main curve (Sellmeier or Cauchy, with **Copy From**, a live readout and the same checks). Switching to **Curves** starts from a Cauchy fit of the main curve and the birefringence, so you edit from the stone you had. Curves you typed before come back while those numbers are unchanged. A two-axis material needs both curves, and **Save** stays disabled while a needed curve is unusable. A two-axis pair is used only if the alpha curve stays below the beta (main) curve and the gamma curve above it at every wavelength from 380 to 780 nm; otherwise the pair is ignored and the fixed spreads apply. The curves are stored with the material in your library and as `dispersion_model_e`, `dispersion_model_alpha` and `dispersion_model_gamma` tables of `[material.custom]` in a design; they are written only when used.

### Body Color

Under **Gem Body Color & Transmission** the editor offers nine swatches. **Keep** appears when the material has a color that matches none of them: the color it was saved with, or the one you picked last. **Pick...** opens the color editor with tone, saturation and hue, the same one the Stone tab uses (Chapter 6, "RI Override vs. Material"): the sliders, the color picker (**Use Picker...**), four swatches for four stone sizes and a badge that says how close the material can come to the color. For a material that shows a color for each direction the editor has one color for each. **Apply Color** makes the color the material's color, and **Save** keeps it. The material keeps the full color, so it looks deeper in a larger stone. Picking one of the nine swatches afterwards replaces it.

A material can bring its color as a recipe, for example in a design file from somebody else. The editor then says "This material's color comes from a physics recipe made in another build. Picking a color here replaces it with a fixed color; the recipe stays saved with the material." It marks no swatch, and the crystal system and the optical character stay locked until you pick a color. Saving without a pick changes nothing. In the Stone tab the color tiles are off for such a material, with the note "This material defines its own color." A color that was set before the material was chosen still wins until you choose **Default** in the color tiles.

### Colors and the Girdle Width

The built-in colors, the color presets and the nine swatches are shown as they look face-up in a stone of 7 mm: the swatch, the color control's dot and the render agree, and with no girdle width set the stone is rendered as a 7 mm one. Setting the **Girdle Width (mm)** in the Stone tab (the same value as in the Preform tab) scales the color from there: a bigger stone is darker and more saturated (a 10.87 mm green cubic zirconia stays green, only deeper), a smaller one paler. Colors made with **Pick...** and the color variants are per millimeter and follow the girdle width the same way, with 7 mm assumed when none is set. There is only this one width; it is saved in the design and can be undone.

### Where a Custom Material Lives

Saving writes the material to your library. Every material list of the program reads it from there, so it is there the next time you open the program or another design. A design that uses a custom material also carries a copy of it in its own `.psdd` file: the refractive index, dispersion, birefringence, color and color pattern, specific gravity if set, crystal system, optical character, the coefficients if you typed them, the crystal axis you gave it, its inclusion families, its play-of-color and your gem data. The copy is there so that the design opens with its real optics on a computer whose library has no material of that name. You never edit it; **Save** writes it and **Open...** reads it (Chapter 11).

### Color Variants in the Material Editor

The Material Editor has a **Color Variants** section that shows and manages the
named colors of a material (Chapter 6, "Color Variants and Pleochroism"). Its
**Material** box lists your custom materials, then the built-in materials, and
starts on the material of the picture. Below it each variant is a row
with a swatch, its name and a detail line: the first source line for a built-in
variant, "The material's own color" for the first row, or "Saved by you". An
**Estimated** tag marks a built-in variant whose spectrum is not a measured one of
that variety or whose strength was chosen for a typical face-up color, which is
true of almost all of them; its hover note says which part is estimated. The hover
note of every row also names the color of each direction for a pleochroic material.
Many built-in variants are fitted to measured spectra, mostly polarized; the
detail line of a row says what its color rests on.

The buttons of a row:

- **Rename** (your saved variants only) turns the row into a name field. Enter
  or **Save** keeps the new name, Escape or **Cancel** the old one.
- **Duplicate** copies any row into a saved variant of your own, named "‹name›
  Copy" (made unique if needed), which you can then rename and use. This is how
  you start from a built-in variant.
- **Delete** (your saved variants only) asks in the row before it deletes:
  **Delete** or **Keep**. Deleting or renaming a variant never changes a design:
  every design that used it keeps its own copy.

A custom material keeps its variants when you rename the material, and
loses them when you delete it.

A custom material's own color can have one color for each direction too: for a
one-axis or two-axis material, **Pick...** under **Gem Body Color & Transmission** opens the
editor with one row for each direction, and **Save** stores them with the
material.

The built-in variants and the Material Default are fitted per millimeter of path
and calibrated for a stone 7 mm wide, so they look the same in a stone of that
width and scale from there with the girdle width (see "Colors and the Girdle
Width"). A few built-in materials have a Material Default fitted per
model unit, which scales a little differently at sizes far from 7 mm; the
swatches in the list are always taken for a 7 mm stone.

## Color Patterns

A custom material normally has one color all through. A **Color Pattern** gives
it zones of different colors: a pink core inside a green rim (a watermelon
tourmaline), two halves, bands, or sectors. Patterns are made in the Color
Pattern Editor, a window of its own that opens from the Gem Material Editor.

### The Color Pattern Section

Near the bottom of the Gem Material Editor, under the body color, sits a
**Color Pattern** section. What it offers depends on the material:

- *A material with a picked color* shows **Add Pattern...** (hover note: open the
  editor to give the material zones of different colors).
- *A material that has a pattern* shows a strip of small swatches, one per zone,
  with a short summary, and the buttons **Edit Pattern...** and **Remove Pattern**.
  Remove Pattern asks first. The material keeps its base color; only the zones go.
- *A material whose color is not set yet* shows
  "Pick a color for this material first." Press **Pick...** under **Gem Body Color &
  Transmission**, choose a color, and the section then offers Add Pattern....
- *A built-in material that comes with a pattern* (Ametrine) shows its swatch strip
  and "Built-in pattern. Save the material under a new name to change it." The copy
  under the new name can be edited.
- *A material that has zones but no pattern of its own* shows **Edit Pattern...**
  too: its zones open in the pattern editor, and saving stores them as a pattern
  you can edit.

The section also says: "Patterns show in the Path-Traced and Ray-Traced views."
While the pattern window is open, the material dialog shows "The Color
Pattern window is open. Close it to go on with this material."

![The Color Pattern section of the Material Editor with the two halves of Ametrine.](../../../../assets/material_zones.png)

### The Color Pattern Editor

The window is titled with the material's name. Under the title a subtitle gives
the pattern at a glance ("Color pattern · 3 layers · pattern axis along the table
normal"), and a small chip at the left shows the base color and the first zone's
color on a diagonal. The stone is the largest thing in the window: the stage on the
left shows it, with the *layers* of the pattern in a panel on the right. A header
button, **Start From...**, opens a gallery of ready patterns, and **Undo** and **Redo**
icon buttons sit at the right of the header. The footer holds **Cancel** and the
button that keeps the pattern.

**What the pattern is for.** A line under the header says it. On your own design the pattern changes that stone only and can be undone. On a library design, or on a stone shown in a material you picked for the view only, the window works on a preview: **Done** shows the pattern on the stone. It is not saved.

**The stage.** A switch at the top left of the picture chooses the view:

- **Stone** renders the design on view with this pattern in the Path-Traced renderer:
  the open design, or the design selected in the library. It is the view the window
  opens on when there is one. It refreshes a moment after each edit. Without a design
  (a render job, or a library design with only an angle table) Stone is disabled, with
  a hover note saying why, and the window opens on Slice.
- **Slice** shows a flat cut through the stone. It draws the stone's outline at that
  cut as a white line (without a design, a dashed circle one girdle width across stands
  in), outlines the selected zone in cyan, and dims the other zones a little. The zones
  have handles here (see below).
- **Crystal** draws a rod of the pattern along its axis, from slices.

A chip at the top right shows the state of the picture: a green dot with the
renderer's name and the word *refining* while the render adds samples, an amber dot with "Updating..." while a new
pattern is waiting for its render, and nothing once the picture is done. Its hover
note holds the rule that is true for every view: "Patterns show in the Path-Traced and
Ray-Traced views." (see "Where a Pattern Shows").

**The inset.** A small picture at the bottom right shows the other main view: the
slice while Stone is up, the stone while Slice is up (in Crystal it shows the slice).
Its caption reads "Slice 50 % · drag to edit" or "Stone". Click the inset, or its
expand icon, to swap it with the main view. Handles are never drawn in the inset.

**When the stone changes.** The window follows the design on view: an edit in the main window shows here a moment later. When the stone gets another material or girdle width, or another design is on view, a line above the buttons says so and **Done** is off. **Keep as Preset...** opens the gallery, so that the pattern can be kept under a name and used on the new stone.

**The slice rail.** In Slice view a vertical rail at the right edge of the picture
moves the cut along the axis: **Table** at the top, **Culet** at the bottom, and the
position in percent under the thumb. With the stage focused, Page Up and Page Down move
it 5 %.

**Handles and click to select.** In Slice view every zone has handles. The move
handle is a white square with a cyan rim: drag it to move the zone. The size handle is
a cyan circle with a white rim: drag it to resize or turn the zone. While you hover or
drag a handle, a small label names what it changes and its value ("Radius 22 %", "Offset X
3 %", "Start Angle 15°"; in millimeters when the pattern does not scale with the
stone). The selected zone's name sits in a chip under its move handle. A click in the
picture that misses every handle selects the zone under it, so you can pick a layer by
touching it.

**The pattern toolbar.** A bar along the bottom of the stage holds the settings of the
whole pattern:

- **Axis**: the direction the pattern runs along. **Table Normal** runs from the table
  down to the culet; **Across** and **Across Turned** lay it sideways, which turns a
  Watermelon's core from a bull's-eye into stripes. **Custom** shows two sliders, **Tilt** and
  **Turn**, for a direction of your own. The Advanced interface always shows both numbers.
  **Follows Crystal Axis** turns the
  zones with the stone's Crystal Axis, so a pattern made along the crystal keeps
  following it (Chapter 25). Zones that came with the material use their own axis, shown as
  "Imported" and not editable.
- **Edges**: **Sharp** to **Soft**. Left is a hard edge, right is a gradual blend from
  one zone to the next.
- **Size**: **Scales With Stone** (the zones grow and shrink with the girdle width
  set in the Stone tab) or **Fixed in mm** (they keep their millimeter size).

**Start From...** The header button opens a gallery over the window, with the window
dimmed behind it. Every tile is a small picture of the pattern in this stone's own
colors, and its label. Clicking a tile replaces the layers with that pattern and closes
the gallery; the gallery's note says so: "Replaces the layers — Undo brings them back".

- **Typical for the species.** When the stone's material is a species that is known for
  a zoning, the first section, titled **Typical for ‹species›** (for example "Typical for Sapphire"), offers its
  typical patterns on larger tiles with a star (see "Typical Zoning"). They are
  built on the color the stone has. They appear only here, not in a row of their own.
- **Templates.** **Uniform**, **Bicolor**, **Tricolor**, **Banded**, **Watermelon**,
  **Reverse Watermelon**, **Core and Rim**, **Split** and **Sectors**, without the
  ones already shown as typical. Watermelon is a rim around a three-sided core, Bicolor
  and Split divide the stone into halves, Banded adds up to four slabs, Sectors adds
  wedges. Uniform means "no zones": the plain material. The templates bring their own
  colors; change them afterwards.
- **My Presets.** The patterns you kept, and the built-in Ametrine and
  Watermelon Tourmaline. The last tile, **Save Current...**, asks for a name in a bar
  at the bottom of the gallery and keeps the current pattern under it, to use on other
  materials. Hover a preset to show a small cross that deletes it from the list, after
  a question. A preset keeps its colors
  as they were made; on another material it looks the same at the same size, and deeper
  in a much larger stone, just like any body color (see "Colors and the Girdle
  Width").

**Layers.** The panel on the right lists the pattern's layers, *the top layer first*
and the base last; a note under the title says "upper layers cover lower ones". A
pattern has a *base zone* (what fills the stone wherever no other zone is) and up to
*four more zones*. Each layer is a card with a grip for dragging, a swatch (split on
the diagonal for a zone with more than one color), the name, the shape and a short
summary (for example "3-Sided Prism" and "Apothem 22 %"), an eye and a **...** menu. The base card has
no grip, reads "Everywhere else" and "Fills the rest of the stone", shows a lock instead of the eye, and cannot be
deleted, moved or given a shape.

- **Select** a layer by clicking its card (or its zone in the Slice view). The selected
  card gets a cyan border and opens to show its controls.
- **Add** opens a small menu of shapes; the new layer goes on top and is selected. At
  four zones the button is disabled with the note "A pattern holds at most 4 zones
  besides the base."
- **Order.** Drag a card by its grip, press Alt+Up or Alt+Down on a focused card, or use
  **Move Up** and **Move Down** in the **...** menu. A layer covers the ones below it in
  the list. One drag is one step of Undo.
- **...** menu: **Rename**, **Duplicate** (a copy shifted a little so both stay
  visible), **Move Up**, **Move Down** and **Delete**.
- **Rename** in place: double-click the name, type, press Enter.
- The eye hides the layer in the pictures so you can see what lies under it. It
  lasts for this session of the window only: nothing is stored, and a hidden layer is
  still part of the pattern you save.

**The selected layer.** Its card shows:

- **Color**, with the material's kind at the right ("Pleochroic · uniaxial"), and one
  large color tile for each color the zone has (see below). The tile is
  the color itself, with a caption naming the direction. Click a tile to change that
  color.
- **From variant**: **Custom Color** first, then the material's color variants (see
  below).
- In the Simple interface one slider sets the main measure of the shape: **Radius**,
  **Thickness**, **Position** or **Angle**.
- In the Advanced interface, **Shape** as six icon toggles (cylinder, three-sided prism,
  six-sided prism, slab, stripe, wedge, with the names in their hover notes), and then
  one row for each of the shape's own measures (Offset X, Offset Z, Rotation and the
  others).
- A line at the bottom of the card, in the warning color, when the zone is not valid
  (for example a zone whose outer radius is not larger than its inner one). Nothing can
  be saved while it shows.

**Zone Colors.** Some stones show a different color depending on the direction you
look through them (tourmaline is the classic case). A zone's color follows the same
rule as the stone's own color (Chapter 6, "Color Variants and Pleochroism"): the number
of colors a zone can have is fixed by its material. The tiles show it:

- one tile, **Color**, for a cubic or amorphous material;
- two tiles, **Along c** and **Across c**, for a one-axis crystal;
- three tiles, **α**, **β** and **γ**, for a two-axis crystal.

Looking along the crystal axis shows only the Along color; looking across it shows a
blend of both. The colors follow the *stone's* Crystal Axis: the design's own setting
from the Stone tab if it has one, else the material's default from the Material
Editor's Crystal Axis row, else the table normal (Chapter 25). The traced views, exports,
renders on a coordinator and the preview images of the library all use it. This is not the same as the pattern
axis above. A new zone starts in the material's own form. A material that is not
birefringent (a crystal system other than Cubic and a birefringence other than 0 are
needed for more than one color) has one tile only; set a birefringence and a crystal
system in the Gem Material Editor (Advanced interface), save the material, then
reopen the pattern. A zone with one color on a material that has more than one
shows the notice "One color only (older pattern)." with a **Convert**
button, and keeps that color until you convert it. A zone with more colors than
the material has cannot be saved, and the line at the bottom of its card says so. In
the list a zone with several colors shows its colors split on its swatch. The base zone
may have several colors too (see "The Base Color").

*The color picker.* Clicking a color tile opens a picker beside the layers panel,
next to the tile, which gets a cyan border while it is open. Its title names the
direction ("Along the c-axis"). It holds:

- a plane of lightness and chroma at the current hue (chroma grows to the right,
  lightness upward; the part outside the sRGB colors a screen can show is dimmed), with
  a ring you drag;
- a hue strip under it;
- number fields for **L**, **C** and **H**, and a fourth for the hex value;
- **Material variants**: one chip for each color variant of the material; a click
  copies that variant's color for this direction;
- the result in the stone: the color you picked, an arrow, and the color the stone
  really shows ("In the stone at 8.0 mm. Closest absorption, ΔE 1.8."). The color is
  solved for the stone's reference path, like any body color. While you drag, the row
  keeps the last color and says "Working out the color in the stone."; it updates a moment
  after you stop.

**Use Color** keeps the color for the zone; **Cancel** closes the picker and leaves it
alone. Escape closes the picker first; a second Escape closes the window (see below).

*From variant.* The **From variant** menu says where the colors of the zone come from.
**Custom Color** means the colors are your own. Below it comes the stone's material's
own color (Material Default), then its built-in variants (an estimated one carries
"(Estimated)" and its source in the hover note), then your saved variants; picking one
copies its colors, one for each direction, into the zone, so the zone does not change
if you edit the variant later. The tiles then carry the caption "From ‹variant›", with the
variant's name. Clicking a tile of such a zone turns it into Custom Color, starting
from that color. A variant is offered only when it fits the material's crystal.

**Undo, Redo and the footer.** The editor has its own **Undo** and **Redo**, because
the material dialog has none; they are the two icon buttons in the header. The preview
is live, so there is no Apply step. At the left of the footer a dot and a note say
"Unsaved changes" or "Solving colors..." as it applies. At the right:

- **Cancel** closes the window and leaves the material's pattern as it was; if there
  are edits it asks first ("Discard the changes to this pattern?").
- **Save to Material** keeps the pattern for the material and closes the window. For a
  stone (the window opened from the Stone tab or from the **Color** popup) the same button reads **Done**
  and keeps the pattern for this stone.

The save button is disabled while the line under the selected layer says something is
not valid, or while a color is still being solved.

**Escape.** Escape closes the color picker, the gallery or an open menu first. With
nothing of that open it acts as **Cancel**, and asks before discarding edits.

### Typical Zoning

Some species are known for the way their color is zoned: a sapphire grows in
six-sided bands, a tourmaline is pink inside and green outside. You do not need a custom
material or the editor for these. A stone of such a species offers its *typical
zoning* in one click, in its own color, so a blue sapphire bands in its own blue.

| Species | Typical patterns |
| --- | --- |
| Sapphire | **Hexagonal Banding** (three six-sided growth zones in a stronger shade of the stone's color, on a paler body), **Parti Color** (a six-sided core in the stone's color inside a yellow rim, or a blue rim for a yellow stone), **Color Band** (one stronger band that runs along the crystal axis, off center) |
| Ruby | Hexagonal Banding |
| Emerald | Hexagonal Banding, **Core and Rim** (a stronger six-sided core in a paler rim) |
| Aquamarine, Morganite, Heliodor | Core and Rim. These beryls zone from core to rim but do not grow the six-sided color bands of an emerald or a sapphire |
| Tourmaline | **Watermelon**, **Reverse Watermelon**, **Bicolor** (two halves along the axis), **Tricolor** (two layers around a pale middle); pink and green, or the stone's own color where it already is pink or green. A Watermelon or Reverse Watermelon also turns the Crystal Axis through the table: watermelons are cut as slices across the axis, and with the axis in the table plane you look across the rings and pink and green blend to orange. Undo the axis turn on its own if you want the side view |
| Amethyst | **Sectors** (three wedges of 60 degrees around the axis, in the stone's color on a paler body, the sector zoning of a rhombohedral crystal), **Split** (a strong half and a paler half) |
| Citrine, Ametrine | **Split** (a purple half and a yellow half, as in the Ametrine material), **Sectors** (purple wedges in a yellow body) |
| Topaz | **Bicolor** (the stone's color over a nearly colorless half) |

Where the species has color variants (Chapter 6, "Color Variants and Pleochroism"), the
typical patterns use them as the colors of their zones: a Watermelon takes a Rubellite
core and a Verdelite rim, a Parti Color sapphire a Blue and a Yellow variant, an Ametrine-type
split the Amethyst and Citrine variants. The rim of a Parti Color sapphire takes the Golden
Yellow variant where there is one (a deeper yellow, since the rim is a thin zone), else the Yellow. A zone then keeps the pleochroism of its variant.
Where the material has no variant of that name, the zone is colored from the stone's own color.
On a pleochroic stone that color keeps its directions: a zone in the stone's own color is the
stone's variant (or its Material Default), and a paler or stronger shade is made paler or
stronger in every direction, so no typical pattern turns a pleochroic stone into one color. The
templates do the same: on a pleochroic stone every zone has one color for each direction.

A custom material is matched by its name: one called Fluorite offers **Banded** and
**Tricolor**, one called Heliodor or Beryl offers the beryl patterns. Any other material has no
typical patterns of its own, and any stone can still be zoned by hand: **Edit...** in the
**Color Pattern** card of the Stone tab opens the editor. Where the **Color** popup has a
**Color Zoning** section, **Edit Zones...** there opens it too.

The patterns are laid out along the stone's Crystal Axis (Chapter 25), so they turn with it. A
boundary that contains the axis (a Split, a Color Band) runs straight down through the table, so
face up it lies on the axis line. Fluorite is cubic and has no Crystal Axis: its Banded and
Tricolor patterns stand upright in the stone instead, so the bands show as stripes face up.

Layers across the axis (a tourmaline's Bicolor and Tricolor, a topaz's Bicolor) lie parallel to the
table while the axis runs through it: one color in the crown, another in the pavilion, and face up
they blend. Such stones are cut with the axis in the table plane, so the Stone tab then says so
under the typical zoning and offers **Lay Axis in Table Plane**, which sets the Crystal Axis to
**In the Table Plane** in one click.

You find the typical patterns in three places:

- **In the Color popup:** the pill above the picture (and in the Stone tab) opens it. Below the
  colors it has a **Color Zoning** section: one row for each typical pattern, **Edit
  Zones...**, which opens the Color Pattern Editor on this stone, and **Remove Zoning**
  while the stone has zones of its own. A tick marks the typical pattern the stone's zones came from.
  While the colors of the pattern are being worked out, the pill says "Matching...".
- **In the Stone tab:** the same patterns are buttons in the **Color Pattern** card, below **Edit...**,
  under a line such as "Typical Zoning for Sapphire". **Reset to Material Pattern** takes the zoning away.
- **In the Color Pattern Editor:** the section for the species, for example "Typical for Sapphire", of its **Start From...** gallery.

Like every Color Pattern change of a single stone, a typical pattern changes only this stone:
while the picture shows the open design it is one step that **Undo** takes back and Save keeps
with the design; for a library design or a Preview As, only this view changes. A stone that
has zones takes no body color, so the colors in the popup are off until you choose **Remove
Zoning**; **Material Default** then means the material's plain color again.

### A Built-In Zoned Material: Ametrine

Ametrine models the bicolor quartz of the Anahí type. In the crystal, amethyst and citrine grow in alternating sectors about the c axis, and a cut stone usually shows one straight boundary between a purple half and a yellow-orange half. The built-in material has exactly that: amethyst on one side of a plane through the stone's center that contains the c axis, citrine on the other, with a sharp boundary.

To use it, pick **Ametrine** as the design's **Material** in the Stone tab, or look at it with **Preview As...** (Advanced interface). The boundary follows the stone's **Crystal Axis**: it contains the axis and runs straight down through the table, so seen face-up it lies on the axis line the view draws. With the axis through the table (the default) it is the plane x = 0 of the model, along the design's Z axis. Turn the axis with **Set for This Stone** to move the split: in an elongated stone, a split across the length keeps the two colors at the two ends, while a split along the length mixes them face-up, because the light the eye sees crosses the stone from one side to the other and passes through both halves. The picture under "The Color Pattern Section" shows both halves as swatches, with the note "Built-in pattern. Save the material under a new name to change it." Saving Ametrine under a new name makes a custom material that keeps both zones, and its pattern can then be edited.

The graphics card renders Ametrine while **Inclusion Haze** is off; with haze the stone renders on the processor, like every zoned material. The color tiles of the Stone tab and the colors of the **Color** popup are off for it, because its color is its zones. The swatch in the material lists shows the amethyst half only.

Both halves are colors of iron in quartz, per millimeter. The amethyst half is the Anahí amethyst's iron (80 ppm) gamma-irradiated, which gives the color of the Amethyst material. The citrine half is the same recipe after the 450 °C anneal, at about two fifths of that iron, a light yellow. Most light crosses both halves, so a deeper citrine would tint the whole stone orange. The stone darkens with size, like every material whose color is given per millimeter. Not modeled are the six-sector pinwheel of a whole crystal section and the slightly diffuse boundary of natural material. The boundary goes through the center; a stone with the line off center needs a pattern of its own.

### The Base Color

The material's own color and the pattern's base zone are the same color: change it in
the Gem Material Editor and the base zone follows. The exception is a base with more
than one color (one color for each direction) or a base that is a
variant. Its colors can only be changed in the pattern editor, so the dialog's color
box is disabled with the note "Edit this color in the pattern editor."

### Where a Pattern Shows

| Where | What you see |
| --- | --- |
| The Path-Traced and Solid + Path-Traced views | The pattern. |
| Local render jobs (Chapter 23) | The pattern. |
| A coordinator that has the zoning capability (Chapter 10) | The pattern. |
| The Ray-Traced and Solid + Ray-Traced views | The pattern. Ray-Traced renders the zones on the processor. |
| The Solid view | Flat gray, as always. |
| Preview images of the library | The pattern. Editing the pattern refreshes the preview images of the designs on that material; designs on other materials keep theirs. |
| Material chip in the side panel | A strip of the zone colors. |
| Tilt curves and the optimizer | They score light, not color, so the zones do not change their figures. Where a color counts (**Tone**, Chapter 8), it is the base color. |

A render job keeps the zones. A coordinator that cannot draw zones is not asked for the picture; this computer renders it and says "The coordinator does not support color zones. This picture renders on this computer."

The graphics card renders zones. With **Inclusion Haze** on, a zoned stone renders on the processor.

The design's color and the preview color are off for a patterned material; the pattern
editor is the one place its colors change.

## Next Steps

Continue with Chapter 6 for RI Override, Preview As and the margin mark, Chapter 35 for Retarget. Chapter 25 covers the Crystal Axis a material can carry, Chapter 27 the inclusion families and Chapter 28 the Play-of-Color section of the Material Editor.
