# 2. Browsing the Catalog and Viewing a Design

## What You Will Do

This chapter covers searching and filtering your design library, selecting
a design, reading the 3D render viewport and its controls, and using the
tilt-performance graph to judge how a cut behaves as it tilts.

## Searching and Filtering

The catalog panel on the left lists every design matching your current
search and filters, and its header reads "Catalog (N of M)" — how many
match versus how many exist in total. If nothing matches, it shows "No
diagrams found / Try adjusting your search terms or filters."

- **Search box** (top toolbar): matches against a design's title and
  designer. Its hint text reads "Search title or designer... (Ctrl+F)", and
  Ctrl+F jumps to it, on every page and in every tab of the side panel (the tier list's own filter
  is Ctrl+Shift+F, Chapter 3). Clicking into the box, Tab or Ctrl+F unfolds the catalog panel if it was folded, so
  typing always shows the rows. A note is not part of the match — see Chapter 12. A small
  "×" appears once you've typed something, to clear it in one click.
- **Shape** and **Gear** drop-downs: filter to a specific shape
  classification or index-gear size.
- **Filters** button: opens the Advanced Filters panel (below). It turns
  amber with a dot when a filter is active but the panel is closed, so an
  active filter is never invisible.

### Advanced Filters panel

Click **Filters** to open it. The panel takes the keyboard focus: Tab walks its
controls, Escape closes it, and the **?** in its header opens this section. From
top to bottom:

1. A live count: "N of M designs match."
2. Four range sliders, each spanning the *actual* range present in your
   catalog (not a fixed scale): **Refractive Index**, **L/W Ratio**,
   **Volume (Vol/W³)**, **Facet Count**. Drag either handle; dragging one
   past the other pushes it along.
3. **RI Match (Current Material)** — a second, independent way to filter
   by refractive index: instead of a min/max range, this centers a
   tolerance band on a chosen value ("Center X ± Y"). The **Use Current
   Material** button snaps the center to whatever material is currently
   loaded in the 3D viewport, so you can quickly ask "what else in my
   library has roughly this stone's RI?"
4. **Show Ignored Designs** — a toggle to include designs you have marked
   Ignored (see the catalog card's right-click menu, below) in your
   results. Off by default; ignored rows that are shown render visually
   distinct (dimmed, amber-bordered).
5. **Tilt Performance** filters — narrow the catalog by how a design
   actually performs when tilted, e.g. "Windowing at most 20% (worst,
   ±45°)." Build one with the metric drop-down (Brilliance / Extinction /
   Windowing), the "at most" / "at least" choice, a threshold percentage
   slider, a tilt-radius slider, and "worst" or "mean" as the aggregate,
   then click **+ Add Filter**. If any active tilt filter is excluding
   designs that have no computed tilt curve yet, an amber notice tells you
   how many. In the Advanced interface (Chapter 17) it also offers a **Compute
   Missing Tilt Curves** button to fill that gap for the whole catalog in the
   background; in the Simple interface the notice says to switch to Advanced
   for it.
6. **My Designs Only** and **Tags** — restrict the list to the designs you
   imported yourself, or to one tag (click a tag chip again to stop). **My
   Designs Only** is grayed out while a remote library is showing.
7. **Reset Filters** — snaps every slider back to its full, unfiltered
   range and clears the toggles above.
8. **Regenerate for Filtered Set** (Advanced interface only) — **Regenerate
   Previews** and **Regenerate Tilt Curves** redo that work for just the designs
   the filters show now, which is handy after a renderer or material change.

A slider sitting exactly on its own full range's edge counts as
unfiltered on that side — this is what makes Reset genuinely clear
everything, including designs with no recorded value for that attribute.

## Selecting and Inspecting a Design

Click a card in the catalog to select it. The picture shows the selected design,
and, when nothing can be lost, the design opens for editing at once (Chapter 3,
"Loading a Design from the Catalog"); otherwise it is shown view-only, with the
reason on the **Tiers** tab. Each card shows two small
preview thumbnails (front and top view, once generated — otherwise a
placeholder "F"/"T"), the title, an optional shape badge, the designer, and
the gear/facet count. **Right-click** a card for:

- **Generate Previews** — render this design's own front/top thumbnails.
- **Compute Tilt Curves** — compute this one design's tilt-performance data
  (see below) ahead of time.
- **Ignore** / **Un-Ignore** — hide a design from ordinary search results
  (still visible in the Advanced Filters "Show Ignored Designs" mode).
- **Exclude from Planner** / **Include in Planner** — keep a design out of the
  Rough Planner's candidates (Chapter 15) and nothing else. Unlike **Ignore**, it
  hides nothing: the card stays in the list, marked "Not Planned", and previews and
  tilt curves are made as usual. It works on the local library only.
- **Build This Design** — turn the design into a step-by-step tutorial that
  rebuilds it from an empty design (Chapter 22); the steps button in the detail
  header below does the same.
- **Add Tag...** — type a tag to put on the design.
- **Delete...** — remove the design and the files attached to it from your
  library. You are asked to confirm first; a delete cannot be undone. It works on
  the local library only. The trash button in the detail header does the same for
  the selected design.

The same actions are on the three-dot button that appears when you point at a
card, and in the **Library > Selected Design** menu, which works from the keyboard
too. To move through the list without the mouse, Tab into it and use Up and Down;
Enter or Space selects the card.

Previews and tilt curves are rendered from the design's own design file (its
`.asc`, else `.gem`, else `.gcs` attachment) when the record has one, and from
the angle table only when it has none or the file cannot be read.

The **Library** menu (Advanced interface only) has **Regenerate Preview Images...**,
**Regenerate Tilt Curves...** and **Regenerate Both...**. Each opens a question first:
**Missing or Outdated Only** (the default; it shows how many designs that is, after a
moment of "counting...") renders just the designs with no picture or curve, a missing
front or top view, or a result made with other render settings, while **All Designs**
redoes the whole library. When nothing is missing the first choice reads "All designs
are up to date" and only **All Designs** can be started. The question also holds the
**Picture Quality** sliders described below; moving one counts the designs again for the
new values (the choice reads "counting..." and **Generate** stays off meanwhile). The two
**Regenerate for Filtered Set** buttons ask the same question about the filtered
designs. The offer at start-up, and **Compute Missing Tilt Curves**, are the "missing
or outdated only" choice without the question. Ignored designs are never included.
While a preview or tilt-curve batch runs, its progress line reads "Completed 37 / 412"
followed by the time left ("about 6 min left"); it says "estimating..." until a few
seconds of finished designs give a trustworthy rate, and it counts local and remote
work together.

The batch dialog also shows what each side is doing. When this computer's graphics card
traces the pictures, the first row reads "Local GPU: 3 in flight · 94% busy": how many
pictures the card is working on right now, and the share of the last moments in which the
card had work queued instead of waiting for the next picture to be prepared. The thin bar
under the progress bar shows the same share ("GPU busy 94%"). A share well below 100 %
means the processor cannot prepare pictures as fast as the card traces them. When the
pictures are traced on the processor (no usable graphics card, or the Solid and Ray-Traced
drafts) the row reads "Local: 3 / 8 lane(s) busy" and the bar "Local lanes 3 / 8". With a
remote in use, a "Remote:" row counts the pictures out on it. Under **Remote Only** the
local row and bar are not shown.

A batch of previews or tilt curves (several designs at once, from the library
menu or the filter panel) also renders on a configured remote coordinator when
Live Compute includes it, and keeps several pictures in flight on the remote
at the same time — how many is **Remote Lanes for Batches** in the Remote
Coordinator panel (Chapter 10).

Every preview question (the offer at start-up, the Regenerate entries and the question
after an import), in the Simple and the Advanced interface alike, has a **Picture
Quality** block with the two sliders that decide how the pictures look: **Preview Image
Size** and **Preview Samples**. They are the same sliders as Library Thumbnails in the
Render & Output tab (below), so a change is saved at once, and a note under them says
where to change them later (the Advanced interface, Render & Output, Library Thumbnails).
Changing a slider counts the designs again for the new values. The start-up question then
reads "Counting..." with **Generate** off, and afterwards shows the new number, or, when
every design already has a picture at these settings, "All designs already have pictures
at these settings." with only **Not Now** left. The Regenerate question counts again the
same way. The question after an import is never counted again: it keeps the designs it
was opened for, and the sliders only change how their pictures look.

After an import you are asked whether to generate previews for the new designs:
**Full Render** traces them as above, **Quick (Solid)** draws a flat-shaded solid
picture of each in moments on the CPU, and **Skip** generates nothing. Tick
**Remember My Choice** to stop being asked (the `import_preview_choice` setting). A
solid picture counts as a stand-in: the designs that only have one are offered again for
full rendering at the next start, from the library menu's regenerate entries, or one at a
time from a design's context menu.

**Quick (Ray-Traced)** is another import stand-in: eight fixed AA taps with Fire.
Its draft cache identity differs from a full preview, so a quick draft remains eligible
for full regeneration. **Render & Output → Library Thumbnails** independently selects
Path-Traced (the unchanged default) or Ray-Traced for persistent catalog pictures, and
**Thumbnail Backdrop** the tray they are drawn on: **Gray** by default, so a colorless stone
stands apart from its background, or **White** or **Black**. It is independent of the live
view's Backdrop. Changing either setting marks the old pictures outdated once; regenerate
to replace them.

When several materials fit a design's refractive index, the one its previews and tilt
curves use is the one that serves the stone best on windowing, extinction and
brilliance weighted equally, measured table-up and at two tilts, so a low windowing figure
that comes with heavy extinction does not win. It is chosen once per design and kept.

A design whose file names a material, or sets a girdle width, is not given that choice
at all. Its previews are drawn and its tilt curves scored in the file's own material (with
the refractive index and body color the file sets for it) and at the file's own size, as in
the editor and in exports, and the detail view's 3D picture shows the same stone. A design
without a material or a size in its file, including every design built from the angle
table, keeps the choice above at the default 7 mm.
Once selected, the detail header above the tabs shows the title, designer,
and a row of spec chips (Shape, Gear, Facets, L/W, H/W, C/W, P/W, Vol/W³,
R.I.) — each chip only appears when that value is known, and pointing at one
says what the figure is. Local designs get an inline pencil to rename, an
**Edit Metadata** button for the full set of fields, and a **Delete** button
(with a confirm step: the trash icon becomes "Delete? Yes No"). Every icon of the
header can be reached with Tab, and a screen reader hears each one by name. The
**Export .gcs** button (the "gcs" icon) is part of the Advanced interface
(Chapter 17). The **?** at the right opens this section of the manual. At the right end
of the header is the places segment: **Design (1)**,
**Cutting Instructions (2)** and **Files & Downloads (3)** — covered further in Chapters 1 and 3.

### The Cutting Instructions Tab

The **Cutting Instructions** page (press 2) lists the selected design's steps as
cards, one per tier in cutting order: the step number, the facet name, its angle, its
index positions, and any notes (a note is read-only here and opens the tier in
the Design place). A concave tier takes two lines, the facet and the tool line under it. From
1000 px wide a side panel shows the selected step with its index wheel. When the editor
holds a design, the cards follow that design.

![The Cutting Instructions tab: the design header above the table of tiers, angles and indices.](../../../../assets/cutting_instructions.png)

Every angle is a plain positive number; the side of the girdle comes from the
block the row belongs to, which the **Pavilion** and **Crown** pills below filter
on. The facet column shows the standard code (`P1`, `G1`, `C1`, `T`). A design
cataloged with older labels (`1`, `2`, `A`, `B`) shows the code with the
original label beside it in small type, for example `P2` with "was 3", so a
printed sheet that says 3 can still be matched to the row.

- The three pills above the table choose what it shows: **All Steps**,
  **Pavilion** (the steps below the girdle) or **Crown** (the steps above it).
  Each pill carries its own row count.
- **Copy as Text** copies the whole list to the clipboard, ready to paste
  into a document; **Print / PDF...** prints it and **Start Cut Mode** opens Cut Mode
  (Chapter 20). A filter box narrows the cards.
- From the keyboard, Tab into the table, then Up and Down move from row to row
  (skipping the rows the pills hide), Home and End jump to the first and last
  row, and Enter or Space copies the row you are on.
- The **?** at the top right opens this section.

If a design has no recorded cutting instructions, the tab says so.

## The 3D Viewport

Click **Design** in the places segment at the right end of the design header
(Design, Cutting Instructions, Files & Downloads), or press Ctrl+1. The place has one
picture of the stone and one side panel (below). The picture shows the design open in
the editor; with no design open it shows the design selected in the catalog, and with
neither, the start cards (Chapter 1). While a catalog design is on the picture
instead of the editor's own, the picture works as described here, but its tier list is
read-only and the facets cannot be clicked or dragged (Chapter 3).

![The picture in Solid shading.](../../../../assets/solid_rendering.png)

**The layout of the view.** The picture fills the whole area, and its border takes
the color of the render's own edge, so there are no bars beside it. Everything else
floats over it as glass:

- **Top left:** the view switch **Solid**, **Path-Traced**, **Ray-Traced** and, for the
  design open in the editor, **Diagram** (below about 1000 px wide it reads Solid,
  Path and Ray; the full names stay for screen readers). Solid is the flat-shaded
  stone with its handles and tools. Path-Traced and Ray-Traced are the traced
  pictures; keeping **Solid** selected with one of them draws the facet edges over the
  traced picture (click Solid again to leave it). Under the switch, in the Solid view,
  the **Show** group lists the overlays the Solid view has (Preform, Snap, Crystal Axis,
  Surface Finish, Slice and Pick Meet; in a narrow view a **Show** menu button holds
  them). In a traced picture without the Solid layer, Snap, Slice and Pick Meet are
  not listed and the drag handles and the Cut To slider are not drawn, so the picture
  stays clean; a cut that is active shows its Live Cut badge beside Show. The **Previewing** badge and the
  **Color Data Updated** badge sit as chips under the switch.
- **Top right**, one toolbar: **View** (a menu with the eight camera poses **Reset
  Camera**, **Front**, **Top**, **Bottom**, **Left**, **Right**, **Fit** and **Turn
  90°** when the picture is under about 1040 px wide, eight buttons above that),
  **Tilt Curve** (Advanced interface), **Diagnostics** (shown while the
  Path-Traced view is on), the accent **Export** button, a menu with **Picture…**,
  **Tilt Video…**, **Cutting Sheet (PDF)…** and **Render Jobs…**, and the **?**
  button. The lighting is not on the picture; it is the **Lighting** tab of the side
  panel.
- **Left:** the **FACE-UP** figures card (Brilliance, Fire, Scintillation, Windowing,
  Extinction and **Contrast**, with a bar for each; below them, in the Advanced
  interface, the **Zones (ASET-style)** block: a stacked bar and a legend of four
  cells, Red, Green, Blue and Dark, with a bare number each and the note "% of the
  face" beside the block's title, then the line "Dark = Leak 9 % + Lost 12 %" that splits
  the Dark share; then Axis and Doubling when set). The **?** button in the header opens
  "How the Face-Up Figures Are Measured" (below) as a popover beside the card, with a
  picture of the zones and an **Open in the Manual** link. Click the card to copy the figures
  (**Copy the Face-Up Figures**); the chevron in its
  header folds it to one line such as "Bril 55.7 · Wind 12.1 · Ext 32.2". It folds by
  itself in a narrow view, and the choice is remembered. A flagged value carries an
  amber dot and is announced as outside the usual range. In the Advanced interface a
  second card, **CENTER**, stands under it once the center of the face has been rated:
  **Reflection** (the share of the center that mirrors the viewer; amber-flagged when high),
  **Static** (the share that looks the same in every pose of a small rock) and **Light mix**
  (0 to 100, how many directions the center returns light from). They are rated on request
  and never per frame, table up and rocked under the Grading tray, whatever the viewport's
  light: press **Look at This Design** in the Optical Diagnostics panel (Chapter 9) or in the
  Paths view (Chapter 31). A change to the design takes the card away until the next look.
- **Bottom right**, in a traced view: the **status pill**: a pause or resume button
  and the state ("Live" or "Paused"), the stage, "96 / 256 samples" and the time left. It turns
  amber when the render is paused or held back by an export, a batch, or a long action:
  Optimize, Deep Solve and the Angle Sweep hold the render while they run and the pill
  reads "Paused while Optimize runs", "Paused while Deep Solve runs" or "Paused while
  the Angle Sweep runs" (the button is then disabled and says why). A muted note
  chip beside it carries the render's notes, and a thin line along the bottom edge
  grows from the left as the samples come in.
- **Bottom left:** a **mouse button** that opens the gestures card (below). It opens
  by itself the first time, closes when you first drag in the view and does not
  return by itself.
- **Problems** (an out-of-date render with its **Recompute** button, a graphics-card
  status, a refused render) appear as one banner at the top center, under the toolbar,
  which says in words what is wrong and holds its fix. The toolbar itself never
  changes shape.

**Camera and light controls:**

| Action | Effect |
|---|---|
| Left-drag | Orbit the camera around the stone, freely: over the table, under the culet, all the way round |
| Middle-drag, or Ctrl + left-drag (Cmd on macOS) | Move the stone within the picture to frame it, for example together with its reflection; the camera shifts sideways, so the stone is also seen from a slightly different angle. Orbiting, zooming, **Turn 90°** and a restart keep it there; **Reset Camera** and the named views (**Front**, **Top**) center it again |
| **Front** / **Top** (View) | Snap to the canonical poses: girdle edge-on with index 0 towards you, or straight down onto the table. Distance and lighting stay as they were |
| **Turn 90°** button | Turns the stone a quarter turn about its vertical axis and keeps the viewing angle, distance and lighting: an oval that runs top to bottom then lies across the picture, ready for a landscape export |
| Right-drag, or Shift + left-drag (traced views) | Move the light; with an HDR map loaded, turn the map instead |
| Alt + left-drag, or Ctrl + Shift + left-drag | Turn the stone itself, freely and the same way the orbit does, while the camera, the lights and the tray stay put (Stone Pose, below). **Reset Camera** keeps the pose |
| Scroll | Zoom |
| Click the FACE-UP figures card | Copy the face-up figures to the clipboard: Brilliance, Fire Index, Scintillation, Windowing, Extinction and, when measured, Contrast and the zones |
| Mouse button, bottom left | Show or hide this list of gestures in the view |

(Shift + left-drag exists because some laptop trackpads cannot produce a
genuine right-drag gesture.)

**The controls:**

- **View switch** — Solid, Path-Traced, Ray-Traced or Diagram (Chapter 13 describes
  the Solid view and the Diagram). Ray-Traced carries an
  **Approximate** chip, and its tooltip holds the note that it is an approximation.
  Ray-Traced is deterministic,
  uses the Advanced Render & Output tab's fixed AA taps and Fire, and bypasses denoising.
  It approximates tint and frost and omits polarization, doubling, haze,
  zoning and edge rounding. Its metrics and optical overlay
  are hidden; metrics and tilt curves themselves keep their existing analytic model.

- **Material and the Previewing badge** — the material belongs to the design; you see and
  change it in the **Stone** tab of the side panel (below and Chapter 6). While you look at the stone in another material, an
  amber badge, **Previewing <material>: not the design's material**, shows under the
  view switch and carries a **Back to Design** button. The badge also shows in the
  Design Settings material row, and in the Export and Tilt Video dialogs, so you
  always know which material a picture or a file will use. Nothing starts a
  preview by itself.
- **Side panel** — one panel with four tabs, **Tiers**, **Stone**, **Lighting** and
  **Render** (below). It sits beside the picture; the fold button at the top right of
  its header puts it on a rail of four buttons (tiers, stone, lighting, render), so the
  picture takes the room, and a press on a rail button unfolds the panel on that tab.
  **Ctrl+E** folds and unfolds it.
- **Lighting** — the **Lighting** tab of the side panel holds the lighting: the rig
  card and its gallery, the main light, the surroundings, the saved lightings and **Use
  This Lighting for This Design**. Nothing about lighting sits on the picture; in a
  traced view you move the light by right-dragging in it. The
  thirteen **lighting rigs** are in the Lighting tab's gallery. They are listed
  here in two families:
  - **Lit models** — what a stone looks like in a real scene. They darken the facets
    that would reflect your own head, the way a face-up stone really shows a dark table
    (the Head Shadow slider below sets how much), and their brilliance, windowing and
    extinction figures count every direction that is really lit, not only the brightest
    lamp:
    - **Light tent + black cards** — the default. A jewellery light tent: gray walls,
      one broad overhead softbox, three black cards for facet contrast and a small hard
      spark light for scintillation. The softbox follows the light azimuth/elevation
      controls; the cards sit 90°, 180° and 270° around from it.
    - **Grading tray (D65 hemisphere + head shadow)** — the
      whole sky above the girdle evenly lit, black below. The classic light-return
      model for comparing patterns, and the light the Optimize and Retarget searches
      score under. It is flat by design, so a tilt video under it shows no sparkle.
    - **White tray (lit from below)** — a bright, perfectly even white surround (the
      walls are the same brightness from the girdle to the zenith) over a bright
      ground, no cards and no spark: a stone on a white grading tray.
    - **Jewellery shop (diffuse + spots)** — a bright diffuse ceiling (walls about
      three times the tent's), the broad key, and small pinpoint spots, the light of a
      shop window or an office.
    - **Window daylight** — a dim room lit by one broad window: a single soft key
      light with a low cone and no cards or spark. The built-in view **Window daylight**
      (Views list) selects this light and puts it at 30° elevation, as a real window
      sits; with the default light elevation it would shine from high overhead instead.
    - **Daylight sky (no sun)** — a clear sky only, brighter towards the horizon, with a
      soft glow around the light direction and dark ground. There is no sun disc in
      it. (Settings saved as "Daylight sky + sun" open as this preset, which is what
      they always drew.)
    - **Daylight sky + direct sun** — the same sky plus a real sun, a hard-edged disc
      0.27° across. At the default light height it supplies about 82 % of the light,
      the rest is sky. A facet flashes, with fire, whenever it catches the sun; the
      sun follows the light azimuth/elevation controls and goes out when the light is
      below the horizon.
    - **Contrast view (ASET-style)** — a contrast view in the style of an ASET scope.
      The sky is colored by elevation: **green** from 0° to 45°, **red** from 45°
      to 75° and **blue** from 75° to 90° overhead, **black** below the horizon.
      There is no white balance and no head shadow, so you can see where in the stone
      the light returns from. It is a diagnostic view, not a photograph, and its figures
      are scored as the Grading tray. The FACE-UP card's **Zones (ASET-style)** count
      these same zones, as shares of the face (below).
  - **Studio** (the analytic studio rig): **D65 Daylight (6500K)**, **Incandescent
    (3200K)**, **Incandescent A (2856K)**, **Gem Studio Ring Lights** and **Dramatic
    Dark Spotlight**. A dark velvet backdrop with a key softbox, a fill and sixteen
    ring pinpoints: hard sparkle, clipped highlights, black everywhere else.
    Incandescent A is the standard tungsten lamp (2856 K) with white balance applied.
    The brilliance figures under a Studio rig are measured against that rig's own light
    sources; the Grading tray gives the standard figure.

  The rigs give very different amounts of light: the daylight sky about a fifth of
  the Grading tray's, a Studio key with its ring lights four to nine times as much.
  The app meters every rig the way a camera's light meter does, so at exposure 1×
  white paper under any rig, at any light direction, shows as the same off-white
  sheet the Grading tray gives it. A black velvet stays black and a gray card mid
  gray; only a direct reflection of a light source clips to white.
- **Exposure** (Lighting tab, last row of MAIN LIGHT) — a correction on top of
  the meter reading, a slider from 0.2× to 5× (default 1×, shown next to the label): 1×
  is the metered picture, below is darker, above brighter. It works the same for the lit
  models and the Studio rigs. It does not apply while an HDR environment map is loaded,
  which replaces the exposure and light-position controls (the map brings its own
  brightness and is not metered). A stored value outside 0.2× to 5× is pulled back into
  that range when the settings are read. Exports, render jobs and remote renders use the
  metered exposure too, so they look like the viewport.
- **Main light** (Lighting tab, MAIN LIGHT, above Exposure) — where the main light
  shines from, as two angles, drawn as a **dome seen from above** with rings at 30° and
  60° and 0° marked. Drag the dot, or focus the dome and use the arrow keys (left and
  right turn the azimuth by 5°, up and down change the elevation by 2°; hold Shift for
  finer steps). Beside it two typed fields, **Light Azimuth in Degrees** and **Light
  Elevation in Degrees**, apply on Enter or when you leave them. **Light Azimuth** is the
  angle around the stone, 0° to 360° (default 48°). **Light Elevation** is the height
  above the stone, about 8.6° (low and raking) to about 88.8° (nearly straight overhead)
  (default 72°). You can also move the light in the viewport itself: right-drag, or Shift + left-drag,
  changes both angles at once (the table above). With an HDR map loaded the same drag
  turns the map instead. The direction moves the light tent's
  overhead softbox (the black cards turn with it), the sun of **Daylight sky + direct
  sun**, the glow of **Daylight sky (no sun)**, the window of **Window daylight** and
  the key softbox of the Studio rigs. The **Grading tray** does not depend on it: the
  whole hemisphere is lit evenly, so the light direction changes nothing there. An HDR
  map ignores it too: while a map is loaded the dome becomes the map's rotation dial
  (**Map Rotation**, below).
- **Views** (Lighting tab, SAVED LIGHTINGS) — one-click saved looks.
  A view is a complete look: it stores the lighting rig *and* the light
  direction (azimuth and elevation), the exposure, the surface glare, the backdrop,
  the head shadow and the HDR environment map if one is loaded; for some views also
  the camera pose and zoom. Click a name to apply the view. Applying it
  sets every one of those values, so a view saved without an HDR map also takes a
  loaded map away and returns to its lighting rig; applying one that stores
  no camera pose leaves the camera alone, its turn around the stone and its zoom
  alike. A camera pose includes where the stone sits in the picture; one saved by an
  older version centers the stone. The built-in **Grading tray** sets its pose and fits the stone in the picture. Eight views come
  with the app and cannot be renamed or deleted:

  | View | Lighting rig | Light azimuth / elevation | Exposure | Backdrop | Stone Shadow | Camera |
  |---|---|---|---|---|---|---|
  | Studio Softbox | Gem Studio Ring Lights | 48° / 54° | 1× | Gray | on | not set |
  | Daylight Bright | D65 Daylight (6500K) | 30° / 65° | 1.3× | White | on | not set |
  | Dramatic Spotlight | Dramatic Dark Spotlight | 300° / 25° | 0.7× | Black | off | not set |
  | Light Tent | Light tent + black cards | 48° / 72° | 1× | White | on | not set |
  | Grading tray | Grading tray (D65 hemisphere + head shadow) | 48° / 72° | 1× | White | off | azimuth 0°, elevation 85° (looking almost straight down), fitted to the stone |
  | Daylight Sun | Daylight sky + direct sun | 30° / 55° | 1.5× | White | on | not set |
  | Window daylight | Window daylight | 40° / 30° | 1.2× | White | on | not set |
  | Presentation | Gem Studio Ring Lights | 48° / 72° | 1.4× | Black | on | product shot, see below |

  The first seven are viewing setups to judge a stone by. **Presentation** is the product shot
  of a jeweler's photo: the studio ring lights, raised to 72° so the glossy tray does not mirror
  them, over black velvet, brighter than the meter, for the
  most saturated color and the crispest sparkle when a picture should show the stone off rather
  than measure it. Applying it also lays the stone out like **Product Shot** (see Stone Pose
  below), for the design on screen: the camera drops to 15°, the stone stands facing the camera
  on the tray with its Stone Shadow and a Tray Reflection of 4 %, so the front shows to the
  camera with a mirror image on the floor below it. The pose depends on the design, so it is worked out when you apply the
  lighting, not stored in it; an export that fans out over lightings lays the stone out for the
  export's picture shape the same way. The lighting is still just a lighting afterwards:
  change the Tray Reflection, the Stone Pose or the camera as you like.

  The views on a white or gray tray switch the **Stone Shadow** on, so the stone sits on the
  paper; it shows best from a low angle. On black velvet nothing of it shows, and the
  Grading tray's even dome casts none worth drawing, so those views switch it off; on the
  Presentation view the stone stands on the tray, so it is on there too. Only **Presentation**
  switches on the **Tray Reflection**: on the other views a glossy tray mirrors the studio lamps
  as bright blobs, so add it yourself where it suits the picture.

  Every view uses the 16° head shadow. Under the Grading tray's evenly lit dome that
  shadow is the only thing that draws a face-up pattern; a larger one (Head Shadow, about
  24° for head and shoulders at close inspection) shows more of it, but then the
  brilliance figures do not match the ones Optimize scores with.

  **Save Current...** in the title of
  the SAVED LIGHTINGS section opens a name row. It holds a switch **Include the
  camera pose**: off (the default) saves the lighting alone, on also keeps the camera
  pose. The name box opens pre-filled with
  "<rig> – <date>" (for example "Light tent + black cards – 2026-10-12", numbered
  "(2)", "(3)" if the name is taken), so a saved lighting never shares a name with a
  rig; press Enter to keep it or type your own. Your own views are added to the same list, after
  the built-in ones, and can be renamed and deleted (the "..." menu of each chip, **Saved Lighting Options**, holds
  Rename, Usable for Export and Delete). The **Usable for Export** entry is the "usable
  for" mark: switch it on and the view is offered in the export dialog's list of lightings, so one export can
  render the stone under several of them (Chapter 9). New views start with it off.
  With the camera pose the view also keeps the Stone Pose (below).
- **Backdrop** (Lighting tab, SURROUNDINGS, a segment with color dots) — the surface the stone
  lies on: a matte tray under the stone, lit by the lighting rig and extending to the
  horizon. It is seen around the stone and through the stone's windows alike, so what
  shows behind a window is what is really there. Four choices: **White** (the default;
  white paper, 90 % reflectance), **Gray** (an 18 % gray card, the photographic
  standard), **Black** (black velvet, 2 %) and **As Lit** (the lighting's own ground; for
  the Grading tray that is nothing below the girdle, the ISO convention for light return,
  so windows look black). The tray is lit, not a light source: its brightness follows the
  lighting rig, the light direction (for the rigs that have one) and the exposure. In a
  view from the side the horizon is where it physically is, sky above and tray below with
  a soft band between. Three built-in looks bring their own tray: **Studio Softbox** sets
  Gray, because under the Studio rigs' ring lights a white tray is very bright, and
  **Dramatic Spotlight** and **Presentation** set Black (you can still pick another pill after
  applying them). An HDR environment
  map ignores the backdrop (the map is the whole world), and the choice grays out while
  one is loaded. The backdrop does not change the numbers: brilliance, extinction,
  windowing and the tilt curves are the same on every choice. Windowing is light that
  leaves through the pavilion; the render shows what that light looks at. Saved settings
  and saved lightings keep their own backdrop choice.
- **Stone Shadow** (Lighting tab, SURROUNDINGS) — off by default; six of the built-in
  views switch it on (see the table above).
  The stone casts its shadow and colored light onto the backdrop, as a stone on paper
  does. A ruby tints its shadow red; a dispersive stone can show rainbow fringes.
  It needs a studio light and a backdrop. The switch dims with an HDR map, As Lit,
  or "Contrast view (ASET-style)", and a reason chip on the row (for example "not with
  HDR") explains why. The tray touches the culet.
  Live viewing computes a Preview map in the background. A camera orbit reuses it;
  a change to the light rebuilds it. Exports, jobs, final images and batches compute a
  Final map before tracing. The setting belongs to saved lighting and this design's
  lighting. Tilt views do not show the stone shadow; a tilt video draws it only when its own
  **Stone Shadow** switch is on (Chapter 14). Metrics and catalog previews omit it.
- **Tray Reflection** (Lighting tab, SURROUNDINGS, under Stone Shadow) — a
  0–100 % slider in steps of 1, "Off" at 0 (the default). It turns the tray under the stone into a
  glossy surface; the value is how much light the surface reflects when seen straight on. About
  4 % looks like black acrylic or glass (with the Black backdrop, the classic jewelry-photo look),
  100 % is a mirror, and glancing views reflect more. The stone appears mirrored in it and light
  reaches the pavilion from below; what the surface does not reflect is the ordinary tray,
  including the Stone Shadow when that is on. It needs a studio light with a backdrop, so the
  row dims with an HDR map, As Lit or "Contrast view (ASET-style)"; while it is dimmed the
  row shows its name and the reason chip instead of a slider, as the Stone Shadow row does. The setting belongs to saved lighting and this design's lighting. Tilt views do not show it ("Tilt views don't show the tray
  reflection."); a tilt video draws it only when its own **Tray Reflection** switch is on
  (Chapter 14). Metrics and catalog previews omit it. The path cache declines it, and so does
  beam tracing (in a build with the `beam` feature), with a note each; with the Spectral GPU
  renderer, a graphics card that cannot run it leaves the render to the processor.
- **Stone Pose** (Lighting tab, SURROUNDINGS, under Tray Reflection) — stands the stone on the
  tray in another position than the one it was designed in: tipped onto a side, turned towards
  the camera, or lying on its table. The group has three rows and three buttons.
  **Tilt** (0° to 180°) tips the stone away from table-up: 90° stands the table upright and
  180° lays the stone on its table, pavilion up. **Turn** (0° to 360°) swings the tilt
  direction around the stone's vertical axis. **Spin** (0° to 360°) turns the stone about its
  own axis before it is tilted, which decides which girdle point ends up on the tray: for an
  oval, an emerald cut, a pear or a heart it is the difference between standing on the long
  side, the short side or the point. Each row has a slider and a number field (the slider
  updates the picture while you drag it; the field applies on Enter).
  **Face the Camera** sets Turn and Tilt so that the table looks at the camera from where the
  camera is now, taking the camera's height into account (a camera 15° above the tray gives a
  tilt of 75°; a camera below the horizon never lays the stone on its table), and keeps Spin.
  **Product Shot** does that and frames the picture for a product photo: it sets the camera
  pitch to 15° with no roll (the yaw stays), faces the stone to the camera, sets the distance
  to fit twice the stone's radius so the mirror image has room, and moves the stone in the
  picture so the point where it touches the tray sits at the middle (the stone above, its
  reflection below). The lighting is not touched; with the Tray Reflection at 0 a message says
  "Product Shot set the pose and the camera. Turn on the Tray Reflection for the mirror
  image.", and where the Tray Reflection cannot work (an HDR map, As Lit, "Contrast view
  (ASET-style)") it says "Product Shot set the pose and the camera. The Tray Reflection needs
  a studio light with a backdrop." **Reset**, in the group's title row, stands the stone as
  designed.

  The pose belongs to the world, not to the camera: the stone is turned about the middle of the
  stone (the point the camera orbits), and the lights, the HDR map, the tray and the camera stay
  where they were, so orbiting afterwards looks at the posed stone from other sides. The stone
  rests on the tray at its lowest point, so the tray drops as the stone tilts; the Stone Shadow
  and the Tray Reflection follow the posed stone. The crystal axis, the color zones, the
  inclusions and the polishing scratches turn with the stone. A pose is a picture setting: it
  changes nothing about the design.

  While the stone is posed, a chip over the picture reads "Stone Pose · tilted 70°"
  (with the current tilt; "Stone Pose · rotated" for a stone that is only turned or spun). It
  is a button: its note says "Stand the stone as designed", and a
  click resets the pose. You can also turn the stone freely in the picture itself, in
  every view mode except the Diagram, with **Alt + drag** or **Ctrl + Shift + drag**. In the Solid view the drag has to start
  beside the handles of a selected facet, and the Slice tool keeps drawing its line. The stone moves with the hand, the way the camera
  orbit moves it: dragging down rolls its top towards you, dragging up away from you, and
  dragging sideways turns it about the vertical. The stone never stops at table up or table
  down; it keeps turning over, like the orbit, and the sliders follow. Ctrl + Shift + drag is
  there because some Linux window managers take Alt + drag to move the window. While a drag or a slider is held the Stone Shadow is not
  rebuilt (the picture shows the stone without it) and the shadow comes back a moment after you
  let go; the Tray Reflection stays on, so the mirror image moves while you drag.

  The picture shows the posed stone in every mode: Solid,
  Path-Traced, Solid + Path-Traced and Ray-Traced. The Solid view is turned the same way, so with
  Solid selected over a traced picture its edges lie on the traced picture. Clicking, hovering, the handles and
  slice lines of the Solid view work on the stone as you see it, and an orbit, a pan, a zoom, Fit
  or a named view moves the camera only: the design is never changed by the pose.

  What shows the stone as designed, whatever the pose: the Diagram, tilt views and tilt videos (a
  tilt video can add the Stone Shadow and the Tray Reflection around the stone as options of its
  section; the stone's pose stays as designed), the metrics and figures (the FACE-UP card, the
  tilt curves), the cutting sheet, catalog previews and thumbnails. **Optical Diagnostics** is
  off while the stone is posed and says "Not with a Stone Pose", because the
  overlay describes the stone as designed. An export or a queued job draws the pose too, also
  when it is started from the Export menu of the picture (Chapter 9).

  The pose is remembered with the other settings. A saved lighting that was saved with
  **Include the camera pose** keeps the stone pose with the camera. Applying a lighting with a
  camera pose that holds no stone pose (the built-in Grading tray, or a view saved by an older
  version) stands the stone as designed, so the picture matches the figures it is there to
  judge; applying a lighting without a camera pose leaves the current pose alone. A design's own
  lighting (**Use This Lighting for This Design**) never carries a pose. **Reset this tab**
  at the bottom of the Lighting tab resets the pose as well; **Reset Camera** keeps it.
- **Surface Glare** (Lighting tab, the Viewer card; Advanced interface) — a 0–100 % slider in steps of 5
  (default 100 %). It scales the white mirror image of the light that a polished
  surface reflects, which is what a cross-polarised photograph removes: at 0 % the
  bright reflection of the light on the table disappears and the inner facets stay
  visible, while the light that entered the stone is untouched. It applies to the
  built-in lighting rigs (Studio and the lit models), not to an HDR environment
  map (the slider grays out while one is loaded), and it follows into the live view,
  remote and hybrid rendering and every export. The brilliance, windowing and
  extinction numbers, tilt curves and catalog previews never use it, and the Solid
  view is unaffected. "Reset to 100 %" restores the default.
- **Head Shadow** (Lighting tab, the Viewer card; Advanced interface) — a 0–30° slider (default 16°,
  0 = Off). On the lit models it is how much of the sky your own head hides: the
  dark table reflections a face-up stone shows. 16° is a head at arm's length. The
  slider also changes the brilliance, windowing and extinction figures under those
  presets, so a wider head shadow lowers the face-up brilliance.
  The Studio rigs (D65 Daylight, Incandescent, Incandescent A, Ring Lights, Dark
  Spotlight) ignore it, and so does an HDR map (the slider grays out
  while one is loaded; with a studio rig it grays out too and says "(not used by studio rigs)"). It follows into the live view, remote and hybrid rendering
  and every export; "Reset to 16°" restores the default.
- **Tilt Curve** and **Diagnostics** — the analysis group of the toolbar (the
  texts drop below about 1000 px). Tilt Curve opens the tilt-performance dialog
  (below); Simple mode hides it (Chapter 17); switch to Advanced to use it. Diagnostics
  (**Optical Diagnostics** to a screen reader) shows while the Path-Traced view is
  on, in both interfaces.
- **View** — **Reset Camera**, **Front**, **Top**, **Bottom**, **Left**, **Right**,
  **Fit** and **Turn 90°** (buttons on a wide picture, a menu on a narrow one), the pause
  and resume button of the status pill, and the **Export** menu (Chapter 9).
  **New/Edit Material...** is in the Stone tab's Material Menu.
- A round **?** button opens this part of the manual. Every button on the toolbar
  also has a hover note saying what it does, and you can reach each one with the
  Tab key and press it with Space or Enter.

**A stone that is cut back.** The picture's Cut To slider (Chapter 13) can show the
stone part-way through the cutting. The slider shows while Solid is selected; a traced
picture without Solid follows the cut too and keeps its badge. While it does,
a small amber badge over the picture says so and names the step, and its **Show
Finished** button puts the slider back to the finished stone. The badge appears only
for the design open in the editor: a catalog row you are browsing is always drawn
whole. Exports, the tilt video and the tilt curves never use the part-cut stone; they
always draw the finished gem (Chapter 9).

The material lists (the Stone tab's Material and Preview As combos, the New Design
dialog and the others) all show the same built-in
materials (including the zoned Ametrine) in alphabetical order (Diamond, Sapphire, Tourmaline, the
various garnets, Aquamarine, Morganite, and the rest — see Appendix C's
materials table for the full list and their optical values), followed by
any custom materials you create yourself. Saved settings remember the
material by name, so the ordering never affects what is restored.

**Optical performance readout:** the on-screen metrics are Brilliance
(percentage of light returned to the eye), Fire (a unitless index of
spectral flare), Scintillation (percentage), Windowing (percentage of the
face that reads as see-through rather than reflective — turns red above
10%), Extinction (percentage of the face that reads as dark shadow
instead of bright — turns amber above 12%), and Contrast (0 to 100: how finely the
viewer's own shadow is broken up across the face). The Advanced interface adds the
Zones (ASET-style) shares. "How the Face-Up Figures Are Measured" (below) defines each one.
These figures describe a clear stone with polished facets: when the stone has inclusions, a surface finish or play-of-color, the tooltip adds "Figures ignore ..." (Chapters 26 to 28).

### How the Face-Up Figures Are Measured

Every figure on the FACE-UP card is counted from the same pass of traced rays, so
none of them hides a weight or a tuned constant. This section says what is traced,
what each number counts and how to check one by hand. The card's **?** button opens
the short version of it, a popover that opens beside the card (its right edge plus a small
gap, at the card's top) with a side view of the zones: Green 0° to 45°, Red 45° to 75° and
Blue 75° to 90° above the girdle plane, Dark below it. Escape or **Close** shuts it, and
**Open in the Manual** in that popover brings you here.

**The rays.** The program looks straight down at the table through a grid of 18 by
18 spots laid over the stone. The grid is the stone's width across its short axis, and
only the spots inside a disc that covers about 95 % of that half-width are used: 180
spots. From each spot it sends five rays, from five slightly different eye
directions, into the stone, so at most 900 rays are traced. They are traced at one
wavelength, 589 nm (the sodium d-line), with up to 10 bounces inside the stone. Fire
is the only figure that also uses other wavelengths. Neighboring spots are about 6.3
% of the girdle width apart, so a pattern finer than that averages out. On an
elongated outline (an oval, an emerald) the grid covers the short axis, so the
far ends of the stone are outside every face-up figure.

**What happens to a ray.** A ray ends in one of four ways, and each way is counted in
exactly one place:

- It leaves **upward**, toward the viewer's side. Where it goes decides its zone
  (below). If that direction is lit and outside the head shadow, it also counts as
  **Brilliance**; if it is in the head shadow or not lit, it counts as **Extinction**.
- It leaves **through the pavilion**. That is **Windowing**, and it is the **Leak** part
  of Dark.
- It **never leaves**: no exit within the 10 bounces, or it goes out sideways. That
  is **Lost**, the other part of Dark, and it counts as Extinction.
- It does not enter at all (a blocked or invalid entry). It is in no figure.

**Zones (ASET-style).** The block under the bars says, for the whole face, which part
of the sky the light comes from. The zones are the ones the lighting **Contrast view
(ASET-style)** paints, measured by the elevation of the direction in which a ray
leaves the stone, above the girdle plane and with the sky fixed overhead:

| Zone | Elevation of the exit direction | Reads as |
|---|---|---|
| **Green** | 0° to 45° | light from low in the sky |
| **Red** | 45° to 75° | light from higher up |
| **Blue** | 75° to 90° | light from where your own head is: the shadow you cast |
| **Dark** | below the girdle plane, or never out | **Leak** plus **Lost** |

Each ray adds one share to the zone of its exit direction, so a share is a percentage
of the rays that hit the stone, which is an area share of the face. There is no
weighting by brightness. The sky ranges are the published sharp ones. This program
blends the zone edges so that a ray near 45° or 75° counts partly in both zones; the
blend runs from 43.4° to 46.6° around 45° and from 71.1° to 80.4° around 75°. That
smoothing is the program's own. **Dark** is the **Leak** (the same rays as Windowing,
and the part that corresponds to ASET's leakage) plus **Lost** (no exit within 10
bounces, or out sideways). **Lost is not an ASET zone**. Only the refracted light
counts: the glare from the first surface, which the Contrast view draws, is not in
the shares.

The shares do not depend on the lighting. Under any rig they are the same numbers, and
the zones stay overhead even when the camera tilts away from face-up, as in the
Contrast view. Face-up they are exactly the viewer's frame. The Baseline strip, Compare
and the Angle Sweep all measure face-up.

**Contrast.** One number from 0 to 100. It is **Pleochroma's own measure, not an AGS or
GIA figure**: neither organization publishes a numeric formula. They describe the
quality in words, as the relative size, arrangement and contrast of bright and dark
areas seen face-up (Moses, Reinitz, Johnson, King, Shigley, "A foundation for grading
the overall cut quality of round brilliant-cut diamonds", Gems & Gemology, Fall 2004,
40(3), 202-228), and Contrast is one way to put a number to the "pattern" wording of that
paper. The formula:

- For each spot of the grid, take its **Blue share** *b*: the part of its rays that leave
  in the blue zone, from 0 to 1 (a spot with no ray that hits the stone has none).
- Take every pair of spots that are **left-right or up-down neighbors** on the grid and
  both on the stone (328 pairs on a full disc).
- **Contrast = 100 x the mean of |b(i) - b(j)| over those pairs.** With no pair it is 0.

Only Blue counts as shadow. Dark (Leak and Lost) is not the viewer's shadow, but an edge
between a Blue spot and a Dark spot counts as one, like an edge between a Blue spot and
a bright one; the Dark share beside the figure shows when that matters.

A worked example on a grid of 3 by 3 spots, with the Blue share of each spot (the
numbers are 0 or 1 to keep it short):

| | | |
|---|---|---|
| 1 | 1 | 0 |
| 1 | 1 | 0 |
| 1 | 1 | 0 |

There are 12 neighbor pairs (6 left-right, 6 up-down). Only the 3 pairs across the middle
boundary differ, by 1 each, so Contrast = 100 x 3 / 12 = **25**. A single blue spot in
the center of an otherwise bright grid differs from its 4 neighbors: 100 x 4 / 12 =
**33.3**. A checkerboard of blue and bright spots differs in every pair and reads **100**.
A face that is all bright, all blue, or one smooth blue patch reads low.

How to read it: a **high** value means finely broken-up shadow, many small patches
beside bright ones. It is not a better grade, and it does not mean AGS Ideal, which asks
for contrast distributed evenly. A low value means no shadow or one big smooth shadow. The
amount of shadow is the Blue share, which is shown beside it. In the comparisons
(Baseline strip, Compare, Angle Sweep) a **higher** Contrast is counted as better, and a
change of less than **4 points** reads as "about the same".

**How steady the numbers are.** The grid is fixed, so Contrast can move a few points when
the stone is turned a little under it, or when a facet edge slides across a spot. One
spot changing from bright to Blue moves Contrast by at most about 1.2 points, and the 4
point threshold allows for a few such spots. Contrast is the noisiest on a frosted
stone, whose figures are a reproducible random estimate. On a birefringent stone each of
the two images counts for half, so a doubled facet shows as half-Blue spots. A concave
tier is handled as the other figures handle it: a ray that leaves through a groove wall
is scored as having left.

**The two identities.** Because every ray is counted exactly once, these two hold on the
card under every lighting, within rounding:

- **Red + Green + Blue + Leak + Lost = 100 %**, apart from the rare rays that are in no
  class.
- **Extinction = Lost + (Red + Green + Blue) - Brilliance.** Red + Green + Blue is all the
  light that leaves upward; Brilliance is the lit part of it outside your head's shadow;
  the rest of it, together with Lost, is Extinction. Dark is also Windowing plus Lost,
  as the card's line "Dark = Leak ... % + Lost ... %" shows.

**Where the figures show.**

- The **FACE-UP card** (the card on the picture while it shows a catalog design, and in
  the Simple interface also for the open design): the Contrast row in both interfaces; the **Zones
  (ASET-style)** block (a stacked bar and a legend of four equal cells, Red, Green, Blue and Dark, each
  with its share as a bare number, and the Leak and Lost split of Dark in the line "Dark =
  Leak ... % + Lost ... %") only in the **Advanced** interface. The block's note reads "%
  of the face": the numbers are percentages of the face. The shares are the same under every
  lighting.
- The card of the design open in the editor, in the Advanced interface (titled **VS
  BASELINE** once a Baseline is set, otherwise **FIGURES**): the Contrast cell and its
  change since the Baseline (no zones block, to keep the card short).
- The **Baseline strip**, **Compare** and the **Angle Sweep** (Chapters 5, 14 and 21).
- The command line: `pleochroma-cli metrics` prints Contrast and the six zone figures
  in the "Optics, table up" group, and the flag `--aset-grid` adds the 18 by 18 grid of
  Blue shares that Contrast is computed from ("." marks a spot off the stone), with the
  line "Contrast = 100 x mean |difference| over the ... pairs = ...". The grid is in the
  text report only, so a cutter can recompute the figure with a spreadsheet.

**Copying.** Click the card (its accessible name is **Copy the Face-Up Figures**) and the
clipboard gets "Optical Metrics:" and one line for each figure: Brilliance, Fire Index,
Scintillation, Windowing, Extinction, Contrast (for example "Contrast: 27.3") and, in the
Advanced interface once measured, "Zones (ASET-style): Red 44.0% · Green 19.0% · Blue 16.1%
· Dark 20.9% (Leak 9.0%, Lost 11.9%)".

ASET is a registered trademark of the Gemological Institute of America, Inc. (GIA). Pleochroma is not affiliated with or endorsed by GIA or the American Gem Society.

## The Parameters Dock

The design's tiers, the stone, its light and the technical render options live in
one **side panel**, the panel on the right-hand side of the Design place, with four tabs:

| Tab | What it holds |
|---|---|
| **Tiers** | The editor: the command bar, the Design Settings panel, the tier list and the inspector (Chapters 3 to 8). While the picture shows a catalog design instead of the editor's own, the tab holds that design's steps as a read-only list |
| **Stone** | The design's material and color, the girdle width, and the stone's render effects |
| **Lighting** | The lighting rig, the main light (dome, exposure), the surroundings (backdrop, Stone Shadow, Tray Reflection, HDR map), the viewer (glare, head shadow), saved lightings and this design's lighting |
| **Render** | Quality presets (Draft, Balanced, High, Custom), live-view details and compute, the Ray-Traced view, library thumbnails, and where exports start from |

The four tabs are a segment at the top of the panel (**Tiers**, **Stone**, **Lighting**,
**Render**). The Render tab's name on screen is "Render"; its accessible name is still Render & Output.

Open a tab from any of these places; they all lead to the same panel:

- The segment at the top of the panel, and the four buttons of the **rail** the folded
  panel leaves (tiers, stone, lighting, render); the rail lights the open tab's button.
  The fold button at the right end of the panel's header (**Fold the panel away to its
  rail: the picture takes the room**) puts the panel on the rail, and a press on a rail
  button unfolds it on that tab.
- The **View** menu: **Stone Properties...**, **Lighting & Environment...**, **Render &
  Output...**, and **Show the Side Panel** (which reads **Fold the Side Panel
  Away** while the panel is open).
- The keyboard: **Ctrl+Alt+1**, **Ctrl+Alt+2**, **Ctrl+Alt+3** open Stone, Lighting
  and Render; **Ctrl+E** folds and unfolds the panel (Appendix B).
- The command palette (Chapter 19): "Stone Properties...", "Lighting & Environment..." and
  "Render & Output...". The "Render Settings..." entry is an alias that opens the
  Render & Output tab.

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

At the foot of each tab, **Reset This Tab** (a quiet link) asks for confirmation (press it once to see
"Reset <tab>?", then **Confirm**, or **Cancel**). It puts back the defaults of that tab
only:

- **Stone** resets only the stone's render effects (below). It never touches the
  material, the color or the width, because those are edits of the design you can undo.
- **Lighting** returns to the default rig, light direction, exposure, glare,
  head shadow and backdrop, and drops a loaded HDR map. Saved lightings are kept.
- **Render** puts the quality preset, the live-view, compute and thumbnail values and the
  output defaults back.

The gestures card and the folded or open state of the figures card and of the tab cards
are not reset by Reset This Tab.

## The Stone Tab

The design is the single source of truth for the stone. Everything here applies at once
and, except where it says otherwise, is saved in the design and can be undone.

![The Stone tab of the Parameters dock.](../../../../assets/parameters_stone.png)

**Material and color.** The tab opens with an identity card: the material's name with its
family line under it, and a **Material Menu** (the "..." button) holding **RI Override**,
**New/Edit Material...**, **Material Reference...** and, while a preview runs, **Preview
Color**. Under the name, chips give the material's facts, in this order: **RI** (the
effective refractive index; a click on it opens the **RI Override** in the Advanced
interface), **Critical** (the critical angle), **Dispersion** (B–G), **SG** (specific
gravity), **Mohs** (hardness) and **Toughness** with its grade (for example "Toughness
Poor" for a topaz).
A chip is left out when no source gives its value, never filled with "Not recorded". The
card's **cleavage line** follows: "Cleavage: ..." in muted text, and in amber with a
warning mark when the cleavage is a cutting risk (perfect, good or distinct). A custom
material with no gem data shows "No gem data yet — add it in the Material Editor" there,
and the link opens the editor. At the card's foot the **Material Details...** button opens
the Material Reference window on this material, for care, fracture, sources, the weight and
the curves (Chapter 6). Below the card
are the **Material** combo (built-in materials, then your own, then "Custom RI...") and,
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
<material>: not the design's material". **Back to Design** ends it. A preview never starts by itself, and
no other control can leave the view on a material different from the design's: choosing
a material in the Material combo edits the design (and an undo step), it does not start
a preview, and while a preview is on the design's own edits are still made to the
design. While previewing, a **Preview Color** control tries a color on the preview
material (view only). **Save & Apply** in the material editor and a color taken from the
Rough Planner are explicit changes of the design's material: each is one undo step and
ends a running preview. A preview that is running keeps its badge, with **Back to
design**, on the picture in both interfaces.

**Library designs.** When the picture shows a catalog row you are only
browsing and the editor's design is not on it, there is no design material to change. The tab then says **Library design:
shown as <material>** and offers a view-only **Material** and **Color**, remembered as
your preference for library rows and never saved with the catalog entry. The stone is
shown at the girdle width its design file sets, or at the default 7 mm when the file
sets none, and the effects below start from the defaults and are marked
**Not Saved (View Only)**. Open the design for editing (a click on its card does it
when nothing can be lost) and its own values return.

**Girdle Width (mm).** One field, the stone's width across the girdle (the short side of a
long outline), saved in the design with undo. The Preform tab's
**Girdle Width** is the very same value, so editing either field changes both, and a
refresh of the design never overwrites a number you are still typing. Press Enter (or
leave the field) to apply; the Preform tab's field applies the same way, on Enter or
when you leave it. You can type arithmetic such as `6.5+0.25`. A blank field
means "not set": the tab then says "Not set in the design: colors are shown for 7 mm".
The note under the field says where things stand: "Saved in the design: X mm.", "Not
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

## The Lighting & Environment Tab

![The Lighting & Environment tab of the Parameters dock.](../../../../assets/parameters_lighting.png)

One set of values describes the lighting everywhere: the live view, the lighting stored
for a design, your saved lightings and the lighting a render job freezes. The tab has these
parts, from the top:

- **The rig card** — a picture of the rig, its short name, a one-line blurb, a chip
  (Lit model, Studio or Analysis) and **Change**. Change opens the **gallery of rigs**,
  grouped into LIT MODELS, STUDIO and ANALYSIS (the thirteen rigs listed under *Lighting*
  above); **Close Lighting Rigs** closes it. A studio rig, a lit model or an HDR map
  replaces the others.
- **MAIN LIGHT** — the **dome** seen from above and its two fields, **Light Azimuth in
  Degrees** and **Light Elevation in Degrees** (see *Main light* above), then **Exposure**.
  You can also move the light by right-dragging, or Shift + left-dragging, in a traced view of the picture.
  While an HDR map is loaded the dome becomes the map's rotation dial: only the azimuth
  works, the caption reads **Map Rotation**, and the field is **Map Rotation in Degrees**
  (0° to 360°; right-dragging, or Shift + left-dragging, in the viewport turns the map
  too). The row **Turns with the Camera** keeps the map fixed relative to the view, so
  orbiting turns the stone under the same surroundings; off keeps the map fixed in the
  world. Switching it keeps the picture as it is. The turn belongs to the map: it is
  saved with a saved lighting, and used by exports, render jobs and tilt videos.
- **SURROUNDINGS** — the **Backdrop** segment (As Lit, Black, Gray, White, each with a
  color dot), the **Stone Shadow** and **Tray Reflection** rows (a row that cannot work
  shows a reason chip, for example "not with HDR", in place of its slider), and the
  **HDR Environment Map** row: "None" or the file name, **Choose...** (which picks a .hdr
  file and loads it in one step) and a clear button once one is loaded. After the Tray
  Reflection row comes the **STONE POSE** group: the rows **Tilt**, **Turn** and **Spin**
  (slider and field each), the buttons **Face the Camera** and **Product Shot**, and **Reset**
  in the group's title row, with a line saying that the stone rests on the tray at its lowest
  point, that the shadow and the reflection follow, and that the design, the Diagram, the
  metrics and the Tilt views stay as designed
  (see *Stone Pose* above). In the Simple interface the three rows Tilt, Turn and Spin are
  hidden; Reset, **Face the Camera**, **Product Shot** and the Alt + drag in the picture stay.
- **The Viewer card** (Advanced interface; folded until opened, unless a value is off its default) —
  **Surface Glare** and **Head Shadow**, each with its reset link. Its summary reads
  "Glare 100 % · head shadow 16°". Both gray out while an HDR map is loaded. In the Simple
  interface a value of the card that is off its default shows the note "Some advanced
  settings are in use. Switch to Advanced to see them."
- **SAVED LIGHTINGS** — chips with a rig picture and the name, the design's own
  starred. Click a chip to apply it; the "..." menu of a chip (**Saved Lighting
  Options**) holds Rename, Usable for Export and Delete. **Save Current...** in the
  section title opens the name row with the switch **Include the camera pose**.
  Under the chips, **Use This Lighting for This Design** (and **Forget for This
  Design** once one is saved; the group called "Lighting This Design Opens With";
  Chapter 9). A saved lighting holds the whole look: rig, light direction, exposure,
  glare, backdrop, head shadow, the "Stone Shadow" and "Tray Reflection" settings, the
  HDR map if any, and optionally the camera pose, which then includes the Stone Pose.

The camera buttons are not in this tab: the picture's View buttons or menu have them
(Reset Camera, Front, Top, Bottom, Left, Right, Fit, Turn 90°).

Because the tab sits beside the picture, a traced view can be lit without
leaving it, and the Optimize tab's note about the studio rig links straight here
(**Change the Lighting Rig...**).

## The Render & Output Tab

Open the **Render & Output** tab for the list below. Every setting has a hover note that
says what it does.

![The Render & Output tab of the Parameters dock.](../../../../assets/parameters_render.png)

**Quality presets.** The tab opens with four tiles, **Draft**, **Balanced**, **High** and
**Custom**, and a status line saying what is set. A preset sets the target samples, the
resolution and the bounces; changing any detail below switches the tile to Custom, and
Custom remembers your own values. Below the tiles the settings sit in cards that fold:
**Live View Details**, **Compute**, **Ray-Traced View**, **Library Thumbnails**, and an
**EXPORTS START FROM** card that shows where the Export and Tilt Video dialogs begin.
The tilt performance curve opens from the Tilt Curve button of the picture.

In **Simple mode** (Chapter 17) the tab shows the presets, Target Samples, Render Resolution, Denoise
Live View and the output defaults. It hides Library Thumbnails (Preview Image Size and
Preview Samples), Motion Preview Resolution, the Compute section (Live Compute with Live
Transfer, Local Compute) and Max Ray Bounces; those are
the Advanced settings below. A hidden setting keeps its value and still applies. (The two
Library Thumbnails sliders are also shown in the preview question in either interface.) If one of
them is not at its default, the tab says "Some advanced settings are in use. Switch to
Advanced to see them."

**Live View Details** (the first card, open by default; its summary names the preset)

- **Target Samples** — how many samples per pixel the live render converges to, in powers
  of two (8 up to 1024; default 256). More samples mean a cleaner, less grainy image but a
  slower render.
- **Render Resolution** — four fixed choices: 640×480, 800×600 (default),
  1280×720, 1920×1080.
- **Motion Preview Resolution** (Advanced) — Off (default), Half, or Quarter: while
  you're actively dragging the camera, the app can render at a reduced
  resolution for smoother movement, then snap back to full resolution once
  you stop.
- **Max Ray Bounces** (Advanced) — 4, 8, 12 (default), 24, 64, or 128. Higher values
  model more light bounces (useful for strongly dispersive or heavily
  faceted stones) at a rendering-time cost that grows faster on GPU than
  on CPU. The same six choices appear in the Export and Tilt Video dialogs.
- **Denoise Live View** — a switch that smooths the grain out of the live picture while
  it builds up. It is the same switch as the Remote Coordinator dialog's "Denoise Merged Image".

The Target Samples slider, the Render Resolution box, the Motion Preview Resolution
and Max Ray Bounces choices and the Denoise switch all change the preset tile to
**Custom** when you touch them.

**Compute (Advanced card)** — its summary reads "This PC · CPU", "This PC · CPU + GPU"
or "... + remote", and its first row, **This PC**, says what traces the picture.

- **Live Compute** — Local Only, Remote Only, or Local + Remote (default,
  once a remote coordinator is configured) — see Chapters 9 and 10. The remote choices are
  offered only when a coordinator is configured, and a grayed choice says why in its hover
  note. Below it, the **Live Transfer** of the remote is shown read-only, with an **Open
  Remote Settings...** link; it is one control per remote, set in the Remote Coordinator
  dialog (Chapter 10).
- **Local Compute** — CPU, CPU + GPU (default), or GPU Only. **This choice
  only appears on a build compiled with GPU support**; an ordinary build
  has no such choice and always renders on CPU. Even "GPU Only" quietly
  falls back to CPU for a scene the GPU can't handle (no usable graphics
  adapter, or an HDR environment map too large for the graphics card's
  memory limits), so nothing ever fails to render outright. Concave tools
  (Chapter 16) are traced on the graphics card like any other facet.

**Ray-Traced View (Advanced card)** — **Smoothing** (announced as Anti-Aliasing: Off, 4×,
8× or 16×) sets how many fixed sample positions each pixel averages, and the **Fire**
switch separates three color rays with the material's dispersion. A note under them lists
what the Ray-Traced view leaves out (polarization, double refraction, haze, zoning, edge
rounding, paths beyond the bounce cap).

**Exports Start From.** The Export and Tilt Video dialogs open with the settings of your last
run: output size, samples, bounces, color space, compute target and transfer (and, for the
video, the file-name template). Starting an export or a video remembers the values it used.
The card shows both sets as two read-only lines, **Still Picture** and **Tilt Video**; the
controls themselves are in the dialogs, where you can still change them for a single run.
The links **Open Export Dialog...** (**Export…**) and **Open Tilt Video...** (**Tilt…**) on
the lines open those dialogs. Resetting the tab puts the defaults back.

**Library Thumbnails (Advanced card)** — **Renderer** (announced as Thumbnail Renderer:
Path-Traced or Ray-Traced), **Backdrop** (Thumbnail Backdrop: White, Gray or Black; Gray by
default), **Preview Image Size** (96 to 256 pixels) and **Preview Samples** (32 to 512; shown
for the Path-Traced renderer only) for the small pictures the catalog draws. The same
choices appear as **Picture Quality** in the preview question, in either interface (above);
both places change the same settings.

The tilt-performance graph is not on this tab; it opens from the **Tilt Curve** button
(below).

## Reading the Tilt-Performance Graph

Click **Tilt Curve** (in the picture's toolbar, or on the editor's command bar) to open **Tilt Performance Curve Analysis**. This
answers a real cutting question: how does the stone's performance hold up
as it tips away from being viewed straight-on?

![The Tilt Performance dialog with the brilliance curves of a spinel design.](../../../../assets/tilt_performance.png)

The sweep covers −90° to +90° of tilt away from "table-up" (looking
straight down through the table), in 1° steps, for the material currently
selected. A caption reminds you that between the 181 measured points, the
curve and any hover readout are straight-line interpolated, not
freshly ray-traced. The graph always draws the full range, all tilts to ±90°; the
Tilt Average Range preference (Chapter 17) does not change it.

**The three curves:**

- **Brilliance % (Light Return)** — the percentage of light returned to
  the eye at that tilt.
- **Windowing % (TIR Leakage)** — the percentage of the face reading as
  see-through: light is passing straight through the pavilion instead of
  reflecting back, the classic "fish-eye" look.
- **Extinction % (Shadows)** — the percentage of the face reading as dark,
  dead shadow instead of bright.

Contrast and the zone shares have no tilt curve yet: the zones stay overhead, so a tilted
reading would not be the viewer's own shadow.

Choose a **Tilt Axis** — 0° (length), 45°, 90° (width), or 135° — to see
the sweep along one particular compass direction around the stone, or turn
on **All** to overlay all four at once. Three badges report the face-up
(0° tilt) values for whichever axis is selected: Face-Up Brilliance,
Face-Up Windowing, and Extinction Shadow.

Computing all four full sweeps takes about a second and a half; the dialog
shows an explicit "Sweeping..." message rather than a silent spinner while
it works, and the result is kept so reopening the dialog on the same
inputs doesn't repeat the wait.

The sweep follows the stone's frosting: facets a design cuts frosted (Chapter 4,
"Frosting a Tier") scatter light, so a frosted design's curves differ from its
polished ones, while a design without frosting is swept exactly as before.

**Hovering the chart** snaps to the nearest whole degree and shows a small
floating card with a live mini-render of the stone at exactly that tilt
and axis, plus the interpolated value of each visible curve at that point.

**The curves always belong to the stone as it is loaded.** Opening the
dialog sweeps the current design, material and light, and a change to the
facets while it is open starts a new sweep by itself. When the curves on
screen no longer describe the stone, a **Stale: Design Changed** badge
appears with a **Recompute** button that sweeps it again.

A **Copy 181-Point Data Table** button at the bottom copies the full
numeric sweep (all four axes) to the clipboard for your own analysis.

## Next Steps

Continue to Chapter 3 to load a design into the editor, or Chapter 9 to
export a still image of what you're viewing here.
