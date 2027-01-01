# pleochroma-web

[![#MadeWithSlint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg#gh-light-mode-only)](https://slint.dev)
[![#MadeWithSlint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg#gh-dark-mode-only)](https://slint.dev)

The browser build of Pleochroma: open, start or build a faceting design, edit it in the same
`EditorSession` the desktop app uses, look at it as a solid, a diagram and a rendered stone, and
save it back as a download. It is a Slint UI compiled to `wasm32-unknown-unknown`, served as static
files, with its heavy work (rendering and the slow solves) in Web Workers. Designs live in a library
in the browser's IndexedDB, which autosaves the open design, and the tab keeps its own copy. There is
no remote worker and no database. Rendering runs on your CPU cores; in Chrome and Edge the GPU joins
in for Ray-Traced views of every material class and Path-Traced views of isotropic stones such as
diamond and spinel. Each kernel set is qualified independently, and the page says what it renders
with.

## What works

- **Shell.** A menu bar (File, Edit, Design, Help), a header with the render material
  and lighting choices and the Render / Solid / Diagram tabs, a right-hand side panel,
  and a status strip (design name, unsaved marker, solve status, last message). The
  layout follows the browser window; the dock is resizable (drag its left edge, and the
  bar above the inspector), and below 900 px it becomes an overlay opened by a "Design"
  button at the main view's bottom-right corner. Every pill and icon button has a
  tooltip; Help has the **Guided Walkthrough**, the **Tutorials** browser, a short **User Guide** and the
  **Keyboard Shortcuts** list (also `?`). **Help > Glossary** explains the words of cutting and
  optics: a searchable dialog of every term of the manual's glossary, which the page fetches
  from `appendix-a-glossary.md` next to itself (`index.html` copies it there).
  Edit > Command Palette... (Ctrl+K) opens a searchable list of the page's actions: type
  part of a name, then press Enter to run it, and Esc closes it. In the Advanced interface,
  Edit > Edit as Text... opens the open design's cutting instructions as .asc text in a box
  you can edit: the text is checked as you type, Apply changes the design in one step that
  Undo takes back, and Compare With... lays the text against the saved file or the Baseline,
  line by line.
- **Angle Sweep** (Edit > Angle Sweep...). Tries one tier's angle over a range on the
  analysis Worker. The form says how many angles the sweep tries and about how long it
  takes; Run Sweep shows a progress bar and Cancel stops it while keeping the rows already
  finished. The results come as a table, a chart (lines toggled by their pills, a hover
  readout), Use This Angle as one undo step, Copy CSV to the clipboard and Save CSV... as a
  downloaded `.csv` file. A table, a culet, a girdle tier and a tier whose angle follows a
  relation are not offered for a sweep. The **Two Tiers** pill at the top of the dialog
  sweeps two tiers' angles over a grid: the Across and Down tiers each get a range and a
  step, the line under the form says how many angle pairs it tries and about how long, and
  a long sweep with tilt averages asks first (Run Anyway / Cancel). The results are a heat
  map drawn by the editor's own pixels, with a Figure list, Outline the Best Cells, a color
  scale with its legend and a readout of the pair under the pointer; with the keyboard, Tab
  reaches the map and the arrow keys choose a pair while Enter uses it. Use These Angles
  makes the selected pair the two tiers' angles as one undo step, Refine Around This sweeps
  a finer grid around it at once, and Copy CSV and Save CSV... take the whole map. A pair
  that gives no stone, or the design's own pair, cannot be used.
- **Preferences** (Edit > Preferences..., Ctrl+,). Preferences... (Ctrl+,) in the Edit menu
  holds the choices for the whole page; they are kept in this browser. The Snap switch
  under Direct Manipulation is the same setting as the Snap pill in the Solid tab's toolbar.
  **Larger Handles.** With Larger Handles on (Preferences), the handles are bigger and the
  line under the toolbar says what each one does.
  **Simple and Advanced.** Simple shows the controls most designs need. Advanced shows every
  control. Switching hides or shows controls and nothing else. Simple hides Edit as Text...,
  Angle Sweep..., Export .gcs, the Baseline menu, Tilt Chart, Evaluation Budget / Seed,
  Polish, Only Selected Tiers, Vary Anchored Tiers, Deep Solve, Complete Orbit, Rotate <
  and Rotate >,
  Cheater Offset (deg), the Strategy, Orbit and File says lines, Girdle Y-Offset, Eff. RI,
  SG (carat estimate only), Specific Gravity Used, the tier filter box and Adopt All, Steps /
  Mirror, Adopt Sel., Adopt, Pin, Detach and Reattach, RI Override, Symmetry order, Mirror,
  Apply Symmetry, Extra Header Lines, Footnotes, Index offset (teeth), Printed Proportions,
  the Retarget Mode row (Crown Follows the Pavilion and Scale Crown by Ratio), the
  Material Editor's Coefficients and Per-Axis Curves choices, and the
  render settings Head Shadow, Surface Glare, Anti-Aliasing, Fire, Bounces, GPU Rendering,
  Test GPU and Forget GPU Test Result. The Simple | Advanced pill in
  the header is the same switch as the Interface section of Preferences.
  **Faceting Machine.** Preferences > Faceting Machine sets how your machine turns the
  scratches; it is kept in this browser.
  **Interface Scale.** Preferences > Interface Scale makes the whole page larger or smaller
  and takes effect at once; Automatic follows your browser's zoom and your system's display
  scaling.
  **High Contrast.** Preferences > High Contrast draws the page with near-black surfaces, white
  text and bright accents and takes effect at once. The Solid picture follows it.
- **Tier table and editing (side panel).** The desktop's tier table with its columns
  (code in cutting order -- P1, G1, C1, T --, angle, name, indices, meets, mast, solve
  strategy, margin, orbit, Adopt / Pin / Detach / Add Anchor, move, duplicate, delete),
  a "= P1 - 2" badge on an angle that follows a relation (such an angle takes no direct
  edit, drag or nudge; the status line names the tier that drives it), concave tiers
  listed after the flat ones with a "Tool" badge and their tool line (edited in the inspector's
  concave form, and removed or duplicated like flat tiers), manufacturability and unsolved-tier
  tints, a filter box, and a status panel (solving / solved / stale / cannot be solved /
  not a closed solid, plus the warnings, each click-through to its tier). Selecting a row
  selects the tier in the Solid and Diagram views and back; Ctrl / Shift-click
  multi-select. Inline angle edit (double-click, Enter / Esc, F2), Ctrl+wheel nudge,
  arrow-key navigation, Delete, Ctrl+D, Alt+Up/Down. The command bar has Undo, Redo,
  Solve, the auto-solve budget (Off, 150 ms, 300 ms, 1 s, 3 s -- the desktop's five
  steps, kept for the tab session), "+ Add Tier", Quick add, Complete orbit, Mirror
  indices and Delete; the table's toolbar has Adopt all, the step-ladder generator and
  "mirror to the other block". All edits go through `EditorSession`.
- **Inspector (Tier / Preform / Stone / Optimize / Cutting Instructions / History tabs).** "+ Add Tier" opens the Tier
  tab in Add mode with the cursor in Angle; a row's "Add Anchor" opens it on that tier
  with "Exact scale value" chosen and the cursor in the value. The Tier tab has the
  per-tier form with its dirty-draft guard and live critical-angle bar, the per-facet
  chips (detach / remove / add / rotate / mirror), cheater offset and note, and the
  read-only Solved section. The Tier tab's Surface Finish section (Advanced) sets a
  polish or ground finish for each tier and for single facets. Surface Finish above the
  picture shows each finished facet and its scratch direction. The Preform tab has the
  starting rough, the proportion verdicts and the yield inputs and results; Cutting Instructions
  lists every step in cutting order. History lists the undo steps as a list to jump to any of them;
  in the Advanced interface a segment bar at its top picks the view: Steps, Trials and
  Variants. The Trials view keeps the states you tried, with their figures against the
  Baseline: Keep as Trial (the button, the flag on the current Steps row or Ctrl+Shift+K),
  Restore, Compare to Current, Set as Baseline, Save as Variant... and Delete; the list
  lasts for the session only. The Variants view keeps named copies of the design in this
  browser's library under the design's id.
- **Color variants** (the Stone tab, the color box). The color list is the desktop's:
  Material Default, the built-in variants of the material (an estimated one says so in
  its note), your saved variants for that material, the nine generic presets only for a
  material with one color in every direction, and Custom. A pleochroic stone keeps its
  pleochroism: Custom shows one row of Tone, Saturation and Hue for each direction (Along
  the Axis and Across the Axis for a one-axis crystal, α, β and γ for a
  two-axis one), with a face-up swatch (the color the stone shows through the table with
  the material's default Crystal Axis) and one swatch for each direction, and **Save as
  Variant...** keeps the result for the material and puts it on the design in one undo
  step, as the desktop does. A design with no material name lists no variants (its host is
  only a guess from the index). A design saved with a variant on the
  desktop shows it here by its name; an old single color on a pleochroic material reads
  "Legacy Color: No Pleochroism" with **Convert...**, which opens Custom with that color on
  every direction; applying it, even without a change, stores a per-direction Custom Color
  (and says so when nothing could be applied). Saved variants live in the
  browser's IndexedDB (database version 5: the `color_variants`, `custom_materials` and
  `pattern_presets` stores sit beside the designs and the library; an upgrade keeps the
  designs, preview images and everything else) and stay on this browser, so they are not
  shared with the desktop's library; the design file carries its own copy of the variant it
  uses. The variant is part of the render request sent to the Worker. The saved
  variants cannot be renamed or deleted in the browser (the desktop's Color Variants
  section does that). The built-in variants are the same data as the desktop's.
- **Design settings** (Design menu, or the button in the dock): index gear (with the remap
  confirmation), symmetry and mirror, title / header / footnotes, and printed proportions. Its
  Material line shows the design's material and has an **Edit in Stone Tab** button.
- **Stone tab** (the inspector's Stone pill): the design's material. The identity card shows
  the material's name, crystal family, dispersion, refractive index and critical angle, with
  **Material Details...** opening the Material Reference; its "..." **Material Menu** holds RI
  Override (Advanced), New/Edit Material... and Material Reference..., the Material list changes the design's
  material at once (one undo step, and the RI Override applies on Enter or on leaving the field), a line under it
  says the Render view follows this material while "Linked to Design" is on, and the guess
  badge offers **Set Material**. The COLOR section shows the body color as the desktop's
  tiles, five to a row: a pleochroic entry's tile splits into its face-up color and the color
  across the crystal axis, a pick applies at once, and the last tile, Custom, offers
  **Choose Color...** to open the inline L*C*h editor under the tiles (see Color variants); a
  zoned material grays the tiles out with a note that points to the Color Pattern card. Under
  COLOR and before SIZE sits the **Color Pattern** card: a preview image, a hint and **Edit...**,
  which opens the Color Pattern window on this stone; the species' **Typical Zoning** chips
  (one click matches the colors on the figures Worker and applies the pattern as one undo
  step); while the pattern's layers lie across a Crystal Axis within 30 degrees of the table
  normal, a note with **Lay Axis in Table Plane**; and, while the design carries its own
  pattern override, **Reset to Material Pattern**. The SIZE section holds **Girdle Width**
  (mm), the design's one width: it shares its
  text with the Preform tab's **Girdle Width (mm)**, Enter or leaving the field sets it in
  the design (one undo step, arithmetic allowed, blank clears it), and the sentence under it
  says whether the typed width is saved in the design. The MATERIAL EFFECTS section holds
  fold cards, all folded at first: **Crystal Axis** (the design's own crystal axis: **As
  Material** or **Set for This Stone** with the **Tilt** and **Azimuth** sliders, the geometry
  presets **Through the Table**, **In the Table Plane** and, while the stone is solved,
  **Along the Width**, the material's color-named presets with their swatches, and for a
  biaxial material the **Second Axis** pills and its **Turn** slider; an isotropic material
  says it has no axis, and while **Linked to Design** is off the card says the picture uses
  the Render Settings' own material), **Girdle & Edges** with the **Frosted Girdle** switch and
  the **Edge Rounding** slider (0 to 0.03), **Clarity** with the **Inclusion Haze** slider
  (0 to 1, finer at the clean end) and the **INCLUSIONS** group under it (the material's
  preset buttons with **None** for the plain stone, then Density, Set Silk Turn and Silk
  Turn, the Sheen and Silk Color pills, and Show Silk Directions, a view aid that is not
  saved; a preset that needs a Second Axis is blocked, a custom material's own families are
  shown read-only, and a material with no preset says so), and, for a material with
  play-of-color or a design that switches it on, the **Play-of-Color** card (titled
  **Schiller** for labradorite: Show, Pattern with Pinfire, Harlequin and Broad Flash, Set
  Patch Size and Size, Color Range Low End and High End, Purity, Coverage, and Seed with
  Reseed; a custom material's own structure is shown read-only). The effects live in the
  design and are saved with it; each click or slider gesture is one undo step (a slider
  gesture coalesces on the page clock until the slider is let go), and the edge rounding,
  haze, inclusions and play-of-color controls and notes say when Ray-Traced does not show
  them. **Reset This Tab** at the foot of the tab asks for confirmation (Reset Stone?, then
  Confirm or Cancel) and puts every stone effect back to off as one undo step, never
  touching the material, color or width. A custom material is kept in this browser's library
  (IndexedDB, `custom_materials`) and offered in the material lists beside the built-ins; a
  built-in material's name is refused, so a custom material never shadows one. **New/Edit
  Material...** in the Material Menu opens the **Gem Material Editor** (below). The Render
  tab's "Linked to Design" switch is the one control for whether the render
  follows the design's material.
- **Gem Material Editor** (Stone tab, Material Menu, New/Edit Material...): the desktop's
  dialog in the browser's components. It opens on the material the Material list shows: a
  stored custom material, or the Custom template's defaults for a built-in or a new name. It
  holds the Load Preset Template combo (the editor crate's templates), Material Name, the
  Refractive Index (nd), Dispersion (nF-C) and Birefringence sliders, the Crystal System and
  Optical Character combos with the biaxial index difference slider under Advanced, the ten
  body-color swatches (Clear through Amber and Keep for a color that matches no swatch) with
  **Pick...** opening the L*C*h editor for the form's optics, and Delete, Cancel, Save and
  Save & Apply. Every rule -- the templates, the validation sentences, the refused-name line,
  the save resolution, the toasts and the Delete, Overwrite and Discard confirmations -- is
  `pleochroma_editor::material_editor`'s. A save stores the record in the browser's library
  and the lists offer it at once; Save & Apply also makes it the design's material as one
  undo step and remembers its snapshot in the design's `.psdd` file. The Refractive Index
  Curve section switches between the Simple sliders and a Sellmeier or Cauchy coefficient fit
  with its live readout and curve, the Per-Axis Curves section types the extraordinary
  ray of a uniaxial material or the alpha and gamma rays of a biaxial one in the same fields,
  and the Color Pattern section shows the material's zone strip and summary with **Add
  Pattern...**, **Edit Pattern...** and **Remove Pattern** (a built-in pattern such as
  Ametrine's is shown read-only; the buttons are off while the Color Pattern window is open,
  and a stored zone with no stored pattern gets the **Zone Geometry Relative to Stone Size**
  checkbox). The buttons open the Color Pattern window (below). There are no Crystal Axis
  defaults, Inclusion Families, Play-of-Color, Color Variants or Gem Data sections here.
- **Color Pattern window** (the Stone tab's **Edit...**, or the Gem Material Editor's **Add
  Pattern...** and **Edit Pattern...**). The desktop's Color Pattern Editor in the browser's
  components: a stage with the Stone (Path-Traced), Slice and Crystal pictures beside a
  layers panel holding the base zone and up to four zones, each with its shape, size,
  softness, axis, tilt and turn, its colors (one per direction for a pleochroic stone, or
  from the material's variants) and a color picker; the **Start From...** gallery holds the
  species' typical zoning, templates and saved presets (kept in this browser's IndexedDB,
  `pattern_presets`). Undo and Redo cover the pattern edit. **Done** stores the pattern on
  the stone as one undo step; **Save to Material** stores it with the custom material;
  Cancel asks first when there are unsaved edits.
- **Optimize and Retarget.** Optimize's coordinate search and Retarget's Optimize mode run
  in the solve Worker with live progress. Cancel is cooperative: the Worker looks at a
  revocable `blob:` URL between tier decisions, stops, and the best result so far is
  shown and can be applied (the desktop's behaviour). The Worker needs a few seconds to
  finish (one more evaluation, then the two full-fidelity scores), during which the button
  reads "Stop now"; pressing it, or a search that has not stopped after 30 s, terminates
  the Worker and keeps no partial result. A result computed for an older
  design stays on screen badged "Stale: design changed" with a Recompute.
  The Baseline menu's Set as Baseline and Compare to Baseline list what changed tier by tier.
  Compare Visually... at the bottom of that table opens the compare dialog with the Baseline on
  the left and the design now on the right, and Compare... on a Design Paths card opens your
  design and that path. Both comparisons are view only (Close). Compare... on the Optimize tab
  opens the Optimize comparison in the main view area with the candidate on the right: Apply
  This Candidate runs the Optimize Apply handler after checking that the candidate is still the
  pending one, Discard Preview closes and ends the preview, and Compare Against offers the
  design the Baseline held after a Retarget as "Original". The Retarget dialog embeds the same
  compare view beside its controls (a second page behind Options | Comparison on a narrow
  card). Every comparison offers Side by Side, Split Slider and
  Overlay layouts, Solid / Path-Traced / Ray-Traced renderers over one shared orbit, and the
  figures strip with zones, the tilt average and the pattern rating with its maps. Each side
  uses its own material; a side that does not solve or whose material cannot be used shows a
  hatched placeholder and the status line says why. Both searches
  receive the design as its native file, which keeps the concave tiers, so the Worker scores
  every candidate on the stone with its tools through the shared editor engines, and the
  inspector's yield and carat figures use the carved volume (as on the desktop).
- **Optical metrics and the Tilt Performance dialog.** The Render tab's HUD shows the desktop's
  five metrics (Brilliance, Fire, Scintillation, Windowing, Extinction) for the pose and
  light on screen, dimmed while a new pose is being measured. The Tilt Chart pill (Render
  and Solid tabs) opens the Tilt Performance dialog: brilliance, windowing and extinction
  against tilt from table-up, four azimuths (0 / 45 / 90 / 135 degrees) of 181 points,
  with Run / Cancel, progress, the axis and channel switches and the hover readout. Both
  run the desktop's own functions in a second, independent Worker (the analysis Worker,
  created when the Render tab first measures), so they never wait behind or preempt a
  design solve; the HUD waits while a sweep runs. The dialog omits the desktop's hover
  preview image, the data-table copy and the tilt video export. As on the desktop, the
  HUD is scored under the radiance the viewport is lit with: with an HDR map loaded the
  analysis Worker holds the same map and the HUD says
  "Under {file name}, no head shadow" (or, when the memory budget left the analysis Worker no copy, names the preset it fell back to and
  that the map is not loaded). The tilt sweep is always scored under the tilt standard
  (the Grading tray at a fixed light position with a 16 degree head shadow), as the
  desktop's is, so the preset, the light and a loaded map never change its curves; its
  dialog says so. For a design with
  concave tiers both score the stone WITH its resolved tools (the desktop's
  `Design::tools_for_scoring` and `StoneGeometry`, the stone the render draws): the tools
  travel to the analysis Worker with the request (`MetricsWithTools` / `TiltWithTools`; a
  flat design sends the planar request, bytes unchanged, and gets the same numbers as
  before), and a change of the tools alone recomputes the HUD and marks the curves stale.
- **Solve.** Small designs solve on the page, everything else in the solve Worker, with the
  desktop's own rules (`solve_policy`). The result is cached per design generation. F5
  solves (the page does not reload).
- **Solid and Diagram tabs.** The desktop's solid viewport in its Solid and Diagram modes,
  drawn by `pleochroma_solid::preview` (the same planner and rasterizer the desktop runs).
  Orbit and zoom, the Front / Top / Bottom / Left / Right / Fit / Reset camera pills, hover
  and click selection, the multi-selection outline and the Tint preform faces toggle; the Diagram tab
  shows the Crown, Pavilion and Profile panels; in a view narrower than 800 px it opens on
  the Crown panel alone (three panels' facet labels cannot be read there), and clicking the
  highlighted panel button again brings back all three.
- **Mouse manipulation in the Solid tab.** With a facet or tier selected, three handles
  fan out from the facet (A = angle, D = depth, I = index); drag one to tilt the tier,
  move it in or out (pinning its mast) or turn it around the index wheel. Shift snaps
  finely, the Snap pill turns snapping off (stored with the Preferences dialog's Snap
  switch), Escape cancels, and one drag is one undo step. The tiers that follow a drag are outlined, and the design auto-solves after
  release. The Slice pill (or S) cuts a new facet: drag a line across the stone, adjust
  the provisional tier with the same handles, then Keep (Enter) or Discard (Esc); Flip
  (F) cuts the other side. The math and wording are `pleochroma_editor::manipulate`,
  shared with the desktop.
- **Crystal Axis handle.** The Crystal Axis pill (an anisotropic stone) draws the stone's
  crystal axis over the picture in the Render, Solid and Diagram tabs, with a round handle
  at its upper end (and the Second Axis handle of a biaxial stone). Drag the handle to turn
  the axis; on the Render tab this is offered only while the picture is linked to the
  design. Escape puts it back, one drag is one undo step, and a press beside the handle
  orbits or pans as before. The math is `pleochroma_editor::manipulate::crystal_axis`,
  shared with the desktop.
- **Render tab.** Choose Path-Traced, the live spectral render, or Ray-Traced, a deterministic
  approximation using 1, 4, 8 or 16 rays at fixed places in every pixel and optional three-index Fire.
  Ray-Traced finishes without denoising, approximates body tint and frosted facets, and omits
  polarization, birefringent doubling, scattering and edge rounding.
  The metrics and tilt curves keep their own analytic tracer.
  Both use CPU Web Workers (one per core, up to eight)
  and, for every Ray-Traced material class or isotropic Path-Traced stones in Chrome and Edge,
  on WebGPU too (see **GPU start-up test**
  below), progressive
  with an optional denoise once settled (made by a Worker of its own, so the tracing
  never pauses for it), using the design's solved planes and, for a design with concave
  tiers, its resolved tools (the desktop's `Design::tools_for_scoring`): every Worker, CPU
  or GPU, and the denoiser's guide pass and the PNG export see the same concave stone. A
  render Worker that
  crashes or goes silent is replaced and the render restarts; a solve that keeps failing
  is tried three times with a growing pause and then shown as an error until the design
  changes.
  The settings panel has renderer, anti-aliasing and Fire, exposure, light direction,
  backdrop, bounces, target samples for Path-Traced,
  stone size and crystal-axis override,
  the GPU Rendering switch with the sentence that says what the page renders with, and
  an uploaded `.hdr` HDR map. Diagnostics above the Render picture draws Optical
  Diagnostics over the Path-Traced picture. A view narrower than 16:10 is traced at 16:10
  and letterboxed, so the whole stone stays in the frame on a phone-width window.
  File > Export PNG uses the selected renderer and the framing shown in the view.
  Ray-Traced uses rays at fixed places in every pixel. Path-Traced uses samples and
  offers denoising. Choose the size and color space (sRGB or Display P3, with an embedded profile).
- **Guided Walkthrough** (Help > Guided Walkthrough, or the link on the empty state). The
  desktop's ten-step worked example, the same steps in the browser's wording
  (`pleochroma_editor::guide`; the lines that name a desktop-only place are reworded by the
  editor crate's web offer, `pleochroma_editor::guide::web_view`) in a panel that docks
  beside the side panel in a wide window and floats (draggable, collapsible) elsewhere.
  While a step is active, every control outside the step's groups is dimmed and says why in
  its tooltip (the guide's groups: New Design, tier form, tier table, design settings,
  Solve, Preform tab, the Advanced controls such as Deep Solve, Optimize, Retarget,
  Baseline, Tilt Chart and the controls Simple hides, file operations, Undo / Redo; the
  Render, Solid and Diagram view tabs are never locked, and Ctrl+Z / Y / O / S follow their
  menu items). Action steps complete by themselves once the design reaches their goal,
  whichever route led there; reading steps wait for Next. Closing the guide lifts every
  lock. Its place (open, lesson, step, collapsed, panel position) survives a reload.
- **New Design.** The template gallery (Empty plus the nine built-in templates) inside the
  desktop's New Design dialog: preform, index gear, symmetry, mirror and starting material.
- **Library.** Library... (Alt+L, or File > Save to Library) lists the designs kept in
  the browser's IndexedDB, with preview images, a search bar and filters, the detail pane (open, edit,
  export, delete) and Import Designs. It is local to this browser and is not the desktop's SQLite
  catalogue.
- **Deep Solve** (inspector's Optimize tab). Checks the stone against the printed proportions of
  its published source, in the solve Worker, and lists the tiers whose mast it moved. It is
  read-only: each row's **Pin** button fixes that tier to its verified mast.
- **Cutting Mode** (Design > Cutting Mode..., Alt+C). Shows the cutting instructions one step at a
  time, with the index wheel and the step strip. Steps can be marked done; the marks are kept in the
  browser (`localStorage`, else `sessionStorage`, which lasts only until the tab closes).
- **Tutorials** (Help > Tutorials...). The lessons the browser offers (only those it can
  finish, in the browser's wording and with the library lessons waiting for the library), by
  section, with a search box, a progress line, a **Done** mark and Start / Restart on each
  row, and Reset Progress; a row that cannot start right now says why. Starting one opens
  the guide panel. The marks stay in this browser.
- **Opening files.** File > Open (several files at once) or drag and drop onto the page.

  | File | How it is read |
  |---|---|
  | `.asc` | `decode_asc_bytes` (Windows-1252 aware), then `pleochroma_editor::loading::design_from_asc_text` |
  | `.psdd` | `pleochroma_cut_core::native::design_from_str` (self-contained; a text file in TOML syntax with a versioned header; its `[meta]` table and attachments stay with the design in the session) |
  | `.gem`, `.gcs` | `pleochroma_editor::files::convert_foreign_design`, then the `.asc` path |
  | `.hdr` | header checked against the browser caps (64 MiB, 8192 x 4096), then kept for rendering |

  A design file opens on its own, and a `.toml` is only opened when its header says it is a design file. A design file written by a
  newer Pleochroma than the page reads is refused with a message that says to update.
  A load error is shown as a message; it never stops the page. A file is checked against
  its size limit (16 MiB for a design, 64 MiB for an `.hdr`) from the browser's file size
  before any of it is read. Opening or starting a new design over unsaved changes asks
  first, in a Save / Discard / Cancel dialog (Save downloads the `.psdd` file, then
  continues); closing or reloading the tab with unsaved changes asks the browser's own
  leave-the-page question.
- **Saving (browser downloads).** Save Design (`.psdd`, Ctrl+S), Save .asc, Export .gcs,
  Download Cutting Sheet (HTML), Download Cutting Sheet (PDF), Download Diagram PNG and Export
  PNG. Each one uses the desktop's own
  function, so the bytes match what the desktop would write. File names follow the
  desktop's naming. The two cutting sheets are also buttons in the inspector's Cutting Instructions tab:
  the HTML page is the standard cutting-instructions template followed by renderings and
  further details, the PDF the standard template alone, ready to print. A design that does not
  close to a solid gets no PDF, since its drawings would be empty.
- **Design metadata and attachments.** The `.psdd` file carries descriptive
  metadata in a `[meta]` table (title, designer, source, notes, tags, licence, dates and
  an id) and the files that cannot be recomputed from the design in `[[attachments]]`
  (a PDF, the original `.gem` or `.asc`, a diagram image; base64 with size and SHA-256,
  64 MiB in total). Derived values (ratios, volume, facet counts, the angle table, previews
  and tilt curves) are not stored; an importer computes them again. The web app keeps what
  a file carries: opening a `.psdd` holds its metadata and attachments in the
  session, and Save design writes them back unchanged, including `[meta]` keys this build
  does not know. Only the stamp changes: `modified_at` becomes the time of the save
  (ISO-8601 UTC, from the browser's clock), `created_at` is filled in when the file had
  none, an `id` (UUID v4, from `crypto.getRandomValues`) is generated when the file had
  none, and the tags are written sorted. The dock shows the title, designer, source,
  notes, tags and licence of an opened file, read-only; the web app has no editor for
  them or for the attachments. A file whose attachments are over the cap or damaged is
  refused on save with the reason in the message.
- **Memory across reloads.** Three stores, each for what it suits:
  `localStorage` holds the settings and the Preferences choices (including the auto-solve
  budget) as `pleochroma.settings.v1` (JSON), the guide's place as `pleochroma.guide.v2`, the
  finished lessons as `pleochroma.tutorials.v1`, cutting marks,
  and the GPU test result per graphics card (`pleochroma.admission.<card>.v1`); these are
  shared by every tab and remembered in this browser until the site data is cleared.
  `sessionStorage` holds what belongs to one tab: the design name and unsaved flag
  (`pleochroma.tab.v1`) and a same-tab copy of the current design (`pleochroma.design.v1`, a
  `.psdd` design file, metadata included) for a synchronous restore after a reload; it is
  gone when the tab closes. If the design's attachments do not fit in `sessionStorage`, that
  copy leaves them out (the metadata stays), `pleochroma.design.attachments_dropped.v1`
  records that, and the restored tab says so. IndexedDB holds the library and the autosaved design with its
  attachments, restored when the tab has no copy of its own. An entry an earlier build left
  in `sessionStorage` is moved to `localStorage` on first read, and where `localStorage` is
  blocked the small keys stay in `sessionStorage`. Where no storage is available (some
  private windows) the app runs the same and simply starts empty after a reload; a console
  note says storage could not be used.
- **GPU start-up test.** While the page loads, and whenever the Render panel's **GPU
  Rendering** switch is turned on, the page tests the GPU behind a progress card (starting
  the GPU Worker and asking for the adapter, checking its limits, compiling the kernels
  one by one, a 16x16 test render). The card's Hide button hides it only; the CPU Workers
  render meanwhile. Then it says what the app renders with, as a message and as a sentence
  that stays in the Render panel (the status strip keeps a short form): "Rendering on the
  GPU (adapter name) with 7 workers on the CPU", "Rendering on the CPU (7 workers):
  reason", or "GPU rendering is off". A browser with no WebGPU starts no GPU Worker and
  says so. For Path-Traced, a stone the GPU cannot trace (anisotropic, color-zoned,
  a map too large for the adapter) renders on the CPU, and the sentence names the
  reason. A concave stone, up to the 128 tools a design can hold, does run on the GPU:
  the tool records ride in the planes buffer the kernels already bind, so no adapter needs
  more storage buffers than before. The switch stays: off, the page skips the test. GPU rendering is on by default, and
  once, when a build with settings version 1 first reads settings stored by an earlier build,
  it is switched on for that browser too (the saved settings then carry `settings_version`,
  so a visitor who switches it off afterwards stays off).
  In stored settings with a `settings_version` below 2, a camera pitch of exactly 1.48 or
  -1.48 rad (where the orbit drag of those settings stopped) is read once as table-up or
  table-down; every other pitch, and every pitch of settings from version 2 on, is kept. A
  render job or a saved view is never changed this way. Settings of a higher version keep
  their version when the page saves them.
  Ray-Traced qualifies separately, using its own kernel hash, crash marker and
  16×16 four-tap CPU/GPU comparison. It needs four storage bindings and supports
  every material class; a color-zoned stone, and tool or map limits, send it to the CPU, which renders the zones.
  The result is kept per graphics card, browser version and shader build. An adapter that
  passed earlier only compiles the kernels again (the test render is skipped; the compile is
  kept because it is the step a lost GPU process is caught in). Crash markers: a marker is
  written before the GPU Worker is started and again before every compile, so a page that
  finds one at load knows the browser lost the GPU during the last run; such a run (and an
  adapter that failed) is not repeated by itself. The panel shows the reason and **Forget GPU
  Test Result** lifts it, after which **Test GPU** runs the test by hand. Reloading the tab
  while a run is still going is read the same way. Where the browser storage cannot keep a
  marker, nothing is tested by itself.
- **Diagnostics:** Rust panics and `tracing` events from the shared crates appear in the
  browser console.

## Keyboard shortcuts

`?` (or Help > Keyboard Shortcuts) lists them in the app. The desktop's set is kept where a
browser allows it; browser-reserved combinations are replaced.

| Keys | Action |
|---|---|
| Ctrl+O / Ctrl+S / Ctrl+Shift+S | Open / Save design (`.psdd`) / Save `.asc` |
| Ctrl+, | Preferences (also Edit > Preferences...) |
| Ctrl+K | Command Palette: find and run an action by name (also Edit > Command Palette...) |
| Alt+N | New Design (the desktop's Ctrl+N would open a new browser window) |
| Alt+L / Alt+C | Library / Cutting Mode |
| Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z | Undo, Redo (left to a text field while one has focus) |
| F5 | Solve (Slint's web backend cancels the browser's reload on it) |
| Alt+1 / Alt+2 / Alt+3 | Render / Solid / Diagram tab (the desktop's Ctrl+1..3 switch browser tabs) |
| Esc | Clear the tier selection and dismiss the message |
| ? | The shortcut list |
| Tier table: Up / Down / Home / End / Page Up / Page Down, Enter, F2, Delete, Ctrl+D, Alt+Up / Alt+Down | as on the desktop |
| Solid tab: S, Enter, F, Esc, Shift | Slice tool, keep, flip, cancel, fine snapping |

Not mapped: Ctrl+W, Ctrl+T (the browser owns them), Ctrl+E and Ctrl+F (the desktop's
switch for the live picture and its search box have no web counterpart; Ctrl+F stays the browser's find).
On macOS, Option+letter types a symbol, so Alt+N and Alt+1..3 do not work there; use the
File menu and the tabs.

## Render jobs

Export PNG has Add to Queue next to Export: it saves the picture's scene (stone, material,
lighting, HDR map, camera, size and samples) in this browser and renders nothing yet. File >
Render Jobs..., or the Jobs button in the header, lists the jobs, starts and pauses the queue
and offers each job's commands. One tab renders at a time, one job after another; a finished
picture is downloaded. A job that was rendering when the page closed waits as Paused.

## Not in the web app

- **The desktop's SQLite catalogue** (`facet_diagrams.sqlite`, with its mirror), **remote
  render workers and the coordinator**, **job scripts**, and **the database**. (For Path-Traced, anisotropic and color-zoned
  stones render on the CPU only in the browser; the GPU renders isotropic stones in
  Chrome and Edge.)
- **Batch export, the tilt video and GIF export.**
- **Optimize and Retarget ghost preview in the viewport.** The results are listed in the
  inspector and the Retarget dialog; the stone in the Solid tab is not redrawn with the
  pending angles.
- **The Gem Material Editor's remaining sections.** The browser's dialog (see Gem Material
  Editor above) has no Crystal Axis defaults, Inclusion Families, Play-of-Color, Color
  Variants or Gem Data sections; its color section is the swatches and Pick... only (no
  Physics color mode). Those stay in the desktop's editor. A design carries the snapshot of
  one custom material (the last one created or opened) with its optics and body color; a
  file written before the color was stored restores the material colorless.
- **The Preform tab's "Yield Material" picker.** The desktop removed it too (its index was
  never read). Only the stone's width and a specific-gravity override are typed. The
  material for the carat estimate follows the Stone tab.

## Limits

- **Rendering runs on your CPU cores**: `clamp(cores - 1, 1, 8)` Workers (one when the browser
  reports no core count). In Chrome and Edge the GPU renders isotropic stones such as diamond and
  spinel alongside them; Ray-Traced supports every material class (a color-zoned stone on the CPU Workers). GPU rendering needs WebGPU, is tested while the page loads (once per graphics card
  and browser version, the result is remembered) and falls back to the CPU on any problem,
  saying why (see **GPU start-up test**). A few hundred samples
  per pixel take tens of seconds to minutes depending on the machine and the view size; the live
  view traces at most 960 px on an edge and a Retina-class scale factor counts at most 1.5x.
- **Live samples** 64 to 1024 (default 256); **export** 16 to 4096 samples and up to
  4096 px on the long edge; bounces 4 to 24.
- **HDR maps**: an `.hdr` up to 64 MiB and 8192 x 4096 texels; each render
  Worker and the analysis Worker hold their own decoded copy, so a large map is admitted on
  fewer render Workers (with a message) rather than downsampled. A map so large that the
  budget holds a single copy is kept by the render Worker; the metrics HUD then stays under
  the lighting preset and says so.
- **Memory**: the HDR budget is 1.5 GiB across the render Workers and the analysis Worker;
  a design and its history live in the page's wasm memory (4 GiB address space).
- **Persistence**: settings, the guide state, the finished lessons and the GPU test result in `localStorage`; a tab's copy of the design in `sessionStorage` (a few MB); the autosaved design in IndexedDB. Nothing is ever uploaded.
- **Solves** that run more than 60 s in the solve Worker are stopped.

## Fonts

| File | Used for | Bytes | SHA-256 |
|---|---|---|---|
| `ui/fonts/DejaVuSansMono.ttf` | text in columns: Edit as Text and its comparison | 340,712 | `b4a6c3e4faab8773f4ff761d56451646409f29abedd68f05d38c2df667d3c582` |
| `ui/fonts/DejaVu-LICENSE.txt` | license text | 8,816 | `7a083b136e64d064794c3419751e5c7dd10d2f64c108fe5ba161eae5e5958a93` |

**Family and version:** DejaVu Sans Mono, version 2.37. **Source:** the archive `dejavu-fonts-ttf-2.37.tar.bz2` of the official release of the DejaVu fonts project; the files are unchanged copies. A page cannot use the fonts of the computer, so the app brings its own for text in columns. After replacing a file, update this table and run `cargo test -p pleochroma-web-core --test carried_fonts`.

## Licenses

Help > Licenses opens `licenses.html` in a new tab. It lists the fonts of the app and links to their licenses: `OFL.txt` (Noto Sans, the file `crates/pleochroma-text/fonts/OFL.txt`; Inter is under the same license) and `DejaVu-LICENSE.txt` (`ui/fonts/DejaVu-LICENSE.txt`). The build serves the three files next to the page.

## Browser support

A current Chrome, Edge, Firefox or Safari (Chrome 96, Firefox 100, Safari 15.2 or newer): the
wasm needs bulk memory, sign extension, reference types and multivalue, and the page uses
Web Workers, WebGL2 (Slint's renderer), `sessionStorage` (optional) and Blob downloads.
WebGPU is optional, for GPU rendering (Chrome/Edge). No `SharedArrayBuffer`
and no special response headers (COOP / COEP) are needed, so any static host works. Touch input arrives as mouse events, so a tablet works for
viewing and tapping but not for Ctrl / Shift gestures or the keyboard shortcuts.

## Building and serving

You need [`trunk`](https://trunkrs.dev) and the wasm target:

```sh
cargo install --locked trunk
rustup target add wasm32-unknown-unknown
```

Then, from this directory (`apps/pleochroma-web`):

```sh
trunk serve            # dev server with live rebuild, http://127.0.0.1:8080
trunk build            # a dev dist/ (optimised, not minimal)
```

A native `cargo check`/`clippy` of this crate compiles to nothing on purpose unless the
feature `ui-harness` is on (see `src/lib.rs`): with it the whole app builds natively, with a
browser a test controls in place of the real one, for the page tests in `tests/page`. To
check the real code:

```sh
cargo clippy --target wasm32-unknown-unknown -p pleochroma-web -p pleochroma-web-compute
cargo test -p pleochroma-web-core
cargo test -p pleochroma-web --features ui-harness --test page --no-fail-fast
```

**Dev builds.** The Worker (`../pleochroma-web-compute`) is built by the same `trunk` run
with the workspace's `[profile.pleochroma-web-compute]` (opt-level 3, no debug info),
because an unoptimised Worker traces far too slowly to be usable; the page uses the same
profile, with only its own crate at opt-level 1 to keep rebuilds short (its hot loops live
in dependencies that stay at opt-level 3). An edit to a `.slint` file is the slowest rebuild,
because the generated UI code is recompiled whole; opt-level 0 would build faster but makes the
Diagram frame too slow. The dev `dist/` is large (the page's wasm is about 25 MB, 5 MB gzipped; the
Worker's about 1.5 MB) because dev builds run no `wasm-opt`.

**Release build** (run by the owner, not by this repository's tooling):

```sh
cd apps/pleochroma-web
trunk build --release
```

It uses `[profile.pleochroma-web-release]` (`[profile.release]` plus opt-level `s` for the
page crate only) and runs `wasm-opt` (Trunk downloads it on first use): level `s` on the
page module, `3` on the Worker, with the wasm features rustc emits enabled by
`data-wasm-opt-params` on the two `<link>`s in `index.html`. If `wasm-opt` ever fails on the
toolchain's output, set `data-wasm-opt="0"` on that `<link>`. `no_sri = true` in `Trunk.toml`
keeps the page working behind a CDN that rewrites scripts.

**Post-build check** (`dist/`):

1. Files: `index.html`, one hashed `pleochroma-web-<hash>.js` and `_bg.wasm`, and the Worker's
   `pleochroma-web-compute.js`, `pleochroma-web-compute_bg.wasm` and
   `pleochroma-web-compute_loader.js` (unhashed; the page loads the loader by that name).
   Record the byte sizes of the two `.wasm` files and their gzip or brotli sizes; a release
   page wasm is expected to be a fraction of the dev one and the Worker about the size of
   the dev Worker or smaller. If either is larger than the dev build's, something is wrong.
2. Serve it (`python -m http.server -d dist 8080`, or the real host) and check that the host
   sends `.wasm` as `application/wasm` and compresses `.wasm` and `.js`.
3. Smoke test in Chrome and one other browser, with the console open (a single winit
   "Using exceptions for control flow" notice is expected):
   New Design (Standard Round Brilliant) -> the render starts and samples climb ->
   Solid tab, drag the angle handle -> Diagram tab, click a panel -> File > Save Design (.psdd)
   downloads a `.psdd` file -> reload the tab, the design comes back -> Ctrl+Z / F5 / `?` work ->
   Tilt Chart runs and Cancel keeps the curves -> File > Export PNG at 256 px -> narrow
   the window to phone width and check the File menu and the dialogs still fit.

The console always shows one "Using exceptions for control flow" notice from
winit at start-up. That is expected on every Slint web app, not an error.

## Layout

| Path | Contents |
|---|---|
| `ui/app.slint` | window, menu bar, shortcuts, main area + dock + guide column, status strip, overlays; the export block |
| `ui/models/` | the `AppModel`, `GalleryModel`, `GuideModel`, `PreferencesModel`, `CommandPaletteModel`, `FacetingMachineModel`, `BaselineModel` and `CompareModel` globals |
| `ui/components/` | header, status strip, toast, empty state, template gallery, render panel and export dialog, metrics HUD and Tilt dialog (`metrics_*`, `tilt_*`), the compare view, strip and pattern maps (`compare_*`, `pattern_map_pair`), guide panel and lock tip, the user guide, shortcuts overlay, command palette and Preferences dialog, segment bar (`segment_bar.slint`), stale badge, theme |
| `ui/views/` | the Render, Solid and Diagram views |
| `ui/editor/` | the side panel: command bar, status, quick-add, tier table (`tier_table*.slint`), the inspector and its tabs, the Stone tab (`stone_*.slint`), the Gem Material Editor (`material_editor.slint`, `material_editor/`), the Color Pattern window (`color_pattern.slint`, `color_pattern/`), design settings, New Design, Retarget, Baseline, the compare dialog (`compare_dialog.slint`), the Optimize comparison pane (`optimizer_compare_pane.slint`), Optimize, the Angle Sweep dialog (`sweep_model.slint`, `sweep_dialog.slint`, `sweep_dialog/`) |
| `src/app/` | the `WebApp` state, entry point and `start`, callback wiring, `push_*` UI refresh, persistence, solve, diagnostics, the custom-material library load (`custom_library`) |
| `src/platform/` | everything the app asks of the browser: `browser` (wasm32) and `native` (for the page tests) |
| `src/harness/`, `tests/page/` | the page tests and the browser and pages they drive (feature `ui-harness`) |
| `src/editor/` | the tier table's data (`table`), selection, editing actions (`edit*`), nudge, orbit tools, the unsaved-changes dialog, the stored Preferences choices (`preferences`), the command palette (`commands`), the inspector, the Stone tab (`stone`), the Gem Material Editor (`material_editor`), the Color Pattern window (`color_pattern`), design settings, New Design, Optimize, Retarget, the Baseline store and its figures (`baseline`), the compare surfaces (`compare`), the Angle Sweep dialog (`sweep`), the tutorial browser (`tutorials`) and the guide (`guide`) |
| `src/views/` | the Solid and Diagram tabs, including the mouse manipulation (`manip`) |
| `src/render/` | the live render loop, its settings panel, PNG export, viewport-size tracking and the GPU gate (`gpu_gate`, with `startup` and `status`: the start-up test, its progress card and the "what renders" sentence) |
| `src/metrics/` | the metrics HUD's scheduling (`hud`) and the Tilt dialog's sweep (`tilt`), both in the analysis Worker |
| `src/figures/` | the figures jobs on the figures Worker: the Baseline card and trial scores, "Measure the Pattern" and the compare strip (`submit`, `cancel`) |
| `src/io/` | picker, drag-and-drop, per-kind loaders, `.hdr` check, downloads, the clipboard (`clipboard`) |
| `src/library/`, `src/storage/` | the library screen (`library`) and the browser storage: IndexedDB (`idb`, `library`, `color_variants`, `custom_materials`, `pattern_presets`), `session`, `marks` |
| `src/editor/deep_solve/`, `src/editor/cutting_mode/`, `src/editor/tutorials.rs` | Deep Solve, Cutting Mode and the tutorial browser's state |
| `ui/library/`, `ui/editor/cutting_mode*.slint`, `ui/editor/deep_solve_model.slint`, `ui/components/tutorial_browser.slint` | the library screen, Cutting Mode, the Deep Solve panel and the tutorial browser |
| `src/workers/` | the lazily created Worker pool (render Workers and the solve Worker when a design first shows on the Render tab or a solve needs them; the analysis Worker on first use) |

The logic that can be tested natively lives in `crates/pleochroma-web-core` (the Worker
protocol and handlers, chunk planning, settings and guide persistence payloads, the
custom-material library store and save outcome) and in the shared `pleochroma-editor`.
