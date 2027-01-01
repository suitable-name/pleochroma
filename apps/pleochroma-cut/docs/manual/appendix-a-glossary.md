# Appendix A: Glossary

Terms used throughout this manual, gathered in one place. Cutting-instructions
terms are introduced fully in Chapter 3; optical terms in Chapters 2, 6 and 32.

**A note on preferred terms.** This manual and the app say *cutting
instructions*, not *cutting schedule* (a dated phrase that means
different things in different Commonwealth countries), and *faceting
diagram*, not *facet diagram* (a pre-1960s term for the plain top/bottom
views of a stone). The library's database file is called
`facet_diagrams.sqlite`, which is no statement about the preferred term.

**A note on interchangeable terms.** The app's own UI is not perfectly
consistent about a few of these. *Mast*, *depth* and *scale value* all
refer to the same underlying number in different places: *mast* is what
a cutting machine's gauge reads and what the Solved section of the
inspector's Tier tab shows; *scale value* is what you type into a tier's own
field when its Meets is **Scale**; and *depth* shows up in prose (including this manual)
as a plain-language stand-in for either. They are the same number, not
three different measurements. Similarly, *block* and *tier group* both
sometimes describe the crown/pavilion/girdle split — this manual always
uses *block* for that.

**Abbe number** — A single figure for how strongly a material spreads
colors: V_d = (n_d − 1) / (n_F − n_C), using the refractive index at the
sodium D line and at the blue F and red C lines. A lower number means more
dispersion and more fire (diamond is about 55, a crown glass about 64). It
is built on the F–C interval (see *B–G dispersion*). The Material Editor shows it
live when you type a refractive-index curve as coefficients (Chapter 29), and the
Material Reference shows it on each material's details page (Chapter 6).

**Abraded edges** — A narrow worn band of ground surface along every facet edge, as on a stone that has been worn or knocked about. Set with **Abraded Edges** and **Edge Wear** in the **Girdle & Edges** card of the Stone tab (Chapter 26).

**Adularescence** — The soft, floating sheen of a moonstone. The program draws it with a broad family of plates inside the stone, the Adularescence inclusion preset (Chapter 27).

**Along and Across** — The two colors of a pattern zone (or of a stone) in a
one-axis crystal: the **Along** color, seen looking along the crystal axis, and the
**Across** color, which is blended in when looking across it. A two-axis crystal has
three, **α**, **β** and **γ** (alpha, beta and gamma). A zone shows one color tile for each in the Color
Pattern Editor and needs a birefringent material (Chapters 6 and 29).

**Anchor** — A tier whose depth is fixed without reference to other facets: a
tier cut to a **Center** point (needs no number), or one with a stated size
(Meets **Scale**, **Depth**, **Girdle** or **Table**). Every block (crown,
pavilion, girdle) needs at least one anchor, or its overall size has nothing to
be measured against. The girdle's anchor is a typed **Scale** value or a
**Girdle** thickness on the girdle tier.

**Anti-aliasing (Ray-Traced)** — Smoothing facet and silhouette boundaries by tracing
rays at fixed places in every pixel. Off uses one ray at the center. The 4×, 8× and 16×
settings add more rays from the same sequence of positions.

**Asterism** — A star of light on a gem, the six rays of a star sapphire. It comes from parallel needles that scatter light onto a cone; a true star needs a curved dome, so a faceted stone shows only fragments of one (Chapter 27).

**B–G dispersion** — The figure gemological references print for dispersion: the
refractive index at 430.8 nm (the Fraunhofer G line, violet) minus the index at
686.7 nm (the B line, red). Diamond's is 0.044. The Stone tab's Dispersion chip, the
Material Reference and the command line show it. It is larger than the *F–C*
figure (486.1 to 656.3 nm), which is the one the Material Editor takes and the
*Abbe number* is built on: for a diamond 0.026, in general about 0.58 times the
B–G figure. Both are computed from the same index curve of the material
(Chapter 6).

**Backdrop** — The lit tray under the stone: a matte surface of a chosen reflectance
(**White** 90 %, **Gray** 18 %, **Black** 2 %) lying under the stone out to the horizon
and lit by the lighting rig, or **As Lit**, the lighting's own ground (with As Lit, the
Grading tray has no light from behind the stone, so windows look black). Under the
Grading tray and in the Contrast view the tray stays behind the stone in every view. It
is seen around the stone and through its windows alike; an HDR map ignores
it. It never changes the metrics (Chapter 2).

**Baseline** — The copy of the design that every later change is read against. It
is set when a design opens, after an Optimize or Retarget is applied, and with
**Set as Baseline** in the command bar's **Baseline** menu (Advanced interface),
where **Compare...** shows what changed since it. In the Advanced interface the
figures card over the picture shows each figure's change since it. It lives only
in the session (Chapters 5 and 14).

**Birefringence** — The property of some materials that splits light
entering them into two rays traveling at slightly different refractive
indices. Reported in this manual as Δn, the numeric difference between
those two indices at the sodium D line. Zero for an isotropic material.

**Block** — One of the three vertical sections of a stone: crown,
pavilion, or girdle. A tier's block is determined by its angle, not by
what you intended it to be (Chapter 3).

**Brightness** — Brilliance plus Glare: all the light the face sends you, through the
stone and off its surface (Chapter 32).

**Brilliance** — The light that comes back through the stone to your eye, in percent: 100 %
means that every spot of the face returns light from a direction as bright as white paper.
The reflection off the surface is not part of it (see *Glare*). One of the app's optical
performance readouts (Chapter 32).

**Cauchy equation** — A short formula for a refractive-index curve:
n = A + B/λ² + C/λ^4, with the wavelength λ in micrometers. It describes a
transparent material well across the visible range, and it is what the
Material Editor builds from a refractive index and a dispersion slider
value. You can also type its A, B and C yourself (Chapter 29).

**Center Point** — A choice in a tier's Meets (the segment **Center**): the facets of
the tier are cut until they meet in one point on the stone's axis, the way a pavilion
or a crown is started. It needs no number. A crown or pavilion block whose only anchors
are Center Point tiers is placed by the program, and where it places the block changes
nothing about the stone; when another tier of the block states a depth, the tier follows
from its meets instead. It cannot be used on a girdle tier, a table or a culet, and a
crown and a pavilion that are both placed this way need a girdle thickness on some tier
(Chapter 4). The tier table row reads "center point".

**Centerpoint** — The point on the stone's axis where the facets of a tier meet, at the
culet or at the top of a crown that closes to a point. The cutting sheet says "Cut to
centerpoint." for the tier that makes it, and "Meet P1 at centerpoint" for a tier whose
facets meet a corner on the axis (Chapter 36).

**Chatoyancy** — The narrow band of light across a cat's-eye. It comes from one set of parallel needles that scatter light onto a cone; like asterism it needs a curved dome to show as a clean line (Chapter 27).

**Cheater offset** — A small azimuth (index-wheel) adjustment recorded
against a tier, used when a facet needs to sit slightly off its
mathematically exact index position to actually meet its neighbors
correctly on the real stone. Shown in the cutting sheet (Chapter 36)
alongside the tier's ordinary index.

**Chromophore** — The trace element or defect that gives a gem material its
color, for example Cr³⁺ in ruby or Fe²⁺ in aquamarine. Appendix C names it in
the Color column for most built-in materials.

**Cleavage** — The tendency of a crystal to split along flat planes when struck, set
by its atomic structure. A gem is described by how many directions it cleaves in and
how easily (perfect, good, distinct, imperfect, poor), with the plane's Miller
indices, for example "perfect basal {001}" for topaz. A stone with a perfect cleavage
can split in cutting, polishing and mounting. Glass and opal have none. Shown as the
cleavage line of the Stone tab's identity card (amber when it is a cutting risk) and in the
Material Reference (Chapter 6).

**Code** — A tier's label on the cutting sheet, in cutting mode and in the tier
table, where it starts each row: P1, P2, ... for pavilion tiers, G1, ... for girdle tiers,
C1, C2, ... for crown tiers, T for the table and Culet for the culet. Each letter
is numbered on its own, in the order the tiers are cut, and a concave tier carries
on the count of its side (Chapters 3 and 36).

**Color Pattern** — Zones of different colors inside a custom material, such as a
pink core in a green rim, made in the Color Pattern Editor and shown in the
Path-Traced and Ray-Traced views (Chapter 29).

**Color Variant** — A named color of one material, such as Pink for a
sapphire or Rubellite for a tourmaline: a complete absorption spectrum for every direction through the crystal, so
a pleochroic stone keeps its different colors in different directions when you pick
it. Some shipped variants are fitted to measured spectra, and the others are
estimates from published band positions (they say "Estimated"); you can save your own from the Custom editor with
**Save as Variant...** (Chapters 6 and 29).

**Compare (to Baseline)** — The dialog that diffs the current design's
tiers and masts against the Baseline (Chapter
14). Not a comparison against the proportions printed for the design — see
Deep Solve for that.

**Contrast** — A number from 0 to 100 that says how strongly neighboring spots of the face
differ in lightness: 100 times the mean difference in lightness between neighbors on the
48 by 48 grid. It is Pleochroma's own measure, not an AGS or GIA figure; a high value
means a finely broken-up pattern, not a better grade. Its
relation to the *pattern* wording of Moses et al. 2004 (Gems & Gemology 40(3)) is in
Chapter 32.

**Critical angle** — The angle, measured from a facet's normal, beyond
which light hitting that facet from inside the stone reflects internally
rather than escaping. Set by the material's refractive index: a higher RI
gives a smaller critical angle.

**Crown** — The block of a stone above the girdle, culminating in the
table.

**Crystal Axis (c-axis)** — The direction of a crystal's special optical axis in a cut
stone, as a line: its *tilt* is the angle to the table normal (0 to 90 degrees) and its
*azimuth* the direction it leans toward, counted clockwise seen from above from the
first position of the index gear. It decides a birefringent stone's face-up color and
doubling. The design's own setting, a custom material's default and the material's own
axis apply in that order (Chapter 25).

**Culet** — The lowest point of the pavilion on many cuts, where the
pavilion facets meet at (or near) a point.

**Deep Solve** — A slow, read-only diagnostic that checks a solved design's
geometry against the proportions printed for the design. Never modifies
the design (Chapter 8).

**Design Paths (Paths)** — A search for different, cuttable ways to continue a design,
started with **Explore Paths**: it names what looks weak in the pattern of the face,
tries structural changes that Optimize cannot make, and shows each result as a card with
pictures, one sentence, badges and figures. Nothing changes until you click **Apply**
(Chapter 31).

**Detach / Reattach** — The item in a tier row's menu that exempts a tier's index positions
from automatic orbit-consistency handling, for a deliberately asymmetric
design (Chapter 4).

**Dispersion** — How much a material's refractive index varies across the
visible spectrum, which is what produces *fire* (spectral flare). The app shows it as
*B–G dispersion*, the figure gem references print (diamond 0.044); the
Material Editor takes it as *F–C* (Δn(F–C), diamond 0.026), and the
*Abbe number* V_d (lower means more dispersive) is built on F–C. A custom material
can carry its full curve as Sellmeier or Cauchy coefficients (Chapter 29).

**Doubling** — How far apart, in arc-minutes, the two images of a birefringent stone fall:
the angle between the ordinary and the extraordinary ray as they leave the stone, averaged
over the light it returns. It depends on the crystal axis and is not zero with the axis
through the table, because the returned light also crosses the stone. Shown beside **Axis**
in the figures card (Chapter 25).

**Estimate (RI range)** — The refractive-index range the app traces for a design as cut.
It is always labeled an estimate, on screen and on a cutting sheet, because it is the
app's own trace and not a designer's statement (Chapter 6).

**Extinction** — The part of the face that reads dark and is not a window: the light that
comes through the stone leaves such a spot darker than middle gray (18 % of white). The
card's tooltip names the share that is dark because of your own shadow. One of the app's
optical performance readouts (Chapter 32).

**Face-up tone** — The lightness `L*` and color strength `C*` of the light a
stone returns face-up, worked out from how far that light traveled through the
body color, under the Grading tray. Shown in the Optimize tab's
Tone column and swatches.

**Facet** — One flat cut face of a stone. A single tier normally describes
a whole symmetric family of identical facets (an orbit), not just one.

**Faceting machine** — In the program, your machine's description in the Preferences: whether the dop arm points at the lap center or the mast stands to the side, the arm offset, the lap radius and the sweep range. It decides the direction of the polishing scratches (Chapters 17 and 26).

**Fire** — The light that comes back able to show a spectral color under a small lamp, in
percent of the light on the face, so between 0 and Brilliance. The colored flashes come
from dispersion. One of the app's optical performance readouts (Chapter
32).

**Fracture** — How a crystal breaks where it does not cleave: conchoidal (shell-like
curves, as in glass), uneven, subconchoidal or splintery. Given with the gem data
(Chapter 6).

**Fraunhofer lines** — The dark lines in the sun's spectrum that serve as fixed
wavelengths for measuring refractive index and dispersion. The ones used here are
G (430.8 nm, violet), F (486.1 nm, blue-green), D (589.3 nm, yellow, the sodium line
of n_D), C (656.3 nm, red) and B (686.7 nm, red). B–G dispersion uses the outer
pair and F–C the middle pair. The Material Reference marks all five on its
refractive-index chart (Chapter 6).

**Free tier** — A tier whose Meets is **Vertex** or **Facets**: its depth is
worked out by the solver from where its plane meets its neighbors, rather than
stated directly.

**Gear** — The cutting machine's dividing head: the number of possible
index positions around the stone (96, 80, 77, 72, 64, 120, or a custom
count). Changing a design's gear renumbers every tier's positions (Chapter 34,
"Changing the Gear").

**Girdle** — The narrow band at a stone's widest point, separating crown
from pavilion.

**Girdle thickness** — How thick the girdle band is, measured at the girdle
line where the girdle facets meet (a range when the girdle is not level).
Set it with **Girdle** in a tier's **Meets** row on the inspector's Tier tab, in
millimeters or as a share of the stone's width (Chapter 34, "Setting the
Girdle Size").

**Girdle width** — The stone's width across the girdle in millimeters: its real
size, and the short side of a long outline. Set in the Preform tab's Yield group
(**Girdle Width**) or the Stone tab's Size (**Girdle Width**); it is the same
value in both (Chapter 34, "Setting the Girdle Size"). It sets how deep a colored
stone's color looks; when it is not set the colors are shown for 7 mm (Chapters 6
and 33). Ratios such as D/W and the sizes of a color pattern are measured against
it (Chapters 16 and 29).

**Glare** — The light the first surface of the stone reflects to you. It is counted in full,
whatever the Surface Glare control shows in the picture, and Brilliance leaves it out
(Chapter 32).

**Ground finish** — A facet that scatters light like frost instead of reflecting it as a mirror: a rough surface. The finer grain is Ground (Fine), the coarser Ground (Coarse); a frosted facet is a ground one (Chapter 26).

**Head shadow** — How much of the sky your own head hides when you look
at a stone: the dark reflections a stone really shows. In the light budget it is the light
that would reach you if your head were not in the way. The size is the **Head Shadow**
setting, 0 to 30°, in the **Viewer** card of the Lighting tab (Advanced interface): the
default of 16° is a head about 30 cm away, 10° about 50 cm, 23° about 20 cm and 30° about
15 cm.
It applies to the lit models and is saved with every saved lighting and with a
design's own lighting (Chapter 33).

**Inclusion haze** — A milky veil inside the stone, from clean to milky, drawn by
scattering light from tiny inclusions. One of the material effects of the Stone
tab, saved with the design (Chapter 33).

**Inclusions (silk)** — Needles or plates inside a stone that all point one way and scatter light according to the direction it travels: the silk of a sapphire, the tubes of a tourmaline. A per-design choice in the Stone tab (Chapter 27).

**Index** — The position on the cutting machine's dividing head (its
"gear") where a facet is cut.

**Leak** — Light that goes through the stone and out of the pavilion instead of returning.
It is one of the parts of the light budget. In the zones it is the part of **Dark** that
corresponds to ASET leakage, counted by each spot's strongest path, so it can differ a
little from Windowing (see *Zones (ASET-style)*).

**Level girdle** — A girdle band of the same thickness all the way around. On the
cutting sheet, "Cut to level girdle." is a crown or pavilion tier whose facets all end
on the girdle line the earlier tiers set (Chapter 36); a tier that cuts into the
girdle makes it not level (Chapter 5).

**Light budget** — Where the light on the face ends up, in six parts: Brilliance, Glare,
Head shadow, Leak, Dark sky and Unresolved, which add up to 100 %. The card shows it in
the block **Where the light goes** under the Grading tray and the Contrast view
(Chapter 32).

**Lighting rig** — One of the ways of lighting the stone in the live view and in
renders: the lit models (light tent, grading tray and others), the studio rigs and
the daylight rigs.
Picked in the Lighting tab (Chapter 33). A rig is
only the lights; *Saved lighting* stores a rig together with everything else about
the look.

**Lost** — A spot of the face whose light is not followed to an exit. With **Leak** it
forms the **Dark** share of the zones; Lost is not an ASET zone.

**Mast** — The solved distance of a facet's plane from the center, along
its own normal — the number a cutting machine's mast gauge would read.
Always a solver output, never something you type in directly.

**Material effects** — The settings of the Stone tab that belong to the
individual stone and are saved in its design: Inclusion Haze, Crystal Axis,
Frosted Girdle and Edge Rounding, Inclusions, Abraded Edges and
Play-of-Color. A new design starts with all of them off (Chapter 33). The
Surface Finish of a tier is saved with the tier (Chapter 26).

**Meet point** — The point where three or more facet planes intersect. A
facet's depth is usually determined by where its plane meets its
neighbors, rather than set as a direct number. On the cutting sheet a
meet point is a corner that is already on the stone when the tier is cut;
a tier that reaches none prints only its depth and is cut to it by
measurement (Chapter 36). When the named facets meet in more than one
corner, the solver takes the shallowest, unless you have picked one (see
*Picked corner*, Chapter 4).

**Mohs hardness** — The scale of scratch resistance from 1 (talc) to 10 (diamond):
a material scratches any material below it. A species is given as a range, for
example 7.5–8 for emerald. It says nothing about how well a stone resists a blow;
that is *toughness*. A glass has no Mohs figure of its own and shows about 5.5
with its Knoop hardness (Chapter 6).

**Noise threshold** — How far a figure has to move before the program calls it a
change. A move at or below that threshold reads "about the same". Brilliance and
Windowing each use 6 points, Extinction 7.2, Scintillation 5.3, Contrast 5 and tilt
readings 2.6. For Fire, use the larger of 3.3 percentage points and 46 % of the before
value. Yield uses 0.1 percentage points. Chapter 14 explains the bands for the figures
card, Angle Sweep and Compare, including ASET. Chapter 18 covers the Trials pattern
group, Chapter 31 explains the bands for Design Paths, and Chapter 8 gives the band
for the Optimize pattern result rows.

**Optical character** — Whether a material's index behavior is isotropic
(one index in every direction), uniaxial (positive or negative, one
special axis), or biaxial (positive or negative, two special axes). See
Appendix C.

**Optimize** — The coordinate search that adjusts a design's free tiers'
angles to improve windowing, extinction, and tilt brilliance (Chapter 8).

**Orbit** — The complete set of index positions a symmetric tier occupies.

**Orientation rule** — How the Rough Planner is asked to orient stones to the crystal
axis of the rough: **Table Across**, **In the Table Plane**, a custom angle, or a
color-named rule, with a tolerance in degrees. **Preferred** lets a stone off the rule
still count at a reduced value; **Required** does not. A rule can be overridden for the
plan, a design or a stone, with a Reason (Chapter 25).

**Output defaults** — The settings the Export and Tilt Video dialogs open with: the
ones of your last run (size, samples, bounces, color space, compute, transfer). Shown
in the Render tab and remembered whenever a run starts (Chapter 9).

**Parting** — A break along a plane, like cleavage, but only where the crystal is
twinned or stressed, so a given stone may or may not show it (the Gem Data lists
basal and rhombohedral parting for sapphire and ruby). Shown in the Material Reference when the material has one
(Chapter 6).

**Pavilion** — The block of a stone below the girdle, usually culminating
in a culet or point.

**Picked corner** — The corner of the stone you chose for a tier in the Solid
view with **Pick in View**, **Pick Meet** or M. It is stored as the three
facets that meet there, so it follows them when their angles change, and the
tier is cut until its plane passes through it. Without one, a tier takes the
shallowest corner where its named facets meet (Chapter 4; Chapter 13,
"Picking a Meet Point").

**Pin** — The item in a tier row's menu that freezes a tier's current
solved mast as a new **Scale** anchor, which turns a free tier into a pinned
one, the reverse of Adopt (Chapters 3 and 8).

**Pinned tier** — A tier whose Meets is **Scale**: its size is a stated number,
not derived. Every tier loaded from a real `.asc` file starts pinned.

**Planned piece** — The sawn piece of rough a planned stone comes from, clipped by
the rough's outline, as the editor's preform. See Chapter 24, "From a Result to the Bench".

**Play-of-color** — The flashes of spectral color of a precious opal, which change as the stone or the light moves. They come from orderly patches of tiny silica spheres that reflect one narrow band of wavelengths (Chapter 28).

**Pleochroism** — A material showing different colors (dichroism for two,
trichroism for three) depending on the direction light travels through it,
relative to its crystal axes. The stone's Crystal Axis, and for a two-axis stone its
Second Axis, decide which color you see through the table (Chapter 25). A color
variant or a Custom Color has one color for each direction (Along and Across for a
one-axis stone, Alpha, Beta and Gamma for a two-axis one), so changing the color of a
pleochroic stone keeps its pleochroism (Chapter 6).

**Preform** — The rough shape a design is cut from before faceting (for
example, a cylinder), or the planned piece of rough the Rough Planner hands over
with **Open in Editor**.

**Preview As...** — The Stone tab's view-only way to look at the stone in another
material. The design keeps its own material; an amber badge says "Previewing" on every
surface the picture reaches, and **Back to Design** returns. It never starts by itself
(Chapter 6).

**Ray-Traced** — The deterministic lightweight renderer: Fresnel-weighted RGB
reflection/refraction chains, spectral absorption tint in 10 nm bands, optional three-index Fire,
and approximate frost. It traces rays at fixed places in every pixel, finishes without denoising and omits
polarization, birefringent doubling, haze, edge rounding, oriented inclusions, surface finish and play-of-color.
Path-Traced remains the spectral engine; metrics keep a separate analytic tracer.

**Refractive index (RI)** — A measure of how strongly a material bends
light, expressed as n at a reference wavelength (this manual, like the
app's render materials, uses the sodium D line, 589.3nm, written n_D).

**Relation** — A rule that makes one tier's angle follow other tiers' angles
instead of being a number of its own: `P2 = P1 - 2` keeps P2 two degrees
shallower than P1, whatever P1 becomes. You type it into the Tier form's
Angle field after an `=` (`=P1-2`); the tier table marks such a tier with a
link icon. Saved with the design (Chapter 34). An exported `.asc` carries the plain angle.

**Render job** — A saved set of render settings and a frozen copy of the stone,
waiting to be rendered. See Chapter 23.

**Render queue** — The list of render jobs in the Render Jobs window. It renders
one job at a time, from the top down, once you press **Start Queue**. See
Chapter 23.

**Retarget** — The command bar's tool for adapting a design's pavilion and crown angles to a
different material. It lists candidates, and you review one in a dialog before
anything is applied (Chapter 35).

**RI range** — The span of refractive indices a design is said to work in. A designer's
own statement (typed, or from a `.gcs` or `.psdd` file) and the app's traced estimate are
kept apart; the cutting sheet's "RI range" row prints whichever the design's RI range
field asks for (Chapters 6 and 36).

**Rock** — A small tilt of the stone, up to 6 degrees in two directions, used to
see which parts of the face change when the stone moves. The pattern figures (Static
area, Flashes when rocked, Sparkle) and the two pattern layers of Optical Diagnostics
are rated over a rock, table up, under the Grading tray (Chapters 9 and 31).
Scintillation uses a smaller rock of 3 degrees (see **Scintillation**).

**Saved lighting** — A named, complete lighting look: the lighting rig, light
direction, exposure, surface glare, backdrop (a lit tray), head shadow, the HDR map if
any and optionally the camera pose. Eight come with the app; your own are added to the
list and can be marked *usable for* export (Chapters 9 and 33).

**Schiller** — The single sheet of flashing color on a labradorite face, seen from one direction. It comes from fine lamellae in the crystal and is fixed to the crystal, so it follows the Crystal Axis (Chapter 28).

**Scintillation** — How much a spot of the face changes between bright and dark when the
stone rocks by 3°. The stone is rocked to four sides of the view; for each spot the
difference in lightness between the brightest and the darkest of the five views is taken,
and Scintillation is the mean of those differences, in percent of the step from black to
white. One of the app's optical performance readouts (Chapter
32).

**Second Axis** — For a biaxial material, the turn, from 0 to 180 degrees, of its two
other principal directions about the crystal axis. It decides which of a trichroic
stone's three colors faces up through the table. **Not Set** keeps the material's own
(Chapter 25).

**Sellmeier equation** — The standard formula for the refractive-index curve
of glass and crystals: n² = 1 + the sum of B·λ²/(λ² − C), one term per
resonance (usually one or three), with the wavelength λ in micrometers. Each
B is a strength and each C is a resonance wavelength squared, in µm². The
built-in Diamond, Sapphire and glass entries use it, and the Material
Editor accepts one-term and three-term fits (Chapter 29).

**Side panel** — The panel beside the picture of the Design place, with four tabs:
Tiers, Stone, Lighting and Render. A fold button, Ctrl+E or the View menu's
**Fold the Side Panel Away** puts it on a rail of four buttons, so the picture takes
the room. Ctrl+Alt+1/2/3 open its Stone, Lighting and Render tabs (Chapter 33).

**Silk Turn** — A turn, from 0 to 180 degrees, of a stone's inclusions about its Crystal Axis. For a uniaxial material it is the stored Second Axis used only to orient the silk (Chapters 25 and 27).

**Solved / stale** — A design is *solved* once Solve has successfully run
against its current tier table; it becomes *stale* the moment any further
edit changes that tier table, until Solve runs again (Chapter 5).

**Stone Pose** — The position the stone is stood in on the tray for a picture, set by Tilt (0° to 180°), Turn and Spin (0° to 360°) in the Lighting tab. The stone rests on the tray at its lowest point; the lights, the tray and the camera stay put. Under the Grading tray and in the Contrast view the tray stays with you like the light, so the pose turns the stone in front of both and there is no shadow or reflection to follow. It changes the picture, exports and render jobs, not the design, the Diagram or the metrics (Chapter 2).

**Stone Shadow** — The optional shadow and colored caustic light cast by the stone onto a backdrop touching its culet. Studio lights only; off by default. Under the Grading tray and in the Contrast view your choice is kept and applies again under a studio light.

**Surface finish** — How well a tier or a single facet is polished, or how coarsely it is ground: Ideal, Mirror, Fine, Commercial, Prepolish, Ground (Fine), Ground (Coarse) or Custom. A real polish scatters a little light into a halo stretched across its scratches; a ground finish scatters like frost (Chapter 26).

**Sweep range** — The inner and outer radius of the lap between which the stone travels in the last polishing pass. It sets how widely the polishing scratches fan out (Chapter 26).

**Table** — The large, flat facet at the top of the crown.

**Tier** — One row of the cutting instructions: one facet, or one symmetric
family of identical facets cut at the same angle and depth.

**Tilt average** — The mean of brilliance, windowing or extinction over the tilts of the
stone from table up, on the four tilt axes. By default it covers all tilts to ±90°,
4 axes × 181 tilt angles = 724 entries. The Tilt Average Range preference can narrow
what the Compare window and the figures card show, for example to ±30° with
4 × 61 = 244 entries (Chapter 17). Optimize, Angle Sweep, Retarget and Tune always
rate all tilts to ±90°.

**Tilt curve / tilt axis** — The app's sweep of a design's optical
performance as it tips away from face-up viewing, along a chosen compass
direction around the stone (Chapter 32).

**TIS (total integrated scatter)** — The fraction of the light that a rough surface scatters into a halo instead of reflecting or refracting it cleanly. It grows with the square of the roughness and falls with the square of the wavelength, so a poor polish hazes blue (Chapter 26).

**Toughness** — A stone's resistance to breaking, chipping or cracking, graded by
GIA from very poor to exceptional. It is separate from hardness: a diamond is the
hardest gem, but its toughness is only good to exceptional because it cleaves. A material no gemological source grades reads "Not graded"
(Chapter 6).

**Tray Reflection** — The optional glossy surface under the stone: a smooth, endless mirror at the culet whose head-on reflectance is the slider value (about 4 % is black acrylic or glass, 100 % a mirror) and which reflects more at glancing angles. The stone appears mirrored in it. Studio lights with a backdrop only; off by default. Under the Grading tray and in the Contrast view your choice is kept and applies again under a studio light.

**Trial** — A numbered record of the design at a moment you kept it, with its
figures, listed in the History tab's Trials view. Trials last for the session only;
**Save as Variant...** keeps one for good (Chapter 18).

**Tune** — The hand-driven mode of the Optimize tab (its middle choice in
**Search | Tune | Paths**, Advanced interface): the tiers one by one in a tuning order, with a small sweep of the selected tier, nudge buttons and
Accept, Revert This Tier and Next Tier (Chapter 8).

**Two-Tier Sweep** — The Angle Sweep's **Two Tiers** mode: two tiers' angles swept
together over a grid and drawn as a heat map, up to 900 angle pairs (Chapter 21).

**Variant** — A named copy of the open design that you keep so you can come
back to it or compare it with another version. Variants live in your
library, not in the design file. Saved and opened from the inspector's
History tab (Chapter 18).

**Viewer's reflection** — The part of the face, table up, that returns the light from
where the viewer's own head is, so it looks dark: the shadow you cast. Design Paths
names it when it fills the center or covers at least half of the face (Chapter 31).

**Windowing** — The part of the face that is see-through: at least half of a spot's light
leaks straight through the pavilion instead of totally internally reflecting. One of the
app's optical performance readouts (Chapter 32).

**Yield** — What fraction of the rough preform's volume ends up in the
finished stone, and the resulting estimated carat weight — the inspector's
Preform tab computes both once a girdle width is set (Chapter 4). The carat
estimate uses the specific gravity of the design's material (Chapter 6), unless
you type your own in the Preform tab's **SG** field (Advanced interface).

**Zone (pattern zone)** — One region of a Color Pattern with its own color: the
*base zone* that fills the stone wherever no other zone is, and up to four more
zones, each with a shape. The Color Pattern Editor lists them as layers, top layer
first; an upper layer covers the ones below it (Chapter 29).

**Zones (ASET-style)** — The block of a library design's figures card that splits the face
into **Red** (light leaving 45° to 75° above the plane across your line of sight),
**Green** (0° to 45°),
**Blue** (75° to 90°, where your head is) and **Dark** (**Leak** plus *Lost*), as
percentages. They are the zones of the lighting Contrast View (ASET-Style), with this
program's own blended edges instead of the published sharp limits; *Lost* is not an
ASET zone. They do not depend on the lighting. ASET is a registered trademark of the
Gemological Institute of America, Inc. (GIA); Pleochroma is not affiliated with or
endorsed by GIA or the American Gem Society (Chapter
32).

## Next Steps

Appendix B lists the app's keyboard shortcuts; Appendix C tables every
built-in render material's optical properties.
