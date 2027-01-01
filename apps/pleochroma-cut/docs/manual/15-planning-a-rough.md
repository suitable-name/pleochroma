# 15. Planning a Rough

## What You Will Do

This chapter covers the **Rough Planner**: a separate window in which you
model a piece of rough (a block, a cylinder or a water-worn pebble, with flat
cuts taken off it, or a 3D scan), tell the planner how many stones you are willing
to cut and from which designs, and get the ten heaviest ways to cut it. You will
learn how to build the model in the four steps on the left, how the live weight
check works, and how to import a 3D scan and read its import report. Chapter 24
covers what the planner does when you press **Plan**, how to read its layouts and
what it cannot do; Chapter 37 covers saved plans.

## Opening the Rough Planner

Choose **Library > Plan Rough...** from the menu bar. The planner opens in its
own window, not in a dialog on top of the main window, so you can keep working
in the library, click designs, and move the planner to a second screen.

- Closing the planner window only hides it. Your model, the layouts and the
  selection are kept until you quit the app; choosing **Plan Rough...** again
  brings the window back as you left it. A plan that is running keeps running
  while the window is hidden. Closing the main window closes the planner and
  cancels a running plan. Because that would lose work, closing the library
  window asks first when the planner holds layouts that were never saved or a
  plan is still running: the question names what is at risk ("The Rough Planner
  has 3 unsaved layouts." or "A rough plan is still running."), has no **Save**
  button unless the design in the editor also has unsaved changes, and **Discard**
  closes everything.
- Inputs are not remembered between launches: the planner starts empty every
  time you start the app. Anything you want to keep, you save (see Chapter 37).
- The planner only works with your own local library. If a remote library is
  selected, the planner shows "Switch to the local library to plan a rough." in
  red, and **Plan** refuses with the same message (Chapter 1 covers switching
  libraries, Chapter 10 the remote ones).
- The help icon at the right of the planner's header opens this chapter.

## The Window at a Glance

The window has a header and three columns. It opens at 1280 x 820 (smaller on
a screen that cannot hold that) and cannot be made smaller than 1040 x 560.

![The Rough Planner with a rough block and five cuts, before planning.](../../../../assets/rough_planner.png)

- **Header.** The window's icon and "Rough Planner", with a subtitle that sums up
  the rough (*Tourmaline block · 30 × 60 × 20 mm · 94.40 ct · 4 shape cuts*). At
  the right are **New Rough**, the undo and redo icons and the help icon.
- **Left column.** The rough and the plan, as four steps (**Rough**, **Crystal
  Axis**, **Shape Cuts**, **Plan Settings**) with the **Plan** block pinned at
  the bottom. See "The Four Steps" and "The Plan Block" below.
- **Center.** The 3D view, with a **Rough | Layout** switch at the top left, the
  view buttons at the top right and a bar along the bottom. See Chapter 24, "The 3D View".
- **Right column.** Two tabs, **Layouts** and **Saved Plans**. The Layouts tab holds
  the ranked list of layouts and the footer with **Show in Library** and the save
  button; the Saved Plans tab holds your saved plans. See Chapter 24, "Reading the Results",
  and Chapter 37. The two questions the planner can ask you (the name row when
  you save, and "Replace ... Unsaved Layouts?" when you plan again, see Chapter 24, "Planning") open
  inside the Layouts tab.

In a window narrower than 1180 pixels the left and right columns get narrower, the
design legend in the view's bottom bar is hidden (the selected layout's detail
already names its designs), and the layer toggles in that bar become icons. The
texts are shortened with an ellipsis rather than running out of a column.

Everything can be reached from the keyboard: Tab moves between the buttons, the
choices, the fields, the step headers, the layout rows and their stars, and Space
or Enter presses the one that has the focus (it gets a bright outline). Each control
has a name for screen readers. The shortcuts are listed at the end of the chapter.

## The Four Steps

The left column is a list of four steps, each a card with a header: a number
circle, the step's title (with "optional" for **Crystal Axis** and **Shape Cuts**), a
one-line summary while the step is closed, and a chevron. Only one step is open at a
time (an accordion): click a header to open that step, which folds the one that was
open; click the open step's header to fold it away. The column scrolls above the
**Plan** block, and the step you open scrolls into view.

- **The done check.** The number circle turns into a green check when the step is
  complete: **Rough** when the model is valid, **Crystal Axis** when the axis is
  **Known** or when the material has no axis to set, **Shape Cuts** when every cut
  row is valid. **Plan Settings** is always complete (every field has a default), so it
  always shows the check.
- **The summary.** A closed step says what it holds, for example "Block 30 × 60 × 20
  mm · Tourmaline · 94.40 ct" for **Rough**, "4 cuts" for **Shape
  Cuts** or *Up to 2 designs · current filter, 321 designs* for **Plan Settings**.
  On a 3D scan **Shape Cuts** reads "Face cuts only on a scan".
- **An error in a closed step.** A step whose model has an error shows a red dot
  and the error line as its summary, so a problem is never hidden behind a folded
  step. The error texts are the ones this chapter quotes (for example "Dimensions must
  not exceed 2000 mm.").

**Crystal Axis** is listed only for a material that has a crystal axis.

## The Plan Block

The block pinned at the bottom of the left column holds the **Plan** button and
shows the state of the plan:

- **Idle.** **Plan**, or **Plan Again** once there are layouts, with "Ctrl+Enter"
  beside it.
- **Running.** The block shows the stage line (see Chapter 24, "The First Run: Measuring the
  Designs", for its texts), **Cancel**, and a progress bar. A line under the bar
  reads like "6 layouts so far · best 29.43 ct" once the cut orders have been
  tried; until then it stays empty. Layouts appear in the list when the plan has
  finished, not one by one. On a plan with a time limit the stage line also shows
  the time left.
- **Blocked.** The button is grayed out and the reason sits under it: no
  material with a specific gravity, a scan that is still being read ("waits for
  the scan"), a remote library ("Switch to the local library to plan a
  rough.").

## Modeling the Rough

### The Starting Shape

Step 1, **Rough**, starts with four icon tiles, **Block**, **Cylinder**, **Pebble**
and **3D Scan**; the first three are described here, the scan under "Non-Convex
Roughs". The step goes on with the size fields, **Material**, **Carat** with **Fit
to Weight**, the weight check chip and the **Inclusions** row.

- **Block** and **Pebble** take **Rough X**, **Rough Y** and **Rough Z** fields with the unit (mm)
  written inside them: the three sides of the box the rough fits in. A pebble is
  the ellipsoid inscribed in that box, so it is smaller than a block of the same
  size (an ellipsoid fills about half of its box).
- **Cylinder** takes **Diameter** and **Length** fields (mm), and an **Axis**
  choice, **X**, **Y** or **Z** (**Y** by default): the direction the cylinder
  runs along.
- **3D Scan** imports a Wavefront `.obj`, an `.stl` or a `.ply` file as the
  rough, a closed non-convex mesh included. Picking the tile opens the file picker;
  see "Non-Convex Roughs" below.

Type a number such as `12.0`; a decimal comma also works. Each size must be
greater than 0 and no more than 2000 mm ("Dimensions must not exceed 2000
mm."). A size field that is still empty is not an error: the planner simply
shows nothing until the rough has a size, and **Plan** answers "Enter the rough
size in mm." A field is applied when you press Enter or leave it.

The +Y axis points up in the view, and the three axes are the rough's own: the
cut plan and the stone sizes are reported in this X, Y and Z.

Switching between the shapes keeps the size as far as the shapes allow. Block
and Pebble share their box. A cylinder becomes the box that surrounds it. A box
becomes an upright cylinder whose diameter is the smaller of X and Z and whose
length is Y. Cuts are kept when you switch; see below for what happens to edge
and corner cuts on a round shape.

### Non-Convex Roughs

A scanned or modeled rough that has a notch, a hollow or a re-entrant side can be
imported with the **3D Scan** tile. Pick a Wavefront `.obj`, an `.stl` (ASCII or
binary) or a `.ply` (ASCII or binary) file. The numbers in the file are read in
the unit set in **File units** in the scan card (**mm** by default, or **cm**, **m**,
**inch** or **µm**) and scaled to millimeters, and **Fit to Weight** rescales the
whole mesh like any other rough. The unit can be changed after the import: the
planner then reads the same file again in the new unit (see "The Scan Card"). The
unit you chose is kept until you close the program. An STL file is a list of separate triangles, which the planner
joins into one surface; a PLY file's normals, colors and other data are ignored
(only the positions and the faces are used). Faces with more than three corners
are split into triangles as in an OBJ file. The format is taken from the file
itself where it can be (a PLY file starts with `ply`, a binary STL has the size
its triangle count gives) and otherwise from the extension.

The file is read in the background, so the window stays usable while a large scan
loads. The scan card shows "Reading the mesh file..." with a progress bar once the
triangles can be counted (or "Scaling the mesh..." for **Fit to Weight** on a mesh),
the view says "Reading the scan...", and until the file is done the shape tiles,
**Fit to Weight** and **Plan** wait ("waits for the scan"). **New Rough** or opening a saved plan
drops a mesh that is still loading. A file larger than 64 MB (64 × 1024 × 1024 bytes)
is refused before any of it is read: "the file is 120.5 MB, and the planner reads mesh files up to 64 MB".
A file that is cut short names what is missing (for example that it ends inside the
`face` element of a PLY file, or that a binary STL's header promises more triangles
than the file holds), and an ASCII STL facet that is not a triangle is refused.
A failed import shows its reason in the red error line and in a block of its own above
the scan card, and leaves your earlier rough as it was. **Dismiss** or the next change
of the rough takes the block away. The import report of the scan you had stays.
**Fit to Weight** does the same when it cannot scale the mesh ("Fit to
weight failed: ...", or "The model changed while it was being scaled" if you
edited the rough meanwhile): the model stays as it was and **Plan** stays
available. The red line clears when you next change the rough, its material or
the weighed carat, and when you press **Plan**. The other plan-form fields (the
kerf, the allowance, the skin, the minimum width, the design limit and the
stone limit) do not clear it.

A mesh whose size is not believable in the chosen unit is refused as well: more
than 2000 mm across, or less than 1 mm across. The message names the unit that
would bring the file into range and how large the rough would then be: "The file's
largest side is 0.034 units; read as meters that is 34 mm. Choose m in File units on
the scan card, and the file is read again." The planner never applies the suggestion
by itself: choose the unit in **File units**, and the file is read again. One mistake
cannot be caught:
a file in centimeters whose rough still comes out between 1 mm and 2000 mm when read
as millimeters (a 5 cm stone read as 5 mm) is accepted, ten times too small. Check
the size shown in the scan card, and let the weight check (below) be the backstop.

If the file is a *closed mesh* (a solid surface with no holes), the planner uses
the mesh itself, not just its convex outline:

- **Notches and hollows are respected.** No planned stone extends into material that
  is not there. A stone must lie inside the mesh with the skin and allowance as
  clearance, and the sawn pieces of a several-stone layout are checked against the
  mesh as well. The planner works from the rough's convex outline and then rejects
  or shrinks whatever would reach into air, so near a notch it can be a little more
  cautious than the best possible layout.
- **The mesh volume is the rough's volume.** The model readout, the weight check,
  **Fit to Weight**, the yield and every fill percentage use the volume of the
  material, not of the convex outline around it. A face, edge or corner cut that
  you add takes the volume of the mesh inside it.
- **The 3D view draws the mesh.** It has an edge line wherever the surface bends by
  more than 30 degrees and around each cut face. Cut faces can still be clicked.
- **Cuts and undo work as for any rough.** The cuts are flat planes over the
  mesh's bounding box, so a cut can run through a notch.
- **Saved plans keep the mesh.** A saved plan holds the scan with its repairs and its
  inclusions, so it opens without the file.

A face that names a vertex the file does not have fails the import with a message
naming the line.

A closed mesh needs every edge to be shared by exactly two triangles that run
along it in opposite directions, with its faces consistently wound. A *hollow
rough* is written as an outer surface plus one more closed surface for each
cavity; the planner works out which surface is which from how they nest (a surface
inside one other is a cavity), so a cavity can be wound either way round and its
volume is still taken out of the rough.

**Small defects are repaired.** A scan that is almost closed is not thrown away.
When the mesh is open or its faces are not consistently wound, the import tries
three repairs, the gentlest first, and says what it did in a *Repaired* finding of
the import report ("The mesh was repaired: ..."; see "The Import Report"):

- *Gaps a hair wide* are closed by joining vertices that are a little further apart
  than the usual join allows, up to 0.001 % of the rough's size; the note gives
  how many vertices were joined and the distance.
- *Faces that run the wrong way* round their neighbors are turned back; the note
  says how many. A surface that cannot be wound consistently at all (a
  twisted band) is left as it is.
- *Small holes* are filled: a hole whose rim is at most 5 % of the diagonal of
  the rough's bounding box and has at most 64 edges. A flat hole is filled with
  flat triangles, any other with a fan of triangles about the middle of the hole.
  The note says how many holes were filled and how wide the widest is. A fill
  invents a little material, which is why only small holes are filled; a bigger
  hole stays a hole, and so does a place where two holes meet at one vertex.

A mesh that is already closed and consistently wound is never touched, and a saved
plan stores the repaired mesh, so reopening it gives no note. A repair that does
not leave the mesh closed is dropped, and the mesh is then treated as unusable.

When the file cannot be used as a mesh, the import falls back to the *convex hull
of its vertices* and says why in the import report, where the **Planned on** verdict
reads "its convex outline":

- **No faces:** a file with only `v` lines is a point cloud; its convex hull is the
  rough.
- *Open mesh* (a hole too big to fill, or a gap wider than the repair joins), a
  *non-manifold* edge (more than two faces on one edge), or *inconsistent
  winding* that cannot be repaired: the hull is used.
- **A mesh that crosses itself:** the hull is used, and the note says where, for
  example "the mesh crosses itself in 4 places, the first near x 12.30, y 4.05, z
  7.80 mm" (the finding's **Show** turns the view to that place). The position is in the file's own coordinates, in millimeters after
  the unit you chose. A search stops after 16 places, so a heavily tangled scan is
  reported as "at least 16 places". Surfaces that only touch (two bodies corner to
  corner, a point resting on a face) are not crossing; surfaces that overlap in
  one plane are.
- *A mesh with no volume* (or whose faces have no area): the hull is used; if the
  vertices themselves lie in one plane, the import fails.
- **More than 200,000 triangles:** the mesh is too heavy for the planner and the hull
  is used; a smooth scan, whose outline is too fine to stand in for it, is refused
  instead. The limit counts triangles after polygon faces are split (a quad is
  two triangles); the faces are counted while the file is read, so a scan of
  millions of triangles gives up quickly, and a bad face number later in such a
  file is not checked. Decimate the scan in a mesh tool first.

A mesh that turns out to be convex (a cube, a faceted ball) is simply a convex
rough, with no finding, and plans exactly as the hull would.

Faces may be triangles or polygons (polygons are split into triangles; a polygon that is not convex is split inside its own plane, and if that fails the hull is used) and may
name their vertices as `v`, `v/vt`, `v//vn`, `v/vt/vn`, with positive or negative
indices. Texture coordinates and normals are ignored.

*A smooth scan* is one whose convex outline has more than 400 faces. The planner keeps the scan itself as the rough and uses a slightly
larger, simplified outline only to size its grid; every stone is checked against
the scan, so none leaves real material. After the import the report says how
many faces the outline had (its *Smooth scan* finding). If such a scan is open and cannot be repaired, or has
too many triangles, it is still refused, because nothing safe can stand in for it:
repair or reduce it in a mesh tool first. The weight and the yield use the scan's
own volume, not the outline's.

The grid outline of a smooth scan has at most 64 planes; a mesh whose exact outline
has 400 planes or fewer keeps it exactly. Every candidate stone is still checked
against the scan itself. A plan on a scan uses every core (one job per slab range of
the grid), so the time it takes falls with the number of cores.

A scan is planned on a coarser grid than a solid rough (about an eighth of the table
entries, 11 cells an axis for a cube at 10 stones instead of 16), because every entry
is checked against the scan. In step 4, **Plan Settings**, a rough with a scan or with
inclusions, and any rough while a stone of the selected layout is locked, shows
**Scan Plan Time Limit** (seconds) with the line "Such plans use a coarser grid and
every core.": 120 seconds by default, 0 for no limit, kept between sessions. When the
limit is reached the plan stops and shows the best layouts found so far, and the
Layouts tab shows an amber "Stopped at the time limit" badge beside **Plan Again with
More Time**, which plans again with twice the limit. The new limit is kept once that
plan has started. The search is partial, and
planning again may give different layouts. If it stopped before any layout existed, a
message says so; raise the limit and plan again. A solid or outline rough without
inclusions and without a locked stone has no limit. Without the limit reached, a
scan's plan is the same on any number of cores.

**Self-intersection is detected, not repaired.** Scans often have overlapping
shells or a surface that passes through itself, and such a file can satisfy the
closed-mesh checks yet leave the planner unsure which side of the surface is
material. The import therefore looks for triangles that cross one another (shells
that cross instead of nesting are the same defect) and, when it finds any, falls
back to the convex hull with the finding described above. A convex hull fills every
void of the rough, so a notch or a hollow of the real scan is inside the hull: a layout
planned on the hull is approximate, and you should not rely on material near a notch
until the scan is repaired and imported as a verified mesh. The check treats two surfaces closer than a
billionth of the rough's size as touching, and it does not compare triangles that
share a vertex, so a fold that only shares a corner can slip through. To use the
scan itself, repair it in a mesh tool (remove internal faces, merge shells) at the
place the finding names, and import it again.

### The Scan Card

Once a scan is imported, the **Rough** step shows a *scan card* under the shape
tiles:

- the file name, with the triangles and cavities it holds ("48,212 triangles · 1
  cavity");
- the scan's size, the bounding box in millimeters ("30.1 × 58.7 × 21.4 mm");
- **File units**, the unit the file is read in (**mm**, **cm**, **m**, **inch**
  or **µm**);
- a ⋯ menu with **Replace Scan...** and **Re-read**.

**File units** can be changed after the import. The planner remembers the path of
the file and reads it again in the new unit, so a scan imported in the wrong unit
is put right with one choice and no new file picker. **Replace Scan...** asks for
another file (it is the same as picking the **3D Scan** tile again), and **Re-read** reads
the same file again. While the file is
read the card shows the progress instead, as described above. A scan that came with a
saved plan has no file any more: **Re-read** is off, and **File units** then only sets
the unit of the inclusion files you add.

**Carat** and **Fit to Weight** work as for any rough: they scale the scan, and
the weight check chip compares the scan's own volume with the scale.

### The Import Report

Everything the import learns about the file is listed in the *import report*, a
card under the scan card.

**Planned on** is a badge that says what the planner works with:

- **the scan itself** (green): the closed mesh is used as it is, with repairs where
  they were needed;
- **its convex outline** (amber): the fallback, with the reason in a finding below.
  This is the case for a point cloud, an open or non-manifold mesh, a mesh that
  cannot be wound consistently, a mesh that crosses itself, a mesh with no volume
  and a mesh with too many triangles (see "Non-Convex Roughs").

A file that cannot be used never replaces this report. It is named, with the reason,
in a block above the scan card; **Dismiss** closes it.

Under the badge there is one row for each *finding*, with an icon for its level
(fine, information, repaired or problem):

- *Repaired* — how many vertices were joined and over what distance, how many
  faces were turned, how many holes were filled and how wide the widest was. The
  rough shows in amber in the view.
- *Crosses itself* — in how many places ("at least 16" when the search stopped),
  with the first position in the file's coordinates. The rough shows in red in the
  view.
- *Smooth scan* — the scan itself is kept and every stone is checked against the
  scan; the grid outline has so many planes.
- *Weight* — the model's weight against the scale.
- **Saved with the plan, repaired on import** — shown when a saved plan with such
  a scan is reopened, since the plan stores the repaired mesh and nothing is repaired
  again. A scan you read since the program started keeps its own report, also through
  Undo and Redo.

A finding that has a place on the scan has a **Show** link: it turns the view to
that place and highlights it.
Each scan has its own report; the card shows the one of the rough on screen.

### Scans in the View

The view draws the scan's own triangles, shaded. Two layers help to read the
import report; their toggles are in the bottom bar of the planner's 3D view (see Chapter 24, "The 3D View"):

- **Problems** — on by default when the report has any finding. It colors the
  repaired triangles amber and the places where the scan crosses itself red, and
  puts a marker at each place.
- **Outline** — draws the outline the planner uses, the convex outline or the
  grid outline of a smooth scan, as a cyan ghost around the scan, so a fallback is
  visible and not only mentioned.

The legend in the bar names the three colors ("Repaired", "Crossing", "Outline
used").

**Cuts on a scan.** Only **Face** cuts apply to a scan. The **Edge**
and **Corner** buttons are hidden, not grayed out, and the **Shape Cuts** summary reads "Face cuts only on a
scan". **Align to Face** and **Align to Edge** in the Crystal Axis step pick the
scan's own triangles.

### Inclusions

An inclusion is a flaw inside the rough that you know the place of: a crack, a
feather, a crystal of another mineral. No stone can be cut through it, but it is
still stone that you hold and paid for. The planner takes an inclusion as a *closed
mesh inside the rough*: stones keep clear of it, and the weight and the yield count
it as material. Every rough takes inclusions: a block, a cylinder, a pebble and a rough
imported with **3D Scan**, convex or not.

**Adding one.** The **Inclusions** row at the bottom of the **Rough** step shows how many
inclusions there are and an **Add** button, which opens the inclusion form. Its
**Margin** field sets the margin (below).

- **On a block, a cylinder or a pebble.** The form has a **Kind**: **Mesh File**, your own
  closed 3D model of the inclusion, or a **Sphere**, an **Ellipsoid** or a **Box** that
  you describe by its size (a diameter, axis or edge lengths in mm). The **Position X**,
  **Y** and **Z** fields place the center of the inclusion, in mm from the corner of the
  rough; an empty field is the middle of the rough on that axis, and a mesh file is placed
  by the center of its bounding box. A shape is added with **Add Inclusion**; for a mesh
  file choose **Add Inclusion...** and pick the file (an `.obj`, `.stl` or `.ply`); the
  form's **File units** box sets the unit of its numbers, the same setting a 3D scan's card
  shows, kept for the session. The rough keeps its sizes and its cuts editable.
- **On a 3D scan.** The inclusion is always a mesh file, so the form has no **Kind** and no
  position: choose **Add Inclusion...** and pick the inclusion's file (an `.obj`, `.stl`
  or `.ply`, the same formats as the rough). It is read in the unit set in **File units**
  and in the same coordinates as the rough's own file, so export both from the same scene.
  The planner moves the inclusion exactly as the import moved the rough (the import puts
  the rough's bounding box at the origin) and as **Fit to Weight** has scaled it since.

A mesh file is read in the background ("Reading the inclusion...", "Adding the inclusion..."), and each added
or removed inclusion is one undo step. The rows under the button show every inclusion
with its size and volume ("Inclusion 1: 4.6 x 4.6 x 4.6 mm with its margin, 97.3 mm³")
and a **×** to remove it. The size in the list is the room that stays free: the inclusion and its margin.
A file with several separate closed surfaces adds them as one
inclusion. An inclusion has to be a closed mesh of triangles, like a rough, and the
rough and its inclusions together must stay within 200,000 triangles; a mesh with small
defects is repaired as in the sections above.

**What is checked.** The planner refuses an inclusion, shows why in the red line and
changes nothing when:

- it *reaches the surface*. On a 3D scan the message reads "an inclusion that reaches the surface must be cut away:
  model it as a notch in the rough's own mesh"; on a block, a cylinder or a pebble it reads
  "The inclusion reaches the surface of the rough. Move it inward or make it smaller." An inclusion that breaks through the
  skin is not an inclusion any more but a notch; cut it out of the rough's own mesh.
  Merging it into the outer surface is not done for you.
- it *lies outside the rough's material*: outside the rough, in a hollow of it, or
  inside another inclusion. On a 3D scan the message adds that the inclusion file must use the same
  coordinates and unit as the rough's file, which is the usual cause; on a block, a cylinder or a
  pebble it asks you to check the position and the size.
- it *crosses another inclusion*, or one lies inside another.
- it *cannot hold its margin* (below).

An inclusion that wraps a hollow or another inclusion is not detected.

**The margin.** The edge of a real inclusion is uncertain, so stones keep a margin
from it: 0.3 mm by default (leave the field empty for the default; it takes 0 to
10 mm). The margin is applied when you add the inclusion, by moving every face of the
inclusion outward by that distance; for a convex inclusion with sharp corners this is
exact, and for a smooth or non-convex one it is approximate (a sharp spike is cut off
at four margins). The skin and the allowance of the plan form come on top, as for any
surface. An inclusion that fits as drawn but is closer to the surface than its margin
is refused: "The inclusion is closer to the surface (or to another inclusion) than its margin
allows. Lower the margin, move it inward or make it smaller." On a 3D scan, lower the margin or
cut it away as a notch. To change the margin of an inclusion you have added, remove it
and add it again. A margin of 0 keeps stones off the inclusion exactly as drawn.

**Weight and yield count the inclusion.** The rough you weighed and paid for includes
the inclusion, so the model's volume is the *gross* volume: the stones' room plus the
inclusions. The readout says so (*Model 8,000 mm³ · 21.20 ct (Quartz, SG 2.65)
including 1 inclusion (97 mm³ with its margin)*), the weight check and
**Fit to Weight** use it, the yield and every fill percentage take it as their
denominator, and a face, edge or corner cut takes the gross volume of the mesh inside
it. This is the difference from a *hollow* in the rough's own file, which is air: a
hollow is taken out of the weight, an inclusion is not.

**Saved plans.** A saved plan holds the rough's own mesh, each inclusion's mesh (the
margin is already in it) and the move from the coordinates of the rough's file. After
you open it again you can add inclusions from the same scene, also when the plan had
none.

### Material and Carat: The Weight Check and Fit to Weight

- **Material** — the material the stones will be cut from, listed as its name
  and its specific gravity, as "‹name› (SG ‹x.xx›)". Only materials with a known specific gravity are listed: the
  built-in ones that have one, plus any custom material from your library that
  records one (marked "(catalog)" if it shares a name with a built-in). The
  default is Quartz. The specific gravity turns volume into carats (Chapter 6
  covers materials). If no material has a specific gravity, the planner says so
  and **Plan** is disabled.
- **Carat** (ct) — the model's own weight: the volume of the modeled rough times
  the material's specific gravity, rewritten whenever the size, the cuts or the
  material change. Type the weight from your scale over it to compare the two.

Below these fields the planner shows the *weight check* as a chip, and, once you
have typed a weighed carat over the model's own, in a color. Hold the pointer over
the chip to see the live readout of the model, for example "Model 257 mm³ · 3.40 ct
(Quartz, SG 2.65)":

| Difference between model and weighed carat | Chip |
| --- | --- |
| within 5 % (inclusive) | green: "matches weighed 3.31 ct (+2.7 %)" |
| more than 5 % and up to 15 % | amber: "close to weighed (+9.8 %)" |
| more than 15 % | red: "check the model: 31 % heavier than weighed" (or "lighter") |

The check never stops you from planning: a red chip means that you should look at your size and
cuts again, not that the model is wrong. Since the scale is the more reliable of the two
measurements, the **Fit to Weight** button next to the field scales the whole
model to the typed weight: every size, every edge and corner setback and every
face depth is multiplied by the cube root of the carat ratio (a 10 % heavier
weight makes the rough 3.2 % larger in each direction), as one undo step.
Afterwards the field shows the model's carat again and the chip disappears.
**Fit to Weight** takes a weight you have just typed, without Enter. Without a
typed weight, or without a size, it says what is missing. A typed weight within a
hundredth of a percent of the model's only hands the field back to the model. If
the scaled
rough would be more than 2000 mm across, the red line says "Fit to weight failed:
Dimensions must not exceed 2000 mm." and the model stays as it was.
A typed value that is not a positive number switches the check off: the model,
the view and the volume keep updating regardless. **Plan**, **Fit to Weight**
and saving, however, stop and the red chip shows "Weighed carat must be a number
in ct." (or "Weighed carat must be greater than 0 ct.") until you correct or
clear the field.

### The Crystal Axis of the Rough

For a material that has a crystal axis, step 2, **Crystal Axis** (listed between
**Rough** and **Shape Cuts**, optional), tells the planner how the crystal runs in the
rough. Its switch starts as **Unknown**, and the planner then pays no attention to the
crystal. **Known** gives a tilt and a turn (the azimuth) in the rough's own frame. A state
card shows the axis gizmo and says in a sentence how the axis runs, with a note under it
that is colored by its level. You can type **Tilt** and **Turn** (and a **Second Axis**
for a two-axis material), or take the axis from the **Find the Axis** menu: **Align to
Face**, **Align to Edge** or **Fit to Crystal Length**. While one of
these waits for your clicks, the state card says "Click a face in the view" with a
**Cancel**, and the view shows a cyan "Click a face — Esc cancels" chip at the top. You can
also turn the axis by dragging the axis line in the 3D view. With the axis known, the
material's usual orientation rule is switched on and the *rule card* says so, for example "Stones are oriented to the crystal axis: Table
Across (Sapphire default)"; **Change** opens the rule editor in the card. An amber line
says when the axis has changed since the layouts on screen were planned. The planner
then orients the stones to the rule, and the stone rows in a layout say how far each
stone is from it. The rule can be changed for the whole
plan, for one design or for one stone, each with a Reason, and a stone can be locked so
that the next plan cuts the rest of the rough around it. Chapter 25 describes all of it.

### Cutting the Rough

Real rough is rarely a perfect box. Step 3, **Shape Cuts** (optional), lets you take flat
cuts off the starting shape. Every cut removes material with one flat plane, so
a cut never makes a rough less convex than its starting shape (to model a notch
or a hollow, import a mesh; see "Non-Convex Roughs"). Each cut is measured against
the starting shape, not against the cuts before it, so you can edit or delete
any cut without disturbing the meaning of the others.

There are three kinds of cut, added with **Edge**, **Corner** and **Face**, the buttons with a plus icon under the list of cuts.
Each appears as a compact row in the list above the buttons: the kind's icon, the
cut's name, a line saying how much it removes, its setback fields in the row (a
face's three fields go on a second line), and a **×**. Below the buttons the step
says "Or click an edge or a corner in the view".

- **Edge** — takes a wedge off one of the twelve edges of the box. The name of the
  row (*Edge Top-Front*) is a menu: click it to choose the edge by the two faces
  that meet there (Top-Front, Top-Back,
  Top-Left, Top-Right, Bottom-Front, ... Back-Right). The two setback fields,
  **A** and **B** (in mm), say how far the cut reaches from the edge across the two
  faces: A along the first-named face, B along the second. Neither may be longer
  than the face it is measured along. New edge cuts start on Top-Front.
- **Corner** — takes a corner off the box. The row's name menu chooses one of the eight
  corners by its three faces (Top-Front-Left ... Bottom-Back-Right).
  The setback fields **A**, **B** and **C** (in mm) say how far
  the cut reaches along the three box edges that meet at the corner, in the order of the three
  faces named: A is measured along the axis that the first-named face is
  perpendicular to. For Top-Front-Right, A is down the vertical edge. New corner
  cuts start on Top-Front-Right.
- **Face** — a flat face in any direction, for a sawn or broken surface. It has
  **Az** (azimuth, in degrees), **El** (elevation, in degrees) and **D** (depth, in mm). Elevation 90° is
  straight up (+Y) and -90° straight down; at elevation 0°, azimuth 0° faces +X
  and azimuth 90° faces +Z. The depth is measured from the rough's outermost
  point in that direction, and it must be less than the rough's thickness in that
  direction. New face cuts start facing straight up. Face cuts work on every
  shape.

Edge and corner cuts need a block: the **Edge** and **Corner** buttons are grayed out for
a cylinder or a pebble, which show "Edge and corner cuts need a block", and on a 3D
scan they are hidden (only face cuts apply there). If you
switch a shape that already has edge or corner cuts to a cylinder or a pebble,
the rows stay, and the model reports "Cut 2: edge and corner cuts are only
supported on block rough." until you delete them or switch back.

New cuts get default sizes so that they are visible at once: setbacks of 15 % of
the shortest side involved (the shorter of the two sides an edge cut runs across,
the shortest side of the box for a corner cut), and a face depth of 10 % of the
rough's extent in the cut's direction. Both are rounded to 0.1 mm and are at least
0.1 mm.

Click a cut's row to select it (the selected row is outlined in cyan). Its face is outlined in the 3D view, and the row
shows how much it removes, for example "removes 84 mm³ (1.11 ct)" (84 mm³ of Quartz, SG 2.65, is
1.11 ct). Clicking into any field of a row selects the row too, and a row you
have just added scrolls into view with its first field ready to type over. The **×** at
the right of the row deletes the cut. While you type in a cut field, the
picture and the readout follow the number at once. If a value is not allowed, for
example a setback longer than its face, the row shows the reason in red under
the fields and the model shows the same message; **Plan** does not start until the
model is valid, and says why. Text that is not a number gets a message that names the unit the
field is measured in: "Azimuth must be a number in degrees." for the two angles,
"Depth must be a number in mm." for the lengths.

### Clicking in the 3D View

You can also make cuts in the view itself, without touching the buttons.

- **Edge or corner.** With a block in the view, move the pointer over an edge or a
  corner of the block. When it is within 10 pixels of one, a tooltip in the view
  reads like *Click to cut the edge Top-Right* or *Click to cut the corner
  Top-Front-Right*, and the edge or corner is marked. A corner wins over an edge
  next to it. Click, and the planner adds that cut with the default setbacks and
  selects its row.
- **Face from View.** Press **Face from View**. The button lights up and a cyan chip
  at the top of the view reads "Click a face — Esc cancels". Move the
  pointer over any face of the rough: the face is highlighted and the hint reads
  "Click to cut this face flat". Click, and the planner adds a **Face** cut whose
  direction is that face's, with the default depth. The mode switches itself off
  after one cut; press the button again or press Esc to leave it early.
- **Selecting a cut.** Pointing at the face of an existing cut shows "Click to
  select cut 2"; click to select its row.

A single click adds its cut after a moment (the time a double-click takes); a
double-click on an edge or a corner adds the cut at once and leaves the camera
where it is. With **Face from View** on, that holds for a face too. A double-click
on empty space resets the view (see Chapter 24, "The 3D View"). Cuts
can only be made while the view shows the rough (the **Rough** side of the
**Rough | Layout** switch, see Chapter 24, "The 3D View") and no plan is running. The view
shows the rough before the first plan and after you change the model. While a plan
runs it still shows the rough, but the model is locked, so a click in it adds no
cut. **Face from View** is grayed out while the view shows a layout (an armed pick
can still be switched off with Esc).

### Undo, Redo and New

**Undo** and **Redo** step through your model edits, up to 100 steps each way.
One step is: adding or deleting a cut, changing which edge or corner a cut is on,
finishing an edit in a field (Enter, or leaving the field), switching the shape,
opening a saved plan, or **New Rough**. Typing itself is not a step until you finish
the edit. Ctrl+Z undoes and Ctrl+Y (or Ctrl+Shift+Z) redoes; while a
text field has the keyboard focus it keeps these keys for its own typing.

**Undo** and **Redo** are the icons in the header. **New Rough**, also in the header,
replaces the model by an empty block and clears the
weighed carat and the selected cut. It is itself one undo step, so **Undo**
brings the model back. It does not touch the plan settings or the layouts on screen.

The buttons that change the model (Undo, Redo, Edge, Corner, Face, Face from
View, the × of a cut row) and every field of the rough, the cuts and the plan are
disabled while a plan is running, so that the model on screen stays the one being
planned.

Planning, the layouts and what the numbers mean: Chapter 24.

Plans can be saved, opened again and exchanged as files: Chapter 37.

## Keyboard Shortcuts

These work anywhere in the planner window. Ctrl is Cmd on macOS. They are the
planner's own; they are not part of the main window's list in Appendix B.

| Shortcut | Action |
| --- | --- |
| Ctrl+Enter | Plan (the same as **Plan**) |
| Ctrl+S | Save the starred layouts (all layouts when none is starred); opens the name row. Not while a plan runs |
| Ctrl+O | Open the Saved Plans tab |
| Ctrl+Z | Undo the last model edit (a focused text field keeps it for its own typing) |
| Ctrl+Y, Ctrl+Shift+Z | Redo |
| Tab, Shift+Tab | Move the focus between buttons, choices, fields, step headers and layout rows |
| Space, Enter | Press the button, choice, star, step header or layout row that has the focus. In a size, weight or cut field: apply it. In the name row: save |
| Space, Enter on a view toggle | Switch the toggle that has the focus (**Cut Faces**, or **Rough**, **Saw**, **Stones** in the layout view, **Problems**, **Outline** on a scan) on or off; the focused toggle gets a bright outline, like every other control |
| Esc | Close an open menu, or drop the new name you are typing for a saved plan. Otherwise the first of these that applies: answer **Keep** to the question about unsaved layouts; answer **Cancel** to "Replace Saved Plan?"; close the name row; answer **Cancel** to the delete question; leave **Face from View**; stop picking the crystal axis; cancel a running plan. If none applies, hide the planner window and keep its session |

## Next Steps

Chapter 2 covers the library filter that decides which designs the planner may
use, Chapter 6 the materials and their specific gravities, and Chapter 14 the tilt
curves behind the **Optics** line.
