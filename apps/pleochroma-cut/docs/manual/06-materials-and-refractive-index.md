# 6. Adapting a Design for Another Material

## What You Will Do

This chapter is about a question every cutter eventually asks: *I like this
cut, but I want to cut it in a different gem material -- what do I need to
change?* It covers the built-in material list, building your own custom
material, the Stone tab's Material and RI Override controls,
how a material actually reaches the optimizer, tilt curve, picture and export,
and the gem data on the Stone tab's identity card and the **Material Reference** window
(hardness, toughness, cleavage, specific gravity, care and curves of every material).
Re-angling a design for another material is Chapter 35.

## What Refractive Index Is, Briefly

*Refractive index (RI)* measures how strongly a material bends light. It
determines a stone's *critical angle* -- the angle, measured from a
facet's normal, beyond which light hitting that facet from inside the stone
reflects internally instead of escaping:

```
critical angle = arcsin(1 / RI)
```

A cutting design's pavilion angles are chosen so that light entering
through the crown strikes the pavilion facets steeper than the critical
angle, reflects internally (rather than leaking out the bottom, which shows
as *windowing* -- a washed-out, see-through patch) and exits back out
through the crown towards the viewer. *Birefringence* is a related but
separate property: some materials split light into two rays with slightly
different refractive indices, part of what gives certain gems (peridot,
zircon, and others) their characteristic doubling.

A facet just under the critical angle still reflects about half of the light
that meets it. The Windowing figure counts a spot from half of its light on,
so a stone whose pavilion sits right at the critical angle can read 0 %
Windowing table up while its margin mark is red. Look at Extinction and at
the **Leak** share too, and tilt the stone a few degrees. A pavilion far above
the critical angle can window as well: light that enters through the crown
can then leave through the back.

A cutting design that performs well in one material's RI will not
necessarily perform well in another -- a design cut for diamond (RI about
2.417) at a given pavilion angle may window badly if cut in quartz (RI
about 1.54) at the same angle, because quartz's critical angle is larger.

## The Built-In Material List

The renderer ships built-in materials (including the zoned Ametrine), used both by the picture
in the Design place and as starting templates in the Material Editor. Full dispersion
and color detail for every one is in Appendix C; the figures that matter
for cutting -- refractive index, birefringence, and whether the material
has real absorption bands modeled (which mostly affects render color, not
cutting) -- are:

| Material | n_D | Birefringence (Δn) | Optical character | Absorption modeled | SG | Hardness (Mohs) |
|---|---|---|---|---|---|---|
| Diamond | 2.417 | — | Isotropic | No | 3.52 | 10 |
| Sapphire | 1.768 | −0.0081 | Uniaxial (−) | Yes | 4.00 | 9 |
| Ruby | 1.768 | −0.0081 | Uniaxial (−) | Yes | 4.00 | 9 |
| Emerald | 1.579 | −0.0060 | Uniaxial (−) | Yes | 2.76 | 7.5–8 |
| Zircon | 1.925 | +0.0590 | Uniaxial (+) | Yes | 4.65 | 6–7.5 |
| Alexandrite | 1.743 | +0.0076 | Biaxial (+) | Yes | 3.73 | 8.5 |
| Topaz | 1.627 | +0.0080 | Biaxial (+) | Yes | 3.53 | 8 |
| Spinel | 1.716 | — | Isotropic | Yes | 3.60 | 7.5–8 |
| Quartz | 1.544 | +0.0091 | Uniaxial (+) | No | 2.65 | 7 |
| Tourmaline | 1.639 | −0.0210 | Uniaxial (−) | Yes | 3.06 | 7–7.5 |
| Tanzanite | 1.694 | +0.0090 | Biaxial (+) | Yes | 3.35 | 6–7 |
| Synthetic Moissanite | 2.647 | +0.0415 | Uniaxial (+) | No | 3.22 | 9.25 |
| Cubic Zirconia | 2.158 | — | Isotropic | No | 5.80 | 8–8.5 |
| Aquamarine | 1.577 | −0.0060 | Uniaxial (−) | Yes | 2.72 | 7.5–8 |
| Morganite | 1.577 | −0.0060 | Uniaxial (−) | Yes | 2.86 (derived) | 7.5–8 |
| Chrysoberyl (Yellow) | 1.746 | +0.0076 | Biaxial (+) | Yes | 3.73 | 8.5 |
| Amethyst | 1.544 | +0.0091 | Uniaxial (+) | Yes | 2.65 | 7 |
| Citrine | 1.544 | +0.0091 | Uniaxial (+) | Yes | 2.65 | 7 |
| Ametrine | 1.544 | +0.0091 | Uniaxial (+) | Yes (two color zones) | 2.65 | 7 |
| Pyrope Garnet | 1.714 | — | Isotropic | Yes | 3.74 | 7–7.5 |
| Almandine Garnet | 1.790 | — | Isotropic | Yes | 4.19 | 7–7.5 |
| Spessartine Garnet | 1.800 | — | Isotropic | Yes | 4.18 | 7–7.5 |
| Color-Change Garnet (Pyrope-Spessartine) | 1.760 | — | Isotropic | Yes | 3.92 (derived) | 7–7.5 |
| Grossular Garnet (Tsavorite) | 1.734 | — | Isotropic | Yes | 3.61 | 6.5–7.5 |
| Andradite Garnet (Demantoid) | 1.887 | — | Isotropic | Yes | 3.86 | 6.5–7 |
| Peridot | 1.669 | +0.0360 | Biaxial (+) | Yes | 3.34 | 6.5–7 |
| YAG | 1.833 | — | Isotropic | No | 4.55 | 8.25 |
| GGG | 1.970 | — | Isotropic | No | 7.05 | 6.5 |
| Benitoite | 1.757 | +0.0470 | Uniaxial (+) | Yes | 3.65 | 6–6.5 |
| Andalusite | 1.634 | −0.0100 | Biaxial (−) | Yes | 3.15 | 6.5–7.5 |
| Opal | 1.450 | — | Isotropic | No | 2.09 | 5–6.5 |
| Glass (N-BK7) | 1.517 | — | Isotropic | No | 2.51 | about 5.5 |
| Glass (F2) | 1.620 | — | Isotropic | No | 3.60 | about 5.5 |
| Rutile | 2.613 | +0.2957 | Uniaxial (+) | Yes | 4.25 | 6–6.5 |
| Precious Opal (White) | 1.450 | — | Isotropic | No | 2.09 | 5–6.5 |
| Precious Opal (Black) | 1.450 | — | Isotropic | Yes (dark body) | 2.09 | 5–6.5 |
| Labradorite | 1.5625 | +0.0080 | Biaxial (+) | No | 2.69 | 6–6.5 |
| Moonstone | 1.523 | −0.0080 | Biaxial (−) | No | 2.58 | 6–6.5 |
| Titanite (Sphene) | 1.894 | +0.1226 | Biaxial (+) | Yes | 3.53 | 5–5.5 |
| Nanosital | 1.620 | — | Isotropic | Yes | 3.00 (derived) | 7 |

**Stones whose look comes from the inside.** Precious Opal (White), Precious Opal (Black), Labradorite and Moonstone show play-of-color, schiller or adularescence. These are not part of the material but a choice of the design (Chapters 27 and 28); choosing one of the four materials switches its effect on. **Opal** is the plain body-color opal.

**Titanite (Sphene).** It has more fire than diamond (B–G dispersion 0.058 against 0.044) and a birefringence of 0.12, so the back facets show doubled through the table; it is yellow-green, with its strongly colored ray lying in the table. Its indices are measured values from 1887 at three wavelengths; its color follows a measured spectrum of a Madagascar crystal. Typing *Sphene* or *Titanite* finds it.

**Nanosital.** It is not a mineral but a manufactured glass-ceramic: tiny spinel crystals grown inside a glass, sold in many colors as an imitation of sapphire, ruby, emerald, tsavorite, peridot, topaz, spinel, garnet and other gems. It is singly refractive; its index of 1.620 is the middle of the 1.60–1.63 that GIA measured on 60 stones, and its dispersion of 0.015 is the maker's own figure, so its fire may be a little low. Its default color is a cobalt blue; green (nickel), yellow and orange (manganese), red (gold), pink (neodymium and erbium), yellow-green (praseodymium) and colorless are Color Variants, with band positions from GIA's spectra and strengths that are estimates. The Material Reference files it under **Glass**. Typing *Nano Gem* or *glass-ceramic* also finds it.

**Chrysoberyl (Yellow).** It uses the published wavelength-dependent curves of the mineral, which give the birefringence of +0.0076 (Chapter 29, "Curves for the Extraordinary Ray").

Several of these colors are not invented: Tanzanite, Aquamarine, Spessartine,
Tsavorite, Demantoid and Peridot are fitted to measured absorption spectra, and
Appendix C names the source of each.

The SG and Hardness columns are the typical figures for the species, with the sources and
ranges in Appendix C and in the Material Reference (see "Gem Data and the Material
Reference"). Three SG figures are derived from cited figures and are marked so.
Tanzanite's 1.694 and Peridot's 1.669 are the program's *model values* of the
middle index (nβ) of those two-axis crystals, not literature values; Appendix C
prints them beside GIA's measured ranges.

## Gem Data and the Material Reference

Every built-in material carries, besides its optics, a short record of how the stone behaves in the hand: how hard it is, how tough, whether it cleaves, how it breaks, how heavy it is, and how to care for it. The program shows this record in two places, the identity card of the Stone tab (the short version) and the **Material Reference** window (all of it), and prints it in the command line's `info` and `materials` reports (see "From the Command Line"). The web app and the Android app show the same facts on their material cards.

**Values are typical for the species.** Every figure is the one a gemological or mineralogical reference prints for the species or variety, not a measurement of your stone. Two stones of one material can differ (a zircon's density, for example, runs from 3.90 to 4.73), and the window says so with a range wherever a source gives one. The program shows a value only when a source prints it, and it names the source. A field no source gives stays empty and reads **Not recorded**; a toughness that no source grades reads **Not graded**. Nothing is estimated to fill a gap.

### Gem Data on the Stone Tab

The Stone tab (Chapter 33) shows the short version on its identity card, at the top, because it describes the material and not an effect. The facts are:

- *Chips* after RI, Critical and Dispersion, in this order: **SG** (specific gravity, for example `SG 3.60`), **Mohs** (hardness, for example `Mohs 7.5–8`) and the toughness grade (for example `Toughness Poor` for a topaz, or `Toughness Fair–good` where the grade is a range). Pointing at a chip says what the figure is, for example "Mohs is an order of scratch hardness, not a measure."
- The cleavage line, "Cleavage: ..." under the chips, for example `Cleavage: Perfect basal {001}` for a topaz or `Cleavage: None` for a material without any. It is muted text when the cleavage is no risk. When it is one (perfect, good or distinct), the line turns amber and carries a warning mark, so a cutter sees it before choosing a design.
- **Material Details...** at the foot of the card, which opens the Material Reference on this material for everything else: fracture, parting, the care note, the sources, the weight and the curves.

A field with no source is *left out* of the card: a chip that no source fills does not appear, and the card never prints "Not recorded". The Material Reference is where an empty field reads **Not graded** (toughness; the tooltip says "No published toughness grade for this material.") or **Not recorded** (any other field; the tooltip says "No gemological source gives this value."). There is no *unconfirmed* tag anywhere: a value is either cited or absent.

The Material Reference also opens from the **...** menu of the identity card (**Material Reference...**), from **Help > Material Reference...** and from the command palette (**Material Reference**, Chapter 19).

The facts are hidden when the design has no material (`(none)`) or a typed **Custom RI...**, since there is nothing to describe. A custom material without gem data of its own shows "No gem data yet — add it in the Material Editor" instead, and the link opens the editor; Chapter 29 describes the Gem Data section that fills it. A library row you are only browsing shows the facts of the material the row is shown as.

### Dispersion in the Stone Tab: B–G and F–C

The **Dispersion** chip on the identity card shows the *B–G dispersion*, the figure every gemological reference prints. A diamond reads `Dispersion 0.044`. It is the difference between the index of refraction in violet light (the Fraunhofer G line, 430.8 nm) and in red light (the B line, 686.7 nm), and it measures how widely the stone spreads white light into colored flashes, its fire.

Two conventions exist for the same property. *F–C dispersion* takes the spread between 486.1 nm (blue-green) and 656.3 nm (red). It is a narrower interval, so its figure is smaller: for a diamond 0.026 against 0.044, in general about 0.58 times the B–G figure. Optical glass catalogs and the *Abbe number* (Appendix A) are built on F–C, and so is the Material Editor: its **Dispersion (Fire ΔnF-C)** slider and its coefficient readout take and show F–C (Chapter 29). The chip's tooltip names the convention and gives the other figure.

The program never shows a bare number without a way to tell which convention it is. Wherever a figure is read-only, it is B–G: the chip, the Material Reference table and details page, and the command line. Wherever you type or fit a curve, it is F–C. Both figures are computed from the same index curve of the material, so a custom material's B–G comes from the curve you gave it.

One thing to know when comparing with a book: the number is the program's model curve, not the book's. For most materials the two agree to the third place (diamond 0.0444 against the published 0.044). For two of the synthetic materials the program's curve differs from the published figure: synthetic moissanite 0.112 against 0.104, and rutile 0.312 against 0.330. Appendix C lists the handbook values beside the model's.

### The Material Reference Window

The **Material Reference** is a window of its own, so it can stay open beside the design. Escape closes it, and the **?** button opens this chapter. It opens from the Stone tab (the card's **Material Details...** button and the **...** menu), **Help > Material Reference...** and the command palette. Opening it again brings it forward on the material you asked for.

**The table.** The header reads "40 built-in materials and ‹number› of your own. Click a column heading to sort; open a row for its curves, spectra and colors." (just the built-in count when you have no custom materials). Under it are:

- A search field, "Search by name, species, system, optic character or cleavage".
- Filter chips with counts: **All**, **Natural**, **Synthetic**, **Glass** and **My Materials**.
- On the right, **Dispersion** with a **B–G** | **F–C** switch. B–G is the default; your choice is remembered. Its tooltip reads: "B–G: the figure gem references print, n at 430.8 nm minus n at 686.7 nm. F–C: the optical figure, 486.1 to 656.3 nm, which the Material Editor uses. Both come from this material's index curve."

The columns are **Material** (with a **Synthetic**, **Glass** or **Mine** tag where it applies), **Crystal System**, **Optic Character**, **RI** (n_D of the base curve: the ordinary index, or the middle index of a two-axis crystal), **Biref.**, **Disp.**, **SG**, **Hardness** (the Mohs bar and value), **Toughness** and **Cleavage**. A dash means the value is not recorded. Click a column heading to sort by it, and click again to reverse; the sorted heading is cyan with an arrow, and rows without a value always sort last. The footer says what the table shows and how it is ordered, for example "41 materials, hardest first. Values are typical for each species; a dash means not recorded."

At narrow widths the window drops the less important columns instead of cutting the table off: under 1000 px wide **Optic Character** and **Biref.** go, and under 760 px **Crystal System** and **SG** go too, so **Material**, **RI**, **Disp.**, **Hardness**, **Toughness** and **Cleavage** always stay. The web editor folds at the same widths.

From the keyboard, Up and Down move the selection, Enter opens the details, Ctrl+F goes to the search field and Ctrl+C, while the table has the focus, copies the table. On the details page Up, Down, Page Up, Page Down, Home and End scroll the cards.

Four buttons sit under the table:

- **Copy Table** copies the rows you see, tab-separated with the column headings and in the order shown, ready to paste into a spreadsheet. The toast reads "Copied *n* materials as a table." The Dispersion column carries the convention in its heading (`Disp. (B–G)` or `Disp. (F–C)`).
- **Preview As** shows the stone in the selected material without changing the design, exactly as **Preview As...** in the Stone tab (Advanced interface) does (see "Preview As...: Looking at Another Material"). The amber badge names the preview, and **Back to Design** ends it.
- **Edit Material...** or **Duplicate as Custom...** (the button between them; its name depends on the selected row, and it is dimmed while no row is selected). On a row tagged **Mine**, one of your own materials, it reads **Edit Material...** and opens the Material Editor on that material, whichever material the open design uses; saving goes through the editor's usual path, and the design's material does not change. On every other row it reads **Duplicate as Custom...** and starts a new custom material from the selected one, as described for the details page below.
- **Open Details** (the primary button) opens the details page of the selected material.

**The details page.** The same window swaps to the details page; **All Materials** returns to the table with your selection, sort and scroll position kept. The header shows a swatch split in two (the face-up color in daylight and under a 3200 K incandescent lamp), the name, the family line and chips: the refractive-index range, **Biref.**, **Disp.** (B–G), **SG**, **Mohs** and, in cyan, **Color change** when the material changes color between the two lights. Two or three buttons sit beside it:

- **Edit Material...** (only on a material of yours) opens the Material Editor on this material: its name, optics, crystal data, gem data, crystal axis, per-axis curves, inclusion families, play of color, color and dispersion section, all as you saved them (Chapter 29). The design's material does not change, and the Overwrite question appears when you save under the same name.
- **Duplicate as Custom...** starts a new custom material from this one (Chapter 29). One of the eleven materials of the editor's Load Preset Template (Diamond, Sapphire and so on) opens the editor with that template loaded and the gem's specific gravity filled in. Any other built-in opens it under the name "Custom *Name*" with its refractive index, its dispersion (F-C), its birefringence, its crystal system and optical character and, for a two-axis crystal, n-beta minus n-alpha, and its specific gravity, all taken from the built-in's own data. The toast reads "Started from *Name*: index, dispersion, birefringence, crystal data and specific gravity. Its exact index curve and its color are not copied." A material of yours opens the editor on all its saved values under the name "*Name* Copy", so that Save makes a new material.
- **Preview As** (primary) previews the stone in this material.

Below, the page has cards in this order: Durability and Cutting, Optics, Refractive Index, Designs That Work Here, Absorption Spectrum, Color by Direction and Light, Color Variants, Effects and Sources. From 1100 px wide they sit in two columns (the first four on the left, the rest on the right); in a narrower window they stack in that same order, one under the other, and the Optics card shows its fields in two columns from 620 px.

- **DURABILITY AND CUTTING.** The facts a cutter needs first: hardness (the Mohs bar and value), toughness, cleavage, parting (only for a material that has one) and fracture, the crystal, and the weight: the specific gravity with its range and how much heavier or lighter than diamond a stone of the same size is, and, with a design open, a line such as "This design: about 1.32 ct at 7.0 mm". A small amber icon on a field means a source note follows under it, and an amber **Sources differ:** note appears where two sources disagree. Then the care paragraph.
- **OPTICS.** Crystal system, optic character, birefringence, critical angle, principal indices, dispersion model, default axis, pleochroism (none, dichroic with two colors, trichroic with three), inclusions and color pattern.
- **REFRACTIVE INDEX.** A line for each principal direction with its n_D: one for an isotropic material, two (ordinary and extraordinary, ω and ε) for a one-axis crystal, three (α, β, γ) for a two-axis one. The chart plots n against wavelength from 380 to 780 nm with the Fraunhofer lines G, F, D, C and B marked along the top; a steeper line means more dispersion. Under it, a readout such as `nD 1.7427 (β) · Dispersion B–G 0.0171, F–C 0.0100 · Abbe 73.9` gives both conventions and the Abbe number side by side, and a model line states where the curve comes from. Hover over the chart for a crosshair with the wavelength and each index. A birefringent material's B–G is read on its base curve, the ordinary index or, for a two-axis crystal, the β index.
- **DESIGNS THAT WORK HERE.** The designs of your library whose computed RI range holds this material's index; see "Designs That Work Here".
- **ABSORPTION SPECTRUM.** A curve for each ray (a chip with the ray's own daylight color turns it on and off) over a strip of the visible colors. **Absorption** shows how much light each wavelength loses, **Transmission** how much passes through a stone of the width stated in the tooltip. A one-line summary names the strongest bands and a provenance line says where the spectrum comes from, including whether it is estimated. **Bands...** unfolds the full list: ray, center, width, peak and shape. If you pick a color variant (below), its spectrum replaces the default.
- **COLOR BY DIRECTION AND LIGHT.** One row for each ray and a bold **Face up** row, in two columns: **Daylight** and **Incandescent** (a 3200 K lamp). A line explains a color change where there is one, and says that the face-up color assumes the material's default crystal axis and a 7 mm stone, or the open design's width.
- **COLOR VARIANTS.** The material's color variants, as in the Material Editor (see "Color Variants and Pleochroism"): swatch, name, the first source line and an **Estimated** chip where it applies. Click one to see its spectrum and colors on the page. **Use for Design** appears when a design is open and a variant other than the default is picked; it applies that variant to the design like picking its tile in the Stone tab. If the design is in another material, it also switches the design to this one, which makes two undo steps (the material, then the color).
- **EFFECTS.** The inclusion and play-of-color effects the material switches on, in one line, or a note that there are none.
- **SOURCES.** Where the values come from, by group, the last card. It is shown only when the material has sources.

A custom material has the same page. A field you did not enter reads **Not recorded**, and the Sources line reads "Entered by you" followed by your source text.

### Where Sources Disagree

The program names a primary source for every value and keeps a second one as a note when two disagree. The rules:

- **Mohs hardness.** The figure is the GIA care page's, widened by the Handbook of Mineralogy where it differs (spinel: GIA gives 8 and the Handbook 7.5–8, so 7.5–8 is shown). For a synthetic the Gems & Gemology table gives the figure (synthetic moissanite 9.25; the Handbook gives 9.5 for the natural mineral, and the note says so).
- **Toughness** is the GIA care page, otherwise the GIA Gem Cleaning and Display Chart, otherwise the figure for a synthetic from the 1997 Gems & Gemology table. A material none of them grades (both glasses, benitoite, titanite and Nanosital) reads **Not graded**.
- **Cleavage, parting and fracture.** These come from the Handbook of Mineralogy, which gives Miller indices; where GIA or the 1997 table disagrees, the Handbook's value is shown and an amber **Sources differ:** line names the other (alexandrite, synthetic moissanite). Where two sources index the same cleavage on different axes (tanzanite, peridot), the Handbook's setting is shown and the note names the other.
- **Care** is the GIA care page; the International Gem Society's articles stand in only where GIA has none (benitoite, rutile, titanite).
- **Nanosital** has no Handbook or GIA care page: its fracture and its care note (it keeps its color through the heat of casting) come from the 2026 Gems & Gemology study of glass-ceramics, and its Mohs 7 is the maker's figure, which the note says. No source gives its toughness or cleavage, so they read **Not graded** and **Not recorded**.
- A value taken over from the species or from the end-members of a mixed stone carries a basis note, for example "Taken from the end-members pyrope and spessartine." (Color-Change Garnet), "Values of the opal species." (the Precious Opals) or "Values of the chrysoberyl species; only the care note is taken from alexandrite." (Chrysoberyl, Yellow).

**Specific gravity.** A figure is *cited* when a source prints it, and *derived* when the program computed it from cited figures. A derived figure carries the word "Derived" and its working: Morganite's 2.86 reads "Derived: midpoint of the cited range 2.80-2.91." because GIA prints only that range, and the Color-Change Garnet's 3.92 reads "Derived: range merged from two Gems & Gemology studies (3.83-3.88 and 3.93-4.00); representative is its midpoint." Nanosital's 3.00 reads "Derived: mean of the three faceted glass-ceramics in Gems & Gemology 62(2), 2026 (3.06, 2.93, 2.97), 2.99, rounded to 3.0; the study measured 2.85-3.42." Every input of a derived figure is cited. The garnets' densities describe the gem, not the pure end-member of the mineral (pyrope 3.74, almandine 4.19). Appendix C lists every source with its address.

### From the Command Line

The command line has the same data. `pleochroma-cli info DESIGN` prints, under the design's **Material** line, a Gem Data block: Mohs, toughness, cleavage and fracture on one line, then **SG** with its range, **Care** and **Sources** (and a **Note** line where sources differ). With `--json`, `material.gem_data` holds every field and each source with its address. `pleochroma-cli materials` prints the table of this window (`--sort`, `--desc`, `--filter natural|synthetic|glass|custom` and `--dispersion bg|fc` work as the window's controls do); `pleochroma-cli materials NAME` prints one material's details, with `--bands` adding the absorption bands and `--curves FILE.csv` writing the refractive index of every direction against wavelength. The CLI's own README lists every option.

## One List of Materials

Every material picker in the app -- the Stone tab's Material and Preview as
combos, the New Design dialog's Starting Material combo, the Retarget target,
the Rough Planner's material and the material editor -- shares one list: all
built-in materials (Ametrine included) and every custom material you have saved, in
one alphabetical list: a custom material is sorted in by its name, so one named
*Aaa* comes first. Whichever picker you open, you see the same materials in the same
relative order. The Design Settings material combo adds "(none)" at the top and
"Custom RI..." at the end, and shows a custom material named like a built-in one as
"name (custom)".

## Where the Stone's Material Lives: The Stone Tab

The design's material, refractive-index override and body color are set in one place,
the **Stone** tab of the side panel (Chapter 33), reachable from the Design place
whatever tab is open (the panel's tab row, its rail when it is folded, the View menu, or Ctrl+Alt+1).
Each change is an edit of the design and one undo step. The
Design Settings panel of the Tiers tab keeps the geometry and the metadata (gear, symmetry, mirror,
title, header lines, footnotes, index offset, printed proportions) and shows the
material as a compact read-only chip -- material, color swatch and refractive index --
with an **Edit in Stone Tab** link.

To see the stone in another material without changing it, use **Preview As...** in the
Stone tab (Advanced interface; next section). Nothing can leave
the picture on a different material from the design's without a visible amber badge.

## The Crystal Axis of a Material

A material that is not isotropic has a crystal axis, the direction that decides its color and
its doubling in a stone cut from it. Each built-in material brings its own. A custom material
uses the table normal unless you give it a default in the Material Editor's **Crystal Axis**
row (see the field table in Chapter 29). A design's own setting, made in the **Crystal Axis** section
of the Stone tab, wins over both. Chapter 25 explains the axis, the Second Axis of two-axis
materials, and the presets named by the color they give face-up (**Best Blue Face-Up**,
**Violet Face-Up**, **Strongest Color Change**, and **Best Green Face-Up** when one
direction of the stone is green).

## Custom Materials

Building a material of your own, in the Material Editor, has a chapter of its own: Chapter 29 (Custom Materials and Color Patterns). It covers the Material Editor's fields, the dispersion coefficients, the curves for the ordinary and the extraordinary ray, the body color, and Color Patterns. Everything below works the same for a built-in and a custom material.

## RI Override vs. Material

The Stone tab (the Design Settings panel above the tier table shows
the same material as a read-only chip with an **Edit in Stone Tab** link) holds:

- **Material** -- the combo described above: `(none)`, every built-in, your
  own custom materials, and a final `Custom RI...` entry. Picking a name
  sets the design's material by name. **Custom RI...** opens a field for the index,
  in both interfaces: type it and press Enter, and the design has that index and
  no material name, in one undo step. As long as nothing is typed, Escape, or
  picking a material, keeps the design as it was. "(none)" clears both. Use
  Custom RI for a species with no built-in preset and no custom material of your
  own yet.
- **RI Override** -- in the Advanced interface, click the **RI** chip, or choose
  **RI Override** in the card's **...** menu; a field opens under the chips. Leave
  it empty to use the material's own refractive index. A number greater than 1.0
  overrides it; press Enter. The material keeps its
  own dispersion: its index curve is moved to the value you type, so that it reads
  your number at 589.3 nm. A curve that is not already of the simple Cauchy form
  is replaced by the Cauchy curve that is exact at 420, 589.3 and 620 nm and close
  in between. When the moved curve cannot exist, because an index would not stay
  above 1 or the principal indices would lose their order, a flat curve at your
  number is used instead; it has no dispersion, so the stone shows no fire. A
  number that neither can hold is not applied, and the material keeps its own
  curves.
- The **RI** and **Critical** chips on the identity card show what is in use. In
  the Advanced interface the RI chip is also the button that opens the override.
  The effective RI resolves
  in this order: your typed override, else the selected material's own real
  RI (built-in or custom material), else the index the
  design's file records. Critical Angle is `arcsin(1 / effective RI)` in
  degrees. The Material Reference gives the critical angle at the lowest index of a
  doubly refractive gem, which can be a little larger; it names the index it used.
- The **Dispersion** chip on the same card -- read-only, the material's B–G dispersion
  (Diamond reads 0.044); see "Dispersion in the Stone Tab: B–G and F–C". The
  **SG**, **Mohs** and **Toughness** chips and the cleavage line after it give the
  material's specific gravity, hardness, toughness and cleavage; **Material Details...**
  opens the rest (see "Gem Data on the Stone Tab").
- **Color** (the COLOR section, announced as *Body Color*) -- the design's own color,
  shown as a grid of tiles, five to a row, with the chosen entry's name and description
  under them. The tiles are, in this order:
  *Material Default* (the material's own color), the *color variants* the
  program ships for the material (Rubellite, Verdelite and Indicolite for a
  tourmaline, Pink and Yellow for a sapphire), *your own saved variants* for this material, the nine generic
  presets (Clear, Blue, Red and so on) *only when the material has one color in
  every direction* (Diamond, Spinel, the garnets, glass, a custom material that
  is not birefringent), and a final **Custom** tile (its entry name is Custom...). Each tile
  shows the face-up color of the entry (a stone with two body colors shows split tiles), and the line under the tiles names the color
  of each direction for a pleochroic entry (*Along the Axis: Blue / Across the
  Axis: Green*). The variants and what they mean are the subject of "Color
  Variants and Pleochroism". Choosing **Custom** opens the color
  editor under the tiles with three sliders: **Tone** (how light or dark, 0 black
  to 100 white), **Saturation** (how rich, 0 gray) and **Hue** (the basic color
  in degrees around the color wheel). For a stone whose crystal shows a
  different color in different directions, the editor has one such color for each
  direction (see below). **Use Picker...** offers the
  hue/saturation/brightness picker instead; the sliders then show the picked
  color's tone, saturation and hue. Press **Apply Color** to use it (one step
  you can undo); **Cancel** changes nothing. The girdle width also sizes the
  face-up color the Optimize tab predicts (Chapter 8).
  The color of a gem depends on its size: the same absorption looks deeper in a
  larger stone. The editor therefore shows the color you chose in stones of four
  sizes: 3 mm, 5 mm and 10 mm wide, and "This stone", which is as wide as the
  design's girdle width, or 7 mm while none is set. For a material with a
  different color in each direction it shows the face-up color and the color of
  each direction instead. The design keeps
  the color as an absorption spectrum per millimeter, so a larger stone in the
  same design is rendered deeper and a smaller one lighter.
  Under the swatches a badge reads "Reachable (Delta E 0.8)", with the color
  difference from what you asked for, or, in amber, "Not fully reachable with the
  seven-band color model: the closest color is Delta E ‹difference› away. Try less
  saturation or a lighter tone." Very
  rich or very light-and-rich colors are not all reachable; lower the
  saturation or change the tone. The presets above still apply
  at the size of the design.
  The same entry shows when the design holds a color that is not one of the
  presets (one read from a file or made in the color editor). A Custom color
  made for one material stays while you only apply other changes to the same
  material; choosing another material gives the stone that material's own
  color, because a color made for the directions of one crystal does not fit
  another. Choosing a preset, a variant or *Material Default* replaces it.
  The web app has the same editor, solves in its background worker
  and renders the full color in the picture.
  The same editor opens from two more places: **Pick...** in the Gem Material
  Editor (Save keeps the color in the material) and **Custom
  Color (Tone, Saturation, Hue)...** in the color control of **Preview Color** (while previewing) and of a
  library row. Those two change only the view; the Stone tab's Color section is
  the one that changes the design (one undo step).

**Simple and Advanced.** The Simple interface (Chapter 17) leaves out the Stone tab's
RI Override (which shows its own "Some advanced settings are in use" note when it holds
a value) and the Design Settings panel's Symmetry Order, Mirror and Apply Symmetry controls, the Extra Header
Lines and Footnotes boxes, Index offset (teeth), and the printed-proportions row.
Hidden controls still apply: when one of them holds something other than its
default (an RI override, extra header lines, footnotes, a printed proportion, an
index offset other than zero, Mirror on), the panel shows the line "Some
advanced settings are in use. Switch to Advanced to see them." The **?** in the
panel's header opens this section.

**Export agrees with the on-screen figure.** Export Edited .asc, Save,
and the cutting-sheet export all resolve the design's Material the
same way the **RI** chip does -- so a custom
material's own refractive index reaches the exported `I` line and matches
what you see on screen, with no separate *which RI did the export actually
use* question.

**Limitation.** One small estimate does not resolve custom materials:
the live margin bar that appears under an angle field while you type in it. It
is measured against the built-in materials only. For a design whose Material is a custom material with no
explicit RI Override, that bar can differ a little from the margin mark on the tier row until
you commit the angle. The Solid-view windowing-risk hatch, the margin mark on the tier row,
the traced pictures, the exports and the cutting sheet all use the custom material's
own index. An RI override (Advanced interface) that equals the custom material's
value keeps even the typing estimate in agreement.

### Color Variants and Pleochroism

A *color variant* is a named color of one material: *Pink* for a
sapphire, *Rubellite* for a tourmaline. It is a complete absorption spectrum
for every direction through the crystal, not a single tint, so a stone that
shows a different color in different directions (a pleochroic stone: sapphire,
tourmaline, alexandrite, tanzanite and most other colored crystals that are not cubic)
keeps that behavior when you give it another color. Everything else about the
stone stays as it is: refractive index, dispersion, birefringence, crystal axis,
inclusions. Only the color changes, and only in this design: a variant never
becomes the material's default and never changes another design.

**Why one row per direction.** A one-axis crystal (uniaxial: sapphire, ruby,
tourmaline, quartz, beryl) has two colors, **Along the Axis** (light vibrating
across the crystal axis, the color you see looking along it) and **Across the
Axis** (light vibrating along the axis). A two-axis crystal (biaxial: tanzanite,
alexandrite, topaz, andalusite, chrysoberyl) has three, **α**, **β** and
**γ**. The Custom editor therefore shows one color row for each direction
of the stone's material, with a swatch for each and a face-up swatch for what
the stone shows from the table. A pleochroic stone never becomes one flat color
through this editor or the list: a material that has one color in every direction
(cubic crystals, glass) gets one row, and the others get the rows their crystal
needs. The direction rows are seeded from the stone's current color, so a small
change of hue keeps the stone's dichroism. Which direction you see face-up
depends on the stone's Crystal Axis (Chapter 25).

**The list.** The Stone tab's **Color** tiles and the **Color**
control's list (Chapter 9) offer the same entries, in this order:

1. **Material Default**, the material's own color.
2. The built-in variants of the material.
3. The variants you saved for this material (below), each under the name you gave it.
   They sit in the same flat list, after the built-in ones; the list has no group headings.
4. The nine generic presets, only for a one-color material.
5. **Custom...**, always last.

A design that has no material name (its material is only a guess from the
refractive index) lists no variants, because a variant belongs to a named material;
choosing the row the design already sits on changes nothing. A pleochroic material
never offers the generic presets, because a preset is one
color in every direction and would flatten the stone. For a pleochroic entry the
line under the tiles (and the tooltip of the row in the Color control's list) names the
color of each direction. A stone with a single color on such a material is
described in the paragraph *A Single Color on a Pleochroic Stone*.

**Where the built-in variants come from.** Many are fitted to measured
absorption spectra of the variety, mostly taken with polarized light, for example
those of the Caltech Mineral Spectroscopy Server and the GIA studies of the causes
of color; the others are built from published band positions. A variant is marked
**Estimated** when its spectrum is not a measured one of that variety or when its
strength was chosen for a typical face-up color rather than measured, which is true
of almost all of them: the tooltip of the entry begins with **Estimated** and says
which part is estimated, the Color Variants section of the Gem Material Editor shows
an **Estimated** tag, and the zone variant list adds "(Estimated)". An estimated
variant is a reasonable starting point, not a measured stone. Each variant keeps its sources; the Material Reference shows the first of them on its **COLOR VARIANTS** card.

The same beryl color (Heliodor, Red Beryl, Goshenite) is offered for Aquamarine,
Emerald and Morganite. It is defined relative to the crystal axis, and each
material's own default Crystal Axis (Chapter 25) decides which direction you see
face-up, so the same variant looks different on the three. The face-up swatch of a
variant is drawn the same way: the color of the stone seen through the table with
the material's default Crystal Axis, not an average of the directions, while the
tooltip names the color of each direction.

**Save as Variant.** In the Custom editor, **Save as Variant...** asks for a name
(a suggestion in Title Case is filled in), saves the finished colors for this
material in your library, and applies them to the design in one undo step. The
variant then appears in the color list for every design of that material,
and only for that material (it has the directions of that crystal).

**Variant Changed: Update.** A design stores its own copy of the variant it
uses, so it looks the same without your library, on another computer and in the
browser, and it does not change when you edit or delete the variant later. When
the library's variant of the same name has changed since the design took it, the
Stone tab says **Variant Changed** and offers **Update**, which copies the
current numbers into the design as one undo step. If the variant was deleted, the
design keeps its copy.

**Color Variants (Material Editor).** The Gem Material Editor has a **Color
Variants** section (Chapter 29) to look at, rename, duplicate and delete
variants.

**A Single Color on a Pleochroic Stone.** A design can hold one color for all
directions: one of the nine presets, or a single color from a file. It is drawn
exactly so. On a material that has one color in every direction nothing is wrong.
On a pleochroic material the color list shows
**Legacy: ‹name› (No Pleochroism)** and the Stone tab shows **Legacy Color: No
Pleochroism** with two buttons: **Convert...** opens the Custom editor with that
color on every direction, to adjust each direction (**Apply Color** stores it as a Custom Color for every
direction even if you move no slider), and **Nearest Variant**
replaces the color with the built-in or saved variant (or the material's own
color) that is closest to the design's color face-up. Nothing changes until you press one
(one undo step), so your design is never changed silently.

**Zones.** A zone of a Color Pattern (Chapter 29) takes a variant of the stone's
material as its color too (**From variant** on the zone's card), and a stone with zones takes no body color: its
color is its zones.

**The Color control.** The Color control, a pill with a color dot that sits in the Stone tab
(for a library row and while previewing another material), offers the same list and shows
the variant's own name and swatch (Chapter 9).

## How Low a Refractive Index the Design Works In

A design is cut for one material, but a cutter often asks how much lower in index it
would still work, or whether it would suit a very high one. The Stone tab answers with
a hint at first and with a traced range once the app has computed it.

### The Pavilion Hint

Under the RI chips of the Stone tab's identity card, on a row of its own, a chip reads
for example "Pavilion needs RI 1.50 or more (P2)". It comes from the pavilion angles
alone: the shallowest pavilion tier (the culet is left out) decides, and the chip names
it. Hover the chip for the reason: in a material below about that index, light entering
through the table leaks out through that tier. Tilted views and light entering through
the crown are not counted, which is why the hint never appears on a cutting sheet. It
shows while the traced range is not computed yet; then the traced chip takes its place.

### The Traced RI Range

The traced range is the app's own estimate, and it is always called an estimate. It
traces the design as cut, with the same angles and no retarget, in a flat, clear,
non-dispersive material of each index in turn, table up and tilted by 10° on the four
profile axes. The lower end is the smallest index from which every tested step up
to the design's own index passes the windowing check. An index fails if its table-up
or tilted windowing is above 16 % and exceeds the design's own value for that same
reading by more than 8 percentage points.

The upper-end estimate uses the tilted readings. An index fails if tilted brilliance
falls more than 8 percentage points below the design's own tilted brilliance. It also
fails if tilted extinction is above 32 % and exceeds the design's own tilted extinction
by more than 10 percentage points. The app shows the lower end as "and up". The
upper end is available in the command-line trace as an estimate. The range is worked
out in the background after a solve and reused while the inputs to the trace stay the same.

The Stone tab's chip then reads "RI 1.58 and up (estimate)". Its hover begins "Pleochroma
estimate: traced at this design's angles, table up and tilted by 10°", then lists the
eight built-in materials nearest above the lower end and "and N more". A click on the
chip opens the RI chart. The command-line report `pleochroma-cli metrics --ri-range`
prints the same trace as a table (index, windowing table up, windowing at 10°,
brilliance at 10°, extinction at 10°) with both ends, and `--json` and `--csv` carry it
too.

### The RI Range Field

A cutting sheet can state a range. In the Tiers tab press **Edit...** on the
Design Settings panel. Under **MATERIAL** the sheet has the row **RI range** with
four choices:

- **Off** (the default when the file states no range): the sheet shows the design's own
  index and material.
- **From File**, available only when the file states a range (a `.gcs` file's `ri_min`
  and `ri_max`, or the `[meta]` keys of a `.psdd`, Chapter 11). It is preselected then,
  and the stated range is never replaced silently.
- **Estimate**: the sheet carries Pleochroma's own estimate, the traced range, and
  labels it so, for example `1.58 and up (Pleochroma estimate; Sapphire 1.768)`. The design stores
  only the choice, never a number; the sheet shows the range of the design as it is
  when the sheet is written. While the range is traced, the field's preview reads
  "Pleochroma estimate (computing...)", and an export waits with "Computing the RI
  range...". **Export Without Range** writes the sheet at once without the range,
  **Cancel Export** writes no sheet. While the design is
  not solved, the preview reads "Pleochroma estimate (shown once the design is solved)".
- **Type**: two boxes open, **Lowest RI** and **Highest RI (optional)**. Leave the
  second one empty for a range without an upper end; it prints as "and up". A typed
  range is your own statement and prints without the word "estimate".

Setting the field is a normal design edit: it can be undone and it marks the design as
unsaved. Chapter 36, "The RI Range Row", shows how each choice prints on the sheet.

### The RI Chart

The RI chart opens from the traced chip, or from **RI Chart...** in the **...** menu of
the Stone tab's identity card. It plots windowing table up and at 10°, and brilliance
and extinction at 10°, against the refractive index, on one shared percentage scale.
The range is shaded, the windowing limit is a line, and the built-in materials are
ticks along the bottom (custom materials get none), with chips for the materials the
design works in and a line of the ones it is outside. While the upper end is not
checked, it is drawn as a dashed line marked "uncalibrated". The footer holds
**Queue Material Check Set**.

### Designs That Work Here

The Material Reference window (above) has a section **DESIGNS THAT WORK HERE**
for the selected material. It lists the designs of the whole library, your own
**Mine** designs first and then the library's others, whose stored range contains the
material's index, each labeled "(estimate)", at most 50 with "and N more"; a click
opens the design. The list always shows designs of your local library. While you
browse a remote library its rows are dimmed; switch back to the local library to
open one. The ranges are
stored when the editor computes the range of a library design, and in one go by
**Library > Compute RI Ranges...** (the menu item is in the Advanced interface). The batch goes through every
design that is not hidden, your own designs first, then the rest; with thousands
of designs it takes hours; the coordinator, when one is set up and Live Compute
allows it, traces designs beside this computer, as in the tilt-curve batch. It shows its progress, can be
cancelled and carries on from where it stopped; a range is computed again when the
design's angles have changed. **Hide** (or Escape) puts the running batch aside, and the chip
in the status strip or **Show the Running Library Batch** brings it back (Chapter 2). While none are stored, the section reads "No RI ranges
computed yet" with a **Compute RI Ranges...** button.

### The Material Check Set

**Queue Material Check Set** queues 12 still renders of the open design, to look at
quartz and a very high index by eye: the design's own material, Quartz and Cubic
Zirconia, each table up and tilted 10° (through the Stone Pose, Chapter 2), each in
the Light Tent and in Daylight, with the size, samples and compute that the Export
dialog remembers. When the design's own material is Quartz or Cubic Zirconia that one is
not doubled, and 8 renders are queued. The action sits in the RI chart's footer, in
the **...** menu of the identity card and in the command palette (Chapter 19); a toast
says "12 check renders queued." The jobs appear in the **Render Jobs** window (Chapter 23)
labeled "‹design› · check · ‹pose› · ‹light› · ‹material›", for example
`Round · check · tilted 10° · Daylight · Quartz`. The material is last, so
**Copy to Materials...** (Chapter 23) replaces it. The files are named the same way, for
example `Pentalume - check - tilted 10 deg - Daylight - Cubic Zirconia.png`. Every picture
shows the whole stone, whatever the zoom on screen. When the set cannot be added, no job is
added.

## Inferred Material: A Guess, Never a Fact

An imported `.asc` file carries only an `I` line -- a bare refractive index,
never a species name. So when a design's Material is unset (`(none)`), the
app looks for the nearest built-in preset within 0.02 of the design's own
effective RI and shows it as a labeled *guess*, never as though it were a
recorded fact:

The badge reads `Sapphire? (from RI 1.76)` and has a **Set Material** button beside it.

You'll see this badge in three places, always the same wording: the Stone
tab (under the Material combo), the inspector's Preform tab
(next to the Eff. RI line), and the detail card of a library design with
no material name of its own. The printed cutting sheet's header shows the
same guess text in its "Material" row for an unnamed design, so a printed
sheet never states a species as fact that the app itself is only guessing
at.

Hovering the badge lists any OTHER built-in presets within the same 0.02
tolerance, so you can see what else was close before trusting the nearest
one. Clicking **Set Material** writes the shown name into the design's
Material as an ordinary, undoable edit (Ctrl+Z reverts it like any other
change) -- once a name is set, the guess badge disappears everywhere at
once (there is nothing left to guess), and the name reaches the saved
`.psdd` file and Export Edited .asc the normal way. If nothing built in
is within tolerance, no badge is shown at all -- the app never forces a
guess onto a material it cannot place.

## The Margin Mark on a Tier Row

Each pavilion tier (a tier whose code starts with P) shows, among the marks at the
right end of its row, how many degrees
its authored angle sits above the design's own effective critical angle,
color-coded:

- **Green** (Safe) -- 2 degrees or more of margin, for example `+15.6°`.
- **Amber** (Marginal, with "thin" in front of the figure) -- less than 2 degrees, but still past the critical
  angle. A small edit, a manufacturing tolerance, or a different material
  could tip this into windowing.
- **Red** (Windows, with "window" in front of the figure, for example
  `window -0.5°`) -- already below the critical angle for the design's
  current effective RI. Light leaks straight through this facet.

A *crown* tier (a code starting with C) shows a margin too, suffixed "(est.)"
-- an ESTIMATE of whether light entering through that crown facet (rather
than straight down through the table) would still reflect off the
design's own main pavilion facet on the same side of the stone, derived from Snell's law at the crown
facet plus the plain pavilion margin above. It follows exactly one ray in
one cross-section and ignores every other path light actually takes
through a real stone, so treat it as a rough guide, not a certainty --
never the same weight as a pavilion row's own plain margin. A girdle tier
(angle 90°, see Chapter 7), a horizontal tier (the table or the culet, angle
0°), or a crown tier in a design with no pavilion tier at all to estimate
against, shows a plain dash.

The same color-coded bar appears live in the inspector's Tier tab, next
to the Angle field itself, updating as you type -- so a pavilion angle you
are about to apply shows red, with its margin and a one-line reason,
*before* you leave the field or press Enter.

## `Preview As...`: Looking at Another Material

The picture always shows the design's own material. When you want to see the same
stone in another material (a sapphire as a ruby, say) without changing the design, use
**Preview As...** in the Stone tab (Advanced interface). It works in three ways:

- **It is explicit.** A preview starts only when you pick a material in **Preview As...**.
  Choosing a material in the Stone tab's Material combo, the Design Settings panel or
  anywhere else edits the design (one undo step) and never leaves a hidden preview behind.
- **It is visible.** While it is on, an amber badge, **Previewing ‹material›: not the
  design's material**, shows in the Stone tab, on the picture, in
  the Design Settings panel and in the Export and Tilt Video dialogs (which also state
  which material they will use). The picture, exports and tilt videos use the preview
  material; the tier table and the optimizer keep using the design's own material.
- **It ends with one button.** **Back to Design** returns to the design's material and
  clears any preview color. **Save & Apply** in the material editor and a color
  taken from the Rough Planner also end it, because they change the design's material.
  While a preview is on, edits to the design (including its material) still go to the
  design; the preview material stays as it is until you press Back to Design.

A *library row* you are only browsing has no design material to preview against. The
Stone tab shows the name of the material the design is drawn in, marked **View only**,
and offers a **Material** and a **Color** for the view alone; the choice is remembered
as the app's preference for library rows and is
never saved with the design. The row starts out in the material its design file
names, when it names one (with the file's refractive index and body color), else in the
material its previews were drawn in, else in the one its refractive index points to.

## Which RI Each Part of the App Actually Uses

| Consumer | RI source |
|---|---|
| The **RI** and **Critical** chips of the Stone tab, and the RI on the material chip of the Design sheet | Built-in, custom or override |
| Export Edited .asc / Save / cutting sheet | Built-in, custom or override |
| Tier table's margin marks | Built-in, custom or override |
| Optimize | Built-in, custom or override |
| Tilt curve | Built-in, custom or override |
| The picture (every view mode) | Built-in, custom or override |
| Retarget dialog | Built-in, custom or override |
| Solid-view facet-map hatch overlay | Built-in, custom or override |

## Loading a Design: The Material Suggestion

Loading a library design never changes the refractive index its file records
on its own. If that index is within 0.01 of a built-in preset's own n_D,
the status strip's Details (Chapter 5) offers "Set material to X (RI ...)?"
-- accepting it sets the design's material to that preset (for the
optimizer, tilt curve and picture to use its real dispersion), but if that
preset's own n_D would otherwise move the *exported* RI by more than 0.01,
the app pins an explicit RI override to the recorded index first, so accepting the suggestion never silently changes what a
subsequent export writes. Dismissing it ("No Thanks") leaves the design
exactly as loaded, with no material name set at all.

To adapt the angles of a design to another material, let Retarget propose them: Chapter 35.

## Authored Versus Effective Refractive Index

The app keeps two distinct notions of *the design's RI*: the AUTHORED
value (the legacy `.asc` `I` line as last imported, before any material
selection or override) and the EFFECTIVE value (override, else a resolved
material's own n_D, else the authored value as a last resort). Every scoring, rendering and export
path uses the effective value. The `.psdd` design file keeps
the authored value separate, so it survives a Save / reopen round trip
on its own, with no `.asc` beside it (see Chapter 11).

## Next Steps

Continue to Chapter 7 for a full worked example of building a design from
nothing, using the New Design dialog and putting the tier form, constraints,
and Solve together in practice.
