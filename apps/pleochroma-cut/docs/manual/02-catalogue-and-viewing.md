# 2. Browsing the Library and Viewing a Design

## What You Will Do

This chapter covers searching and filtering your design library, selecting
a design, and reading the picture and its controls.

## Searching and Filtering

The library panel on the left lists every design that matches your search and
filters. Its header reads "Library (‹N› of ‹M›)": N designs are listed of the
M that match. The list shows at most 1,000 designs, so the two numbers differ
only when more than that match. If nothing matches, the list says so and
suggests other search terms or filters. While the list is
still being read it shows "Searching...", and an empty library shows "The
library is empty".

**Library > Reload Library** reads the list again, for example after another program changed the library; your search and filters stay.

- *Search box* (top toolbar): finds designs whose title, designer, design ID or
  tier notes contain the words. Its hint text reads "Search title, designer or notes... (Ctrl+F)", and
  Ctrl+F jumps to it, in every place and in every tab of the side panel (the tier table's own filter
  is Ctrl+Shift+F, Chapter 3). Clicking into the box, Tab or Ctrl+F unfolds the library list if it was folded, so
  typing always shows the rows. A design can be listed because of a note although its
  title does not contain the word. A small
  `×` appears once you've typed something, to clear it in one click.
- **Shape** and **Gear** drop-downs: filter to a specific shape
  classification or index-gear size.
- **Filters** button: opens the Advanced Filters panel (below). It turns
  amber with a dot when a filter is active but the panel is closed, so an
  active filter is never invisible.

### Advanced Filters Panel

Click **Filters** to open it. The panel takes the keyboard focus: Tab walks its
controls, Escape closes it, and the **?** in its header opens this section. From
top to bottom:

1. A live count: "‹N› designs match", or "‹N› of ‹M› matching designs shown"
   when more than 1,000 match.
2. Four range sliders, each spanning the *actual* range present in your
   library (not a fixed scale): **Refractive Index**, **L/W Ratio**,
   **Volume (Vol/W³)**, **Facet Count**. Drag either handle; dragging one
   past the other pushes it along.
3. **RI Match (Current Material)** — a second, independent way to filter
   by refractive index: instead of a min/max range, this centers a
   tolerance band on a chosen value ("Center X ± Y"). Switching it on starts
   at the refractive index of the material on screen, unless you moved the
   center yourself. The **Use Current
   Material** button snaps the center to whatever material is currently
   loaded in the picture, so you can quickly ask *what else in my
   library has roughly this stone's RI?*
4. **Show Ignored Designs** — a toggle to include designs you have marked
   Ignored (see the design card's right-click menu, below) in your
   results. Off by default; ignored rows that are shown render visually
   distinct (dimmed, amber-bordered).
5. **My Designs Only** and **Tags** — restrict the list to the designs you
   imported yourself, or to one tag (click a tag chip again to stop). **My
   Designs Only** is grayed out while a remote library is showing.
6. **Tilt Performance** filters — narrow the library by how a design
   actually performs when tilted, e.g. *Windowing at most 20% (worst,
   ±45°).* Build one with the metric drop-down (Brilliance / Extinction /
   Windowing), the "at most" / "at least" choice, a threshold percentage
   slider, a tilt-radius slider, and "worst" or "mean" as the aggregate,
   then click **+ Add Filter**. If any active tilt filter is excluding
   designs that have no current tilt curves (none, or out of date), an amber
   notice tells you how many. In the Advanced interface (Chapter 17) it also
   offers a **Compute Missing Tilt Curves** button that computes those designs
   for the whole library in the background; in the Simple interface the notice
   says to switch to Advanced for it.
7. **Reset Filters** — snaps every slider back to its full, unfiltered
   range and clears the toggles above.
8. **Regenerate for Filtered Set** (Advanced interface only) — **Regenerate
   Previews** and **Regenerate Tilt Curves** redo that work for just the designs
   the filters show now, which is handy after a renderer or material change.

A slider sitting exactly on its own full range's edge counts as
unfiltered on that side — this is what makes Reset genuinely clear
everything, including designs with no recorded value for that attribute.

## Selecting and Inspecting a Design

Click a card in the library list to select it. The picture shows the selected design,
and, when nothing can be lost, the design opens for editing at once (Chapter 3,
"Loading a Design from the Library"); otherwise it is shown view-only, with the
reason on the **Tiers** tab. Each card shows two small
preview images (front and top view, once generated — otherwise a
placeholder "F"/"T"), the title, an optional shape badge, the designer, and
the gear/facet count. Right-click a card for:

- **Generate Previews** — render this design's own front and top preview images.
- **Compute Tilt Curves** — compute this one design's tilt-performance data
  (Chapter 32, "Reading the Tilt Chart") ahead of time.
- **Ignore** / **Un-Ignore** — hide a design from ordinary search results
  (still visible in the Advanced Filters "Show Ignored Designs" mode).
- **Exclude from Planner** / **Include in Planner** — keep a design out of the
  Rough Planner's candidates (Chapter 15) and nothing else. Unlike **Ignore**, it
  hides nothing: the card stays in the list, marked "Not Planned", and previews and
  tilt curves are made as usual. It works on the local library only.
- **Build This Design** — turn the design into a step-by-step tutorial that
  rebuilds it from an empty design (Chapter 22). **Build This Design** in the
  design header's **...** menu does the same.
- **Add Tag...** — type a tag to put on the design.
- **Delete...** — remove the design and the files attached to it from your
  library. You are asked to confirm first; a delete cannot be undone. It works on
  the local library only. **Delete This Design...** in the design header's **...**
  menu does the same for the selected design.

The same actions are on the three-dot button that appears when you point at a
card. The menu **Library > Selected Design** has them too, except
**Add Tag...**, and works from the keyboard. To move through the list without the mouse, Tab into it and use Up, Down, Home and End;
Enter or Space selects the card.

The design header above the picture shows the title, the designer and a row of
chips: Shape, Gear, Facets, L/W, H/W, C/W, P/W, Vol/W³, R.I. and Material (a guess
from the design's data). A chip appears only when its value is known; point at one
to read what it means. For a design of your own library a pencil beside the title
renames it, and one beside Shape corrects the shape, which reads "Unset" until it
has one. While the picture shows the design open in the editor, the header is one
line high, with fewer chips and no pencils. The disk button (announced as Export .asc) saves the
original file stored in the library, or a file rebuilt from the cutting
instructions when there is none. The **...** button beside it opens a menu:

- **Open on the Web** and **Copy Link**, for a design of a remote library that has a web address;
- **Build This Design** (Chapter 22);
- **Edit Metadata**, for a design of your own library: title, designer, shape, refractive index, gear, facet count and proportions;
- **Export Gem Cut Studio File** (Advanced interface, Chapter 17);
- **Delete This Design...**, which asks in the "Delete Design?" question before anything is removed.

Every button of the header can be reached with Tab, and a screen reader hears each
one by name; the **...** button is announced as More Actions. The round **?** at the
right opens this section. At the right end of the header is the places segment:
**Design** (Ctrl+1), **Cutting Instructions** (Ctrl+2) and **Files & Downloads**
(Ctrl+3), described in Chapters 1 and 3. In a narrow window the last two segments read
"Cutting" and "Files".

Previews and tilt curves are rendered from the design's own design file (its
`.asc`, else `.gem`, else `.gcs` attachment) when the record has one, and from
the angle table only when it has none or the file cannot be read.

In the Advanced interface the **Library** menu has four batches:
**Regenerate Preview Images...**, **Regenerate Tilt Curves...**,
**Regenerate Both...** and **Compute RI Ranges...** (Chapter 6).
**Plan Rough...** (Chapter 15) and the submenu **Selected Design** are there in
both interfaces. Each of the three Regenerate items opens a question first:
**Missing or Outdated Only (‹N› designs)** (the default; it shows how many designs that is, after a
moment of "counting...") renders just the designs with no picture or curve, a missing
front or top view, or a result made with other render settings, while **All Designs (‹N›)**
redoes the whole library. When nothing is missing the first choice reads "All designs
are up to date" and only **All Designs (‹N›)** can be started. The question also holds the
**Picture Quality** sliders described in Chapter 33; moving one counts the designs again for the
new values (the choice reads "counting..." and **Generate** stays off meanwhile). The two
**Regenerate for Filtered Set** buttons ask the same question about the filtered
designs. The offer at start-up is the *missing or outdated only* choice without the
question. So is **Compute Missing Tilt Curves**, which computes the designs with no
current tilt curves (none, or out of date). Ignored designs are never included.
While a preview or tilt-curve batch runs, its progress line reads "Completed 37 / 412"
followed by the time left ("about 6 min left"); it says "estimating..." until a few
seconds of finished designs give a trustworthy rate, and it counts local and remote
work together.

A running preview or tilt-curve batch can be put aside: **Hide** in its dialog (or Escape)
closes the dialog and the batch goes on, so you can keep working. The status strip of the
Design place then shows a chip such as "Previews: 120 of 2103"; click it, or choose **Show
the Running Library Batch** in the **Library** menu or the command palette, to see the dialog
again. When a hidden batch ends, its summary is shown as a message and the chip reads
"finished" until you have opened and closed the dialog.

The batch dialog also shows what each side is doing. When this computer's graphics card
traces the pictures, the line reads "Graphics card: 3 pictures in work · 94 % busy": how many
pictures the card is working on right now, and the share of the last moments in which it had
work queued instead of waiting for the next picture to be prepared. The thin bar under the
line shows the same share. A share well below 100 % means that the processor cannot prepare
pictures as fast as the card traces them. When the processor draws the pictures (no usable
graphics card, or the Solid and Ray-Traced drafts), the line reads "This computer: drawing 3
pictures, 8 at most". With a coordinator in use, a line such as "Coordinator: 2 pictures"
counts the pictures out on it. Under **Remote Only** the line of this computer and its bar
are not shown.

A batch of previews or tilt curves (several designs at once, from the library
menu or the filter panel) also renders on a configured remote coordinator when
Live Compute includes it, and keeps several pictures in flight on the remote
at the same time — how many is **Remote Lanes for Batches** in the Remote
Coordinator panel (Chapter 10).

Every preview question (the offer at start-up, the Regenerate entries and the question
after an import), in the Simple and the Advanced interface alike, has a **Picture
Quality** block with the two sliders that decide how the pictures look: **Preview Image
Size** and **Preview Samples**. They are the same sliders as Library Preview Images in the
**Render** tab (Chapter 33), so a change is saved at once, and a note under them says
where to change them later (the Advanced interface, the **Render** tab, Library Preview Images).
Changing a slider counts the designs again for the new values. The start-up question then
reads "Counting..." with **Generate** off, and afterwards shows the new number, or, when
every design already has a picture at these settings, "All designs already have pictures
at these settings." with only **Not Now** left. The Regenerate question counts again the
same way. The question after an import is never counted again: it keeps the designs it
was opened for, and the sliders only change how their pictures look.

After an import you are asked whether to generate previews for the new designs:
**Full Render** traces them as above, **Quick (Solid)** draws a flat-shaded solid
picture of each in moments on the CPU, and **Skip** generates nothing. Tick
**Remember My Choice** to use the same answer after every later import without being asked. Change
the answer later in Preferences, **Previews After an Import**. A
solid picture counts as a stand-in: the designs that only have one are offered again for
full rendering at the next start, from the library menu's regenerate entries, or one at a
time from a design's context menu.

**Quick (Ray-Traced)** is another import stand-in: eight rays at fixed places in every pixel with Fire.
Its draft cache identity differs from a full preview, so a quick draft remains eligible
for full regeneration. In **Library Preview Images**, **Renderer** (announced as Preview Renderer) independently selects
Path-Traced (the unchanged default) or Ray-Traced for the library's preview images, and
**Backdrop** (announced as Preview Backdrop) the tray they are drawn on: **Gray** by default, so a colorless stone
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
the editor and in exports, and the detail view's picture shows the same stone. A design
without a material or a size in its file, including every design built from the angle
table, keeps the choice above at the default 7 mm.

### The Cutting Instructions Place

The **Cutting Instructions** place (Ctrl+2) lists the selected design's steps as
cards, one per tier in cutting order: the step number, the facet name, its angle, its
index positions, and the note. Press the note, or **Open in Design** where a step
has none, to open the step's tier in the Design place. For a saved library design
the same press opens the design first (you are asked what to do with unsaved
changes) and shows its tiers. A concave tier takes two lines, the facet and the tool line under it. From
1000 px wide a side panel shows the selected step with its index wheel. When the editor
holds a design, the cards follow that design.

![The Cutting Instructions place: the design header above the step cards.](../../../../assets/cutting_instructions.png)

Every angle is a plain positive number; the side of the girdle comes from the
block the row belongs to, which the **Pavilion** and **Crown** pills below filter
on. The facet column shows the standard code (`P1`, `G1`, `C1`, `T`). A design
whose steps carry labels such as `1`, `2`, `A` or `B` shows the code with the
original label beside it in small type, for example `P2` with "was 3", so a
printed sheet that says 3 can still be matched to the row.

- The three pills above the table choose what it shows: **All Steps (‹N›)**,
  **Pavilion** (the steps below the girdle) or **Crown** (the steps above it).
  Each pill carries its own row count.
- **Copy as Text** copies the whole list to the clipboard, ready to paste
  into a document; **Print / PDF...** prints it and **Start Cut Mode** opens Cut Mode
  (Chapter 20). A filter box narrows the cards.
- From the keyboard, Tab into the table, then Up and Down move from row to row
  (skipping the rows the pills hide), Home and End jump to the first and last
  row, and Enter or Space copies the row you are on. Tab goes on to **Open in
  Design** of that row.
- The **?** at the top right opens this section.

If a design has no recorded cutting instructions, the place says so.

## The Picture of the Stone

Click **Design** in the places segment at the right end of the design header
(Design, Cutting Instructions, Files & Downloads), or press Ctrl+1. The place has one
picture of the stone and one side panel (Chapter 33). The picture shows the design open in
the editor; with no design open it shows the design selected in the library, and with
neither, the start cards (Chapter 1). While a library design is on the picture
instead of the editor's own, the picture works as described here, but its tier table is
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
  the **Show** group lists the overlays the Solid view has (Tint preform faces, Snap, Crystal Axis,
  Surface Finish, Slice and Pick Meet; in a narrow view a **Show** menu button holds
  them). In a traced picture without the Solid layer, Snap, Slice and Pick Meet are
  not listed and the drag handles and the Cut To slider are not drawn, so the picture
  stays clean; a cut that is active shows its Live Cut badge beside Show. The **Previewing** badge and the
  **Color Data Updated** badge sit as chips under the switch.
- **Top right:** one toolbar, **View** (a menu with the eight camera poses **Reset
  Camera**, **Front**, **Top**, **Bottom**, **Left**, **Right**, **Fit** and **Turn
  90°** when the picture is under about 1040 px wide, eight buttons above that),
  **Tilt Chart** (Advanced interface), **Diagnostics** (shown while the
  Path-Traced view is on), the accent **Export** button, a menu with **Picture...**,
  **Tilt Video...**, **Cutting Sheet (PDF)...** and **Render Jobs...**, and the **?**
  button. The lighting is not on the picture; it is the **Lighting** tab of the side
  panel.
- **Left:** the figures card of the picture. While the picture shows the design open in
  the editor it is that design's own card (Chapter 32). When
  its stone has a crystal axis, the card **CRYSTAL AXIS** stands under it, with **Axis**
  and **Doubling**; a view too low for both shows only the figures card. For
  a design of the library its title is **FACE-UP** while the camera looks straight down
  onto the table and **THIS VIEW** while it is tilted, and the line under the title says
  what the figures are scored under, such as *Under Light Tent, head shadow 16°*. Its rows are Brilliance, Fire, Scintillation, Windowing, Extinction
  and **Contrast**, with a bar for each, then Axis and Doubling when set. The Advanced
  interface adds the block **Where the light goes** with **Brilliance by distance**,
  and below it the **Zones (ASET-style)** block: a stacked bar and a legend of four
  cells, Red, Green, Blue and Dark, with a bare number each and the note "% of the
  face" beside the block's title, then the line "Dark = Leak 9 % + Lost 12 %" that
  splits the Dark share. When the card shows a design of the library in a material other
  than its own, the line under the title ends with *, shown as* and the material's name.
  Under a lighting that gives white paper no light, one sentence, "No light in this view
  to measure.", takes the place of the figures. If the figures cannot be computed, one
  sentence in the same place says so. The **?** button in the header opens
  the short version of Chapter 32 as a popover beside the card, with a
  picture of the zones and an **Open in the Manual** link. Click the card to copy the
  figures (announced as "Copy the Figures"); the chevron in its header folds it to one line such as
  *Bril 56 · Wind 12 · Ext 32*. It folds by itself in a narrow view, and the choice is
  remembered. In a view too low for the open card its header stays in place and the rest
  scrolls with the mouse wheel. A flagged value carries an amber dot and is announced as outside the
  usual range. In the Advanced interface a second
  card, **CENTER**, stands under it with its own line "Table up under the grading
  tray": **Reflection** (the share of the center that mirrors the viewer; amber when
  high), **Static** (the share that looks the same in every pose of a small rock) and
  **Light mix** (0 to 100, how many directions the center returns light from). They are
  rated on request, never per frame, table up and rocked under the Grading tray,
  whatever the picture's light: press **Look at This Design** in the Optical Diagnostics
  panel (Chapter 9) or in the Paths view (Chapter 31). The card shows only while the
  figures card describes the very stone that was looked at, so a look at another design
  in the Paths view shows no CENTER card here. A change to the design takes it away
  until the next look.
- **Bottom right:** in a traced view, the *status pill*: a pause or resume button
  and the state ("Live" or "Paused"), the stage, "96 / 256 samples" and the time left. It turns
  amber when the render is paused or held back by an export, a batch, or a long action:
  Optimize, Deep Solve and the Angle Sweep hold the render while they run and the pill
  reads "Paused while Optimize runs", "Paused while Deep Solve runs" or "Paused while
  the Angle Sweep runs" (the button is then disabled and says why). A muted note
  chip beside it carries the render's notes, and a thin line along the bottom edge
  grows from the left as the samples come in.
- **Bottom left:** a *mouse button* that opens the gestures card (below). It opens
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
| Click the figures card | Copy the Figures to the clipboard: what they were scored under, the measured figures and the light |
| Mouse button, bottom left | Show or hide this list of gestures in the view |

(Shift + left-drag exists because some laptop trackpads cannot produce a
genuine right-drag gesture.)

**The controls:**

- *View switch* — Solid, Path-Traced, Ray-Traced or Diagram (Chapter 13 describes
  the Solid view and the Diagram). Ray-Traced carries an
  **Approximate** chip, and its tooltip holds the note that it is an approximation.
  Ray-Traced is deterministic,
  uses the **Render** tab's Smoothing and Fire settings (Advanced interface) and finishes without denoising.
  It approximates tint and frost and omits polarization, doubling, haze
  and edge rounding; it renders color zones. Its metrics and optical overlay
  are hidden; metrics and tilt curves themselves keep their own calculation.

- *Material and the Previewing badge* — the material belongs to the design; you see and
  change it in the **Stone** tab of the side panel (Chapters 6 and 33). While you look at the stone in another material, an
  amber badge, **Previewing ‹material›: not the design's material**, shows under the
  view switch and carries a **Back to Design** button. The badge also shows in the
  Design Settings material row, and in the Export and Tilt Video dialogs, so you
  always know which material a picture or a file will use. Nothing starts a
  preview by itself. A change of the design's material ends a preview, and a toast
  says "The view follows the design's material again."
- *Side panel* — one panel with four tabs, **Tiers**, **Stone**, **Lighting** and
  **Render** (Chapter 33). It sits beside the picture; the fold button at the top right of
  its header puts it on a rail of four buttons (tiers, stone, lighting, render), so the
  picture takes the room, and a press on a rail button unfolds the panel on that tab.
  **Ctrl+E** folds and unfolds it.
- **Lighting** — the **Lighting** tab of the side panel holds the lighting: the rig
  card and its gallery, the main light, the surroundings, the saved lightings and **Use
  This Lighting for This Design**. Nothing about lighting sits on the picture; in a
  traced view you move the light by right-dragging in it. The
  thirteen *lighting rigs* are in the Lighting tab's gallery. They are listed
  here in two families:
  - *Lit models* — what a stone looks like in a real scene. They darken the facets
    that would reflect your own head, the way a face-up stone really shows a dark table
    (the Head Shadow slider below sets how much), and their brilliance, windowing and
    extinction figures count every direction that is really lit, not only the brightest
    lamp:
    - **Light Tent + Black Cards** — the default. A jewelry light tent: gray walls,
      one broad overhead softbox, three black cards for facet contrast and a small hard
      spark light for scintillation. The softbox follows the light azimuth/elevation
      controls; the cards sit 90°, 180° and 270° around from it.
    - **Grading Tray (D65 Hemisphere + Head Shadow)** — an evenly lit half sky on
      your side of the stone. The built-in view uses white paper. With As Lit, the
      ground behind the stone is black. The light and the tray stay with you: turning
      the view turns the stone in front of them, as when you rock a stone in your
      hand. The tilt curves rate exactly this. It is the classic light-return model
      for comparing patterns, and the light the Optimize and Retarget searches score
      under. It is flat by design, so a tilt video under it shows no sparkle.
    - **White Tray (Lit from Below)** — a bright, perfectly even white surround (the
      walls are the same brightness from the girdle to the zenith) over a bright
      ground, no cards and no spark: a stone on a white grading tray.
    - **Jewelry Shop (Diffuse + Spots)** — a bright diffuse ceiling (walls about
      three times the tent's), the broad key, and small pinpoint spots, the light of a
      shop window or an office.
    - **Window Daylight** — a dim room lit by one broad window: a single soft key
      light with a low cone and no cards or spark. The built-in view **Window daylight**
      (Views list) selects this light and puts it at 30° elevation, as a real window
      sits; with the default light elevation it would shine from high overhead instead.
    - **Daylight Sky (No Sun)** — a clear sky only, brighter towards the horizon, with a
      soft glow around the light direction and dark ground. There is no sun disc in
      it.
    - **Daylight Sky + Direct Sun** — the same sky plus a real sun, a hard-edged disc
      0.27° across. At the default light height it supplies about 82 % of the light,
      the rest is sky. A facet flashes, with fire, whenever it catches the sun; the
      sun follows the light azimuth/elevation controls and goes out when the light is
      below the horizon.
    - **Contrast View (ASET-Style)** — a contrast view in the style of an ASET scope.
      Each zone's elevation is measured above the plane across your line of sight. The
      zones stay with you as you turn the stone. The sky is colored by that elevation:
      **green** from 0° (the horizon) to 45°, **red** from 45° to 75° and **blue**
      from 75° to 90° (the center, where your head is). With As Lit, everything below
      the horizon is **black**. A White, Gray or Black backdrop puts its lit tray
      behind the stone instead.
      There is no white balance and no head shadow, so you can see where in the stone
      the light returns from. It is a diagnostic view, not a photograph, and its figures
      are scored as the Grading tray. The figures card's **Zones (ASET-style)** count
      these same zones, as shares of the face (Chapter 32).
  - **Studio** (the analytic studio rig): **D65 Daylight (6500 K)**, **Incandescent
    (3200 K)**, **Incandescent A (2856 K)**, **Gem Studio Ring Lights** and **Dramatic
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
  models and the Studio rigs. It does not apply while an HDR map is loaded,
  which replaces the exposure and light-position controls (the map brings its own
  brightness and is not metered). A stored value outside 0.2× to 5× is pulled back into
  that range when the settings are read. Exports, render jobs and remote renders use the
  metered exposure too, so they look like the picture.
- *Main light* (Lighting tab, MAIN LIGHT, above Exposure) — where the main light
  shines from, as two angles, drawn as a *dome seen from above* with rings at 30° and
  60° and 0° marked. Drag the dot, or focus the dome and use the arrow keys (left and
  right turn the azimuth by 5°, up and down change the elevation by 2°; hold Shift for
  finer steps). Beside it two typed fields (announced as Light Azimuth in Degrees and Light
  Elevation in Degrees) apply on Enter or when you leave them. The *light azimuth* is the
  angle around the stone, 0° to 360° (default 48°). The *light elevation* is the height
  above the stone, about 8.6° (low and raking) to about 88.8° (nearly straight overhead)
  (default 72°). You can also move the light in the picture itself: right-drag, or Shift + left-drag,
  changes both angles at once (the table above). With an HDR map loaded the same drag
  turns the map instead. The direction moves the light tent's
  overhead softbox (the black cards turn with it), the sun of **Daylight Sky + Direct
  Sun**, the glow of **Daylight Sky (No Sun)**, the window of **Window Daylight** and
  the key softbox of the Studio rigs. The **Grading tray** does not depend on it: the
  whole hemisphere is lit evenly, so the light direction changes nothing there. An HDR
  map ignores it too: while a map is loaded the dome becomes the map's rotation dial
  (**Map Rotation**, Chapter 33).
- *Views* (Lighting tab, SAVED LIGHTINGS) — one-click saved looks.
  A view is a complete look: it stores the lighting rig *and* the light
  direction (azimuth and elevation), the exposure, the surface glare, the backdrop,
  the head shadow and the HDR map if one is loaded; for some views also
  the camera pose and zoom. Click a name to apply the view. Applying it
  sets every one of those values, so a view saved without an HDR map also takes a
  loaded map away and returns to its lighting rig; applying one that stores
  no camera pose leaves the camera alone, its turn around the stone and its zoom
  alike. A camera pose includes where the stone sits in the picture; a saved view
  without a position centers the stone. The built-in **Grading tray** sets its pose and fits the stone in the picture. Eight views come
  with the app and cannot be renamed or deleted:

  | View | Lighting rig | Light azimuth / elevation | Exposure | Backdrop | Stone Shadow | Camera |
  |---|---|---|---|---|---|---|
  | Studio Softbox | Gem Studio Ring Lights | 48° / 54° | 1× | Gray | on | not set |
  | Daylight Bright | D65 Daylight (6500 K) | 30° / 65° | 1.3× | White | on | not set |
  | Dramatic Spotlight | Dramatic Dark Spotlight | 300° / 25° | 0.7× | Black | off | not set |
  | Light Tent | Light Tent + Black Cards | 48° / 72° | 1× | White | on | not set |
  | Grading tray | Grading Tray (D65 Hemisphere + Head Shadow) | 48° / 72° | 1× | White | off | azimuth 0°, elevation 90° (looking straight down), fitted to the stone |
  | Daylight Sun | Daylight Sky + Direct Sun | 30° / 55° | 1.5× | White | on | not set |
  | Window daylight | Window Daylight | 40° / 30° | 1.2× | White | on | not set |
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
  paper; it shows best from a low angle. On black velvet nothing of it shows, so
  **Dramatic Spotlight** switches it off. The **Grading tray** view has it off too:
  under the Grading tray it is not available. **Presentation** is on black velvet as
  well, but its stone stands on the tray, so it is on there. Only **Presentation**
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
  the name of the rig and the date (for example *Light Tent + Black Cards –
  2026-10-12*, with a number behind it if the name is taken), so a saved lighting
  never shares a name with a rig; press Enter to keep it or type your own. If a saved lighting of that name exists, the
  program asks before it replaces the look. The replaced lighting keeps its place in the
  export list. Your own views are added to the same list, after
  the built-in ones, and can be renamed and deleted (the **...** menu of each chip, announced as Saved Lighting Options, holds
  Rename, Usable for Export and Delete). The **Usable for Export** entry is the *usable
  for* mark: switch it on and the view is offered in the export dialog's list of lightings, so one export can
  render the stone under several of them (Chapter 9). New views start with it off.
  With the camera pose the view also keeps the Stone Pose (below).
- **Backdrop** (Lighting tab, SURROUNDINGS, a segment with color dots) — the surface the stone
  lies on: a matte tray under the stone, lit by the lighting rig and extending to the
  horizon. It is seen around the stone and through the stone's windows alike, so what
  shows behind a window is what is really there. Four choices: **White** (the default;
  white paper, 90 % reflectance), **Gray** (an 18 % gray card, the photographic
  standard), **Black** (black velvet, 2 %) and **As Lit** (the lighting's own ground;
  with As Lit, the Grading tray has no light from behind the stone, so windows look
  black, which is the ISO convention for light return). The tray is lit, not a light
  source: its brightness follows the lighting rig, the light direction (for the rigs
  that have one) and the exposure. Under a studio light, in a view from the side the
  horizon is where it physically is, sky above and tray below with a soft band between.
  Under the Grading tray the tray stays behind the stone in every view, and so it does
  in the Contrast view. Three built-in looks bring their own tray: **Studio Softbox**
  sets Gray, and **Dramatic Spotlight** and **Presentation** set Black (you can still pick another pill after
  applying them). An HDR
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
  the Grading tray or "Contrast View (ASET-Style)", and a reason chip on the row (for
  example "not with HDR" or "not with this light") explains why.
  Under the Grading tray and in the Contrast view your choice is kept and applies again under a studio light.
  The tray touches the culet.
  Live viewing computes a Preview map in the background. A camera orbit reuses it;
  a change to the light rebuilds it. Exports, jobs, final images and batches compute a
  Final map before tracing. The setting belongs to saved lighting and this design's
  lighting. Tilt views do not show the stone shadow; a tilt video draws it only when its own
  **Stone Shadow** switch is on (Chapter 14). Metrics and library preview images omit it.
- **Tray Reflection** (Lighting tab, SURROUNDINGS, under Stone Shadow) — a
  0–100 % slider in steps of 1, "Off" at 0 (the default). It turns the tray under the stone into a
  glossy surface; the value is how much light the surface reflects when seen straight on. About
  4 % looks like black acrylic or glass (with the Black backdrop, the classic jewelry-photo look),
  100 % is a mirror, and glancing views reflect more. The stone appears mirrored in it and light
  reaches the pavilion from below; what the surface does not reflect is the ordinary tray,
  including the Stone Shadow when that is on. It needs a studio light with a backdrop, so the
  row dims with an HDR map, As Lit, the Grading tray or "Contrast View (ASET-Style)"; while
  it is dimmed the row shows its name and the reason chip instead of a slider, as the Stone
  Shadow row does.
  Under the Grading tray and in the Contrast view your choice is kept and applies again under a studio light.
  The setting belongs to saved lighting and this design's lighting. Tilt views do not show it ("Tilt views do not show the tray
  reflection."); a tilt video draws it only when its own **Tray Reflection** switch is on
  (Chapter 14). Metrics and library preview images omit it. With the Spectral GPU
  renderer, a graphics card that cannot run it leaves the render to the processor.
- *Stone Pose* (Lighting tab, SURROUNDINGS, under Tray Reflection) — stands the stone on the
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
  camera stands, taking the camera's height into account (a camera 15° above the tray gives a
  tilt of 75°; a camera below the horizon never lays the stone on its table), and keeps Spin.
  **Product Shot** does that and frames the picture for a product photo: it sets the camera
  pitch to 15° with no roll (the yaw stays), faces the stone to the camera, sets the distance
  to fit twice the stone's radius so the mirror image has room, and moves the stone in the
  picture so the point where it touches the tray sits at the middle (the stone above, its
  reflection below). The lighting is not touched; with the Tray Reflection at 0 a message says
  "Product Shot set the pose and the camera. Turn on the Tray Reflection for the mirror
  image.", and where the Tray Reflection cannot work (an HDR map, As Lit, the Grading tray,
  "Contrast View (ASET-Style)") it says "Product Shot set the pose and the camera. The Tray Reflection needs
  a studio light with a backdrop." **Reset**, in the group's title row, stands the stone as
  designed.

  The pose belongs to the world, not to the camera: the stone is turned about the middle of the
  stone (the point the camera orbits), and the lights, the HDR map, the tray and the camera stay
  where they were, so orbiting afterwards looks at the posed stone from other sides. The stone
  rests on the tray at its lowest point, so the tray drops as the stone tilts; the Stone Shadow
  and the Tray Reflection follow the posed stone.
  Under the Grading tray and in the Contrast view the tray stays with you like the light, so the pose turns the stone in front of both and there is no shadow or reflection to follow.
  The crystal axis, the color zones, the
  inclusions and the polishing scratches turn with the stone. A pose is a picture setting: it
  changes nothing about the design.

  While the stone is posed, a chip over the picture reads "Stone Pose · tilted 70°"
  (with the current tilt; "Stone Pose · rotated" for a stone that is only turned or spun). It
  is a button: its note says "Stand the stone as designed", and a
  click resets the pose. You can also turn the stone freely in the picture itself, in
  every view mode except the Diagram, with *Alt + drag* or *Ctrl + Shift + drag*. In the Solid view the drag has to start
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
  section; the stone's pose stays as designed), the metrics and figures (the figures card, the
  tilt curves), the cutting sheet and the library's preview images. **Optical Diagnostics** is
  off while the stone is posed and says "Not with a Stone Pose", because the
  overlay describes the stone as designed. An export or a queued job draws the pose too, also
  when it is started from the Export menu of the picture (Chapter 9).

  The pose is remembered with the other settings. A saved lighting that was saved with
  **Include the camera pose** keeps the stone pose with the camera. Applying a lighting with a
  camera pose that holds no stone pose (such as the built-in Grading tray) stands the stone as
  designed, so the picture matches the figures it is there to
  judge; applying a lighting without a camera pose leaves the current pose alone. A design's own
  lighting (**Use This Lighting for This Design**) never carries a pose. **Reset This Tab**
  at the bottom of the Lighting tab resets the pose as well; **Reset Camera** keeps it.
- **Surface Glare** (Lighting tab, the Viewer card; Advanced interface) — a 0–100 % slider in steps of 5
  (default 100 %). It scales the white mirror image of the light that a polished
  surface reflects, which is what a cross-polarized photograph removes: at 0 % the
  bright reflection of the light on the table disappears and the inner facets stay
  visible, while the light that entered the stone is untouched. It applies to the
  built-in lighting rigs (Studio and the lit models), not to an HDR
  map (the slider grays out while one is loaded), and it follows into the live view,
  remote and hybrid rendering and every export. The brilliance, windowing and
  extinction numbers, tilt curves and library preview images never use it, and the Solid
  view is unaffected. "Reset to 100 %" restores the default.
- **Head Shadow** (Lighting tab, the Viewer card; Advanced interface) — a 0–30° slider (default 16°,
  0 = Off). On the lit models it is how much of the sky your own head hides: the
  dark table reflections a face-up stone shows. 16° is a head about 30 cm away. The
  slider also changes the brilliance, windowing and extinction figures under those
  presets, so a wider head shadow lowers the face-up brilliance.
  The Studio rigs (D65 Daylight, Incandescent, Incandescent A, Ring Lights, Dark
  Spotlight) ignore it, and so does an HDR map (the slider grays out
  while one is loaded; with a studio rig it grays out too and says "(not used by studio rigs)"). It follows into the live view, remote and hybrid rendering
  and every export; "Reset to 16°" restores the default.
- **Tilt Chart** and **Diagnostics**: the analysis group of the toolbar (the
  texts drop below about 1000 px). **Tilt Chart** opens the **Tilt Performance** dialog
  (Chapter 32); the Simple interface leaves it out (Chapter 17). Diagnostics
  (**Optical Diagnostics** to a screen reader) shows while the Path-Traced view is
  on, in both interfaces.
- **View** — **Reset Camera**, **Front**, **Top**, **Bottom**, **Left**, **Right**,
  **Fit** and **Turn 90°** (buttons on a wide picture, a menu on a narrow one), the pause
  and resume button of the status pill, and the **Export** menu (Chapter 9).
  **New/Edit Material...** is in the **...** menu of the Stone tab.
- A round **?** button opens this part of the manual. Every button on the toolbar
  also has a hover note saying what it does, and you can reach each one with the
  Tab key and press it with Space or Enter.

**A stone that is cut back.** The picture's Cut To slider (Chapter 13) can show the
stone part-way through the cutting. The slider shows while Solid is selected; a traced
picture without Solid follows the cut too and keeps its badge. While it does,
a small amber badge over the picture says so and names the step, and its **Show
Finished** button puts the slider back to the finished stone. The badge appears only
for the design open in the editor: a library design you are browsing is always drawn
whole. Exports, the tilt video and the tilt curves never use the part-cut stone; they
always draw the finished gem (Chapter 9).

The material lists (the Stone tab's Material and Preview As combos, the New Design
dialog and the others) all show the same materials (the built-in ones,
including the zoned Ametrine, and the custom materials you create yourself) in one
alphabetical list; a custom material is sorted in by its name, not placed after the
built-in ones (see Appendix C's materials table for the built-in list and their optical
values). The Design Settings material combo also starts with "(none)", ends with
"Custom RI...", and lists a custom material whose name equals a built-in one as
"name (custom)". Saved settings remember the
material by name, so the ordering never affects what is restored.

**Optical performance readout:** the on-screen metrics are Brilliance
(the light that comes back through the stone to your eye, against white paper), Fire
(percentage of the light on the face that comes back able to show a spectral color),
Scintillation (percentage), Windowing (percentage of the face that is see-through,
amber above 10 %), Extinction (percentage of the face that reads dark and is not a
window, amber above 9 %), and Contrast (0 to 100: how strongly neighboring spots
differ in lightness). The Advanced interface adds the block Where the light goes and
the Zones (ASET-style) shares. Chapter 32 defines each one.
These figures describe a clear stone. Every facet counts as polished, except the ones you frosted (Chapter 4, "Frosting a Tier") and a Frosted Girdle, which scatter light here as in the picture. When the stone has inclusions, a surface finish or play-of-color, the tooltip adds "Figures ignore ..." (Chapters 26 to 28).
On the 16-thread Linux reference system, a full four-axis Tilt Chart sweep
of 721 views took about 29.5 seconds.

**How steady is Brilliance?** Under **Grading Tray (D65 Hemisphere + Head Shadow)**
lighting with a 16° head shadow, shifting the 48 × 48 grid by half a cell changed
face-up Brilliance by at most 3.0 percentage points in at least 95% of the 3,076
library designs with paired readings. Of the 3,303 designs considered, 227 had no
paired reading and were excluded.

How the figures are measured: Chapter 32.

The side panel with the Stone, Lighting and Render tabs: Chapter 33.

How to read the tilt chart: Chapter 32, "Reading the Tilt Chart".

## Next Steps

Continue to Chapter 3 to load a design into the editor, or Chapter 9 to
export a still image of what you're viewing here.
